use std::net::SocketAddr;
use std::time::Duration;

use clap::{Parser, Subcommand};

use crate::{
    config::Settings,
    crud::{self, ListPostsFilter},
    db::{self, DbPool},
    routes::{
        build_router,
        generate::{generate_and_persist_post, topics_of_the_day, PersistPostOptions},
    },
    scheduler,
    services::{
        cannibalization::{find_cannibalizing_in_topics, find_duplicate_topic},
        destinations,
        google_indexing,
        images::{add_attribution, extract_clean_keyword, image_urls, insert_images, strip_markdown_images, wikimedia_search},
        validator::run_self_audit,
    },
    state::AppState,
    timeutil::utcnow,
};

#[derive(Debug, Parser)]
#[command(
    name = "blog-turismo-api",
    version,
    about = "Blog Turismo API & CLI unificada em Rust"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Inicia o servidor HTTP Axum (padrão quando nenhum comando é passado)
    Serve {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        port: Option<u16>,
    },
    /// Verifica http://127.0.0.1:$PORT/health (usado pelo HEALTHCHECK do Distroless)
    Healthcheck {
        #[arg(long)]
        port: Option<u16>,
    },
    /// Testa conectividade com DB, Wikimedia Commons, IA e Pesquisa
    TestConnections,
    /// Inicializa tabelas, migrações e categorias padrão
    Seed,
    /// Semeia a fila global de destinos sem duplicar
    SeedTopics,
    /// Exibe estatísticas de posts e categorias
    Stats,
    /// Publica posts agendados vencidos
    PublishDue,
    /// Recalcula referências entre artigos relacionados
    Relink,
    /// Remove rascunhos obsoletos e redirecionamentos órfãos
    Cleanup {
        #[arg(long, default_value_t = 30)]
        days: i64,
    },
    /// Gera um artigo via IA
    Generate {
        topic: String,
        #[arg(long)]
        category: Option<String>,
        /// Gera mesmo se o tema for quase repetido (decisao do dono)
        #[arg(long)]
        force: bool,
    },
    /// Gera lote diário de posts
    Daily {
        #[arg(long, default_value_t = 1)]
        count: usize,
    },
    /// Gera e publica 1 post global único da fila de destinos
    Hourly {
        #[arg(long, default_value_t = true)]
        publish: bool,
    },
    /// Atualiza fotos e atribuições de todos os posts publicados
    RefreshAllImages,
    /// Audita posts e aplica autocorreções seguras
    SelfAudit {
        #[arg(long)]
        fix: bool,
        #[arg(long)]
        check_media: bool,
        #[arg(long, default_value_t = 200)]
        limit: i64,
        #[arg(long, default_value_t = 20)]
        max_fixes: usize,
    },
    /// Envia URLs para a Google Cloud Indexing API
    IndexGoogle {
        #[arg(short, long)]
        credentials: Option<String>,
        #[arg(short, long)]
        url: Option<String>,
        #[arg(short, long, default_value_t = 195)]
        limit: usize,
    },
}

pub const DEFAULT_CATEGORIES: &[(&str, &str)] = &[
    ("Roteiros", "Roteiros completos e praticos de viagem"),
    ("Ecoturismo", "Natureza, trilhas e cachoeiras"),
    ("Praias", "Destinos de praia e litoral"),
    ("Gastronomia", "Onde comer e pratos tipicos"),
    ("Dicas Praticas", "Informacoes essenciais para sua viagem"),
];

pub async fn run_cli(cli: Cli, settings: Settings) -> Result<(), String> {
    let cmd = cli.command.unwrap_or(Command::Serve {
        host: None,
        port: None,
    });

    if let Command::Healthcheck { port } = cmd {
        let p = port.unwrap_or(settings.port);
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .build()
            .map_err(|e| format!("Falha HTTP client: {e}"))?;
        let resp = client
            .get(format!("http://127.0.0.1:{p}/health"))
            .send()
            .await
            .map_err(|e| format!("Healthcheck falhou: {e}"))?;
        if resp.status().is_success() {
            return Ok(());
        }
        return Err(format!("Healthcheck HTTP {}", resp.status()));
    }

    if let Command::IndexGoogle {
        credentials,
        url,
        limit,
    } = cmd
    {
        let client = reqwest::Client::new();
        return google_indexing::run_index_google(&client, credentials, url, limit).await;
    }

    // Fail-closed startup: an empty DATABASE_URL must never silently fall
    // back to a local SQLite file outside explicit dev (ephemeral disk in
    // production would lose every post on restart, looking "healthy").
    if settings.database_url.trim().is_empty() && !settings.is_explicit_dev() {
        return Err(
            "DATABASE_URL vazia fora de dev explícito (defina DATABASE_URL ou ENVIRONMENT=development)"
                .to_string(),
        );
    }
    if settings.environment.eq_ignore_ascii_case("production")
        && settings.database_url.trim().to_ascii_lowercase().starts_with("sqlite")
    {
        return Err("DATABASE_URL SQLite não é permitida em produção".to_string());
    }

    let pool = db::connect(&settings.database_url)
        .await
        .map_err(|e| format!("Falha ao conectar ao banco: {e}"))?;
    db::migrate(&pool)
        .await
        .map_err(|e| format!("Falha ao aplicar migrações: {e}"))?;

    match cmd {
        Command::Serve { host, port } => {
            let bind_host = host.unwrap_or_else(|| settings.host.clone());
            let bind_port = port.unwrap_or(settings.port);
            let addr: SocketAddr = format!("{bind_host}:{bind_port}")
                .parse()
                .map_err(|e| format!("Endereço inválido: {e}"))?;

            let sched = if settings.environment.eq_ignore_ascii_case("production") {
                Some(scheduler::start(pool.clone(), settings.publish_interval_minutes))
            } else {
                None
            };

            let state = AppState::new(pool.clone(), settings);
            let app = build_router(state);
            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .map_err(|e| format!("Falha ao abrir porta {addr}: {e}"))?;
            tracing::info!(%addr, "Blog Turismo API iniciada");

            axum::serve(listener, app)
                .with_graceful_shutdown(shutdown_signal())
                .await
                .map_err(|e| format!("Erro no servidor HTTP: {e}"))?;

            if let Some(h) = sched {
                h.stop().await;
            }
            pool.close().await;
        }
        Command::TestConnections => {
            println!("{}", cmd_test_connections(&pool, &settings).await);
        }
        Command::Seed => {
            println!("{}", cmd_seed(&pool).await?);
        }
        Command::SeedTopics => {
            let added = destinations::seed_topic_queue(&pool)
                .await
                .map_err(|e| e.to_string())?;
            println!("[OK] Novos destinos globais adicionados à fila: {added}");
        }
        Command::Stats => {
            println!("{}", cmd_stats(&pool).await?);
        }
        Command::PublishDue => {
            let count = crud::publish_due_posts(&pool, utcnow())
                .await
                .map_err(|e| e.to_string())?;
            println!("Posts agendados publicados agora: {count}");
        }
        Command::Relink => {
            let changed = crud::backfill_related_posts(&pool)
                .await
                .map_err(|e| e.to_string())?;
            println!("Posts atualizados com temas correlacionados: {changed}");
        }
        Command::Cleanup { days } => {
            let drafts = crud::cleanup_stale_drafts(&pool, days)
                .await
                .map_err(|e| e.to_string())?;
            let redirects = crud::cleanup_orphaned_redirects(&pool)
                .await
                .map_err(|e| e.to_string())?;
            println!("[OK] Rascunhos obsoletos removidos (>{days} dias): {drafts}");
            println!("[OK] Redirecionamentos orfaos removidos: {redirects}");
        }
        Command::Generate { topic, category, force } => {
            let state = AppState::new(pool.clone(), settings);
            println!("Iniciando geracao de artigo para o tema: '{topic}'...");
            let post = generate_and_persist_post(
                &state,
                PersistPostOptions {
                    topic: &topic,
                    category_name: category.as_deref(),
                    scheduled_at: None,
                    provider: "auto",
                    language: None,
                    target_audience: None,
                    travel_meta_override: None,
                    force,
                    queue_id: None,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
            println!("[OK] Artigo gerado com sucesso!");
            println!("  Titulo: {}", post.title);
            println!("  Slug:   {}", post.slug);
            println!("  Status: {}", post.status.as_str());
        }
        Command::Daily { count } => {
            let state = AppState::new(pool.clone(), settings);
            let topics = topics_of_the_day(&state).await;
            let mut selected: Vec<String> = Vec::new();
            for candidate in topics {
                if selected.len() >= count {
                    break;
                }
                let trimmed = candidate.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match find_duplicate_topic(&state.db, trimmed, None).await {
                    Ok(Some(existing)) => {
                        println!("[PULADO] Tema repetido '{trimmed}': ja existe {existing}");
                        continue;
                    }
                    Ok(None) => {}
                    Err(e) => return Err(e.to_string()),
                }
                if let Some(existing) =
                    find_cannibalizing_in_topics(&selected, trimmed, 0.60)
                {
                    println!("[PULADO] Tema repetido no lote '{trimmed}': ja selecionado '{existing}'");
                    continue;
                }
                selected.push(trimmed.to_string());
            }
            println!("Topicos selecionados para hoje: {selected:?}");
            for t in selected {
                println!("Gerando post para: {t}...");
                match generate_and_persist_post(
                    &state,
                    PersistPostOptions {
                        topic: &t,
                        category_name: None,
                        scheduled_at: Some(utcnow()),
                        provider: "auto",
                        language: None,
                        target_audience: None,
                        travel_meta_override: None,
                        force: false,
                        queue_id: None,
                    },
                )
                .await
                {
                    Ok(post) => println!("  [OK] Post criado: {} ({})", post.title, post.slug),
                    // Titulo gerado repetido: segura este e segue o lote.
                    Err(e) if e.status_code() == axum::http::StatusCode::CONFLICT => {
                        println!("  [PULADO] {e}");
                    }
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
        Command::Hourly { publish } => {
            let state = AppState::new(pool.clone(), settings);
            let mut skipped_duplicates = 0usize;
            loop {
                let mut item = destinations::pick_next_topic(&state.db, true)
                    .await
                    .map_err(|e| e.to_string())?;
                if item.is_none() {
                    destinations::seed_topic_queue(&state.db)
                        .await
                        .map_err(|e| e.to_string())?;
                    item = destinations::pick_next_topic(&state.db, true)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                let item = item.ok_or_else(|| "Fila de temas vazia.".to_string())?;
                let tmeta = crate::schemas::TravelMeta {
                    is_international: item.is_international,
                    iata_code: item.iata_code.clone(),
                    ..Default::default()
                };
                let post_result = generate_and_persist_post(
                    &state,
                    PersistPostOptions {
                        topic: &item.topic,
                        category_name: None,
                        scheduled_at: None,
                        provider: "auto",
                        language: None,
                        target_audience: None,
                        travel_meta_override: Some(tmeta),
                        force: false,
                        queue_id: Some(item.id),
                    },
                )
                .await;
                let mut post = match post_result {
                    Ok(post) => post,
                    Err(e) if e.status_code() == axum::http::StatusCode::CONFLICT => {
                        // Tema/titulo repetido: pula o tema e tenta o proximo.
                        destinations::mark_topic_skipped(&state.db, item.id)
                            .await
                            .map_err(|err| err.to_string())?;
                        skipped_duplicates += 1;
                        println!("[PULADO] Tema repetido '{}': {e}", item.topic);
                        if skipped_duplicates >= 3 {
                            return Err(e.to_string());
                        }
                        continue;
                    }
                    Err(e) => {
                        let _ = destinations::record_topic_failure(&state.db, item.id).await;
                        return Err(e.to_string());
                    }
                };
                if crate::services::ai::is_fallback_content(&post.content) {
                    let _ = crud::delete_post(&state.db, post.id).await;
                    let _ = destinations::record_topic_failure(&state.db, item.id).await;
                    return Err("IA caiu no fallback; tentativa registrada na fila.".to_string());
                }
                // Same publish gate as HTTP hourly: invalid stays draft.
                let (_actions, validation) =
                    crate::services::validator::autofix_and_validate_post(&state.db, &mut post)
                        .await
                        .map_err(|e| e.to_string())?;
                let publish = publish && crate::services::validator::is_publishable(&validation);
                let final_post = if publish {
                    crud::publish_post(&state.db, post.id)
                        .await
                        .map_err(|e| e.to_string())?
                        .unwrap_or(post)
                } else {
                    post
                };
                destinations::mark_topic_generated(&state.db, item.id, final_post.id)
                    .await
                    .map_err(|e| e.to_string())?;
                println!("[OK] Post global gerado: {} ({})", final_post.title, final_post.slug);
                break;
            }
        }
        Command::RefreshAllImages => {
            let state = AppState::new(pool.clone(), settings);
            let posts = crud::list_posts(
                &state.db,
                ListPostsFilter {
                    status: Some("published"),
                    limit: 500,
                    ..Default::default()
                },
            )
            .await
            .map_err(|e| e.to_string())?;
            println!("Total de posts publicados encontrados: {}", posts.len());
            for (idx, post) in posts.iter().enumerate() {
                let topic = extract_clean_keyword(&post.title, &post.tags);
                println!(
                    "[{}/{}] Atualizando fotos de '{}' (destino: {topic})...",
                    idx + 1,
                    posts.len(),
                    post.title
                );
                let urls = image_urls(&state.http, &state.settings, Some(&state.db), &topic, &post.tags, 3).await;
                if !urls.is_empty() {
                    let cleaned = strip_markdown_images(&post.content);
                    let (with_imgs, _) = insert_images(&cleaned, &urls, &post.title);
                    let final_content = add_attribution(&with_imgs, &urls);
                    let _ = crud::set_post_content_and_cover(
                        &state.db,
                        post.id,
                        &final_content,
                        Some(&urls[0]),
                    )
                    .await;
                    println!("  [OK] Novas fotos aplicadas. Capa: {}", urls[0]);
                } else {
                    println!("  [AVISO] Nenhuma foto encontrada para '{topic}'.");
                }
            }
        }
        Command::SelfAudit {
            fix,
            check_media,
            limit,
            max_fixes,
        } => {
            let client = reqwest::Client::new();
            let report = run_self_audit(&pool, Some(&client), fix, check_media, limit, max_fixes)
                .await
                .map_err(|e| e.to_string())?;
            let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
            println!("{json}");
        }
        Command::Healthcheck { .. } | Command::IndexGoogle { .. } => unreachable!(),
    }

    Ok(())
}

pub async fn cmd_seed(pool: &DbPool) -> Result<String, String> {
    let mut out = String::from("Inicializando banco e migracoes...\n");
    for &(name, desc) in DEFAULT_CATEGORIES {
        let cat = crud::get_or_create_category(pool, name, Some(desc))
            .await
            .map_err(|e| e.to_string())?;
        out.push_str(&format!("  [OK] Categoria: {} ({})\n", cat.name, cat.slug));
    }
    out.push_str("Inicializacao concluida com sucesso!");
    Ok(out)
}

pub async fn cmd_stats(pool: &DbPool) -> Result<String, String> {
    let total = crud::count_total_posts(pool)
        .await
        .map_err(|e| e.to_string())?;
    let by_status = crud::count_posts_by_status(pool)
        .await
        .map_err(|e| e.to_string())?;
    let categories = crud::list_categories(pool)
        .await
        .map_err(|e| e.to_string())?;

    let mut out = String::new();
    out.push_str(&format!("{}\n", "=".repeat(40)));
    out.push_str(" ESTATISTICAS DO BLOG TURISMO\n");
    out.push_str(&format!("{}\n", "=".repeat(40)));
    out.push_str(&format!("Total de posts: {total}\n"));
    out.push_str(&format!(
        "  - Publicados: {}\n",
        by_status.get("published").copied().unwrap_or(0)
    ));
    out.push_str(&format!(
        "  - Agendados:  {}\n",
        by_status.get("scheduled").copied().unwrap_or(0)
    ));
    out.push_str(&format!(
        "  - Rascunhos:  {}\n",
        by_status.get("draft").copied().unwrap_or(0)
    ));
    out.push_str(&format!("\nCategorias cadastradas ({}):\n", categories.len()));
    for c in categories {
        out.push_str(&format!("  - {} ({})\n", c.name, c.slug));
    }
    out.push_str(&"=".repeat(40));
    Ok(out)
}

pub async fn cmd_test_connections(pool: &DbPool, settings: &Settings) -> String {
    let mut out = String::new();
    out.push_str(&format!("{}\n", "=".repeat(60)));
    out.push_str(" DIAGNOSTICO DE CONEXOES - BLOG TURISMO\n");
    out.push_str(&format!("{}\n", "=".repeat(60)));

    out.push_str("\n[1/4] Banco de Dados:\n");
    match crud::count_total_posts(pool).await {
        Ok(cnt) => out.push_str(&format!(
            "  [OK] Conexao com banco ({}): OK ({cnt} posts registrados)\n",
            pool.backend_name()
        )),
        Err(e) => out.push_str(&format!("  [ERRO] Falha na conexao com banco: {e}\n")),
    }

    out.push_str("\n[2/4] Wikimedia Commons API:\n");
    let client = reqwest::Client::new();
    let imgs = wikimedia_search(
        &client,
        "https://commons.wikimedia.org/w/api.php",
        "brasil",
        1,
        false,
    )
    .await;
    if !imgs.is_empty() {
        out.push_str("  [OK] Wikimedia Commons: OK (encontrada foto de teste)\n");
    } else {
        out.push_str("  [AVISO] Wikimedia Commons: Nenhuma foto retornada (sem foto real, sem imagem)\n");
    }

    out.push_str("\n[3/4] Provedor de Inteligencia Artificial:\n");
    let ai = crate::services::ai::AiService::from_settings(client, settings);
    if ai.available() {
        out.push_str(&format!(
            "  [OK] Provedor principal configurado: {}\n       Base URL: {}\n",
            settings.ai_model,
            if settings.ai_base_url.is_empty() {
                "OpenAI default"
            } else {
                &settings.ai_base_url
            }
        ));
    } else {
        out.push_str(
            "  [AVISO] IA principal: Nenhuma chave ou modelo definido (AI_API_KEY/AI_MODEL)\n",
        );
    }
    if ai.fallback_available() {
        out.push_str(&format!(
            "  [OK] Provedor fallback configurado: {}\n",
            settings.ai_fallback_model
        ));
    } else {
        out.push_str("  - Provedor fallback nao configurado\n");
    }

    out.push_str("\n[4/4] Tendencias & Pesquisa:\n");
    if !settings.news_api_key.is_empty() {
        out.push_str("  [OK] NewsAPI: Chave configurada\n");
    } else {
        out.push_str("  - NewsAPI: Nao configurada (opcional)\n");
    }
    out.push_str(&format!(
        "  - Pais das tendencias: {}\n{}\nDiagnostico concluido.",
        settings.trends_country,
        "=".repeat(60)
    ));
    out
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        let _ = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
