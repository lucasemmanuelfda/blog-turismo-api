use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    routing::{get, post},
    Json, Router,
};
use chrono::Duration;
use serde_json::{json, Value};
use tower::ServiceExt;

use blog_turismo_api::{
    auth::constant_time_eq_secret,
    cli::{cmd_seed, cmd_stats},
    config::Settings,
    crud,
    db,
    routes::build_router,
    schemas::{PostCreate, PostRead, PostStatus, StructuredMeta, TravelMeta},
    services::{
        ai::{
            check_quality_gate, contextual_kit, ensure_quality_gate, get_reflexion_rules,
            is_fallback_content, record_reflexion_feedback, AiService,
        },
        cannibalization::{find_cannibalizing_post, find_duplicate_topic},
        destinations::{
            catalog_travel_meta, catalog_travel_meta_for_slug, seed_topic_queue,
            GLOBAL_DESTINATIONS,
        },
        google_indexing::parse_sitemap_locs,
        images::{
            add_attribution, encode_base64, extract_clean_keyword, image_urls, insert_images,
            is_valid_travel_photo,
        },
        memory::{self, MemoryData, MemoryTitle, MemoryTopicSlot, MAX_TOPICS_KEPT},
        research::{is_ecotourism_topic, research_with_sources, ResearchEndpoints},
        slug::{slugify, unique_slug},
        trends::{dedupe, get_seasonal_topics, parse_trends_rss, purge_old_entries},
        validator::{
            autofix_content, classify_category_name, is_publishable, missing_structured_fields,
            validate_post, validate_travel_meta_deterministic, BLOCKED_AFFILIATE_DOMAINS,
        },
    },
    state::AppState,
    timeutil::utcnow,
};

async fn test_app(mut settings: Settings) -> (Router, AppState) {
    settings.database_url = "sqlite::memory:".to_string();
    settings.validate_images = false;
    let pool = db::connect(&settings.database_url).await.expect("connect");
    db::migrate(&pool).await.expect("migrate");
    let state = AppState::new(pool, settings);
    let app = build_router(state.clone());
    (app, state)
}

fn default_settings() -> Settings {
    Settings {
        environment: "test".to_string(),
        admin_key: "teste123".to_string(),
        memory_file: String::new(),
        topics_cache_file: String::new(),
        daily_topics: "Destino A,Destino B".to_string(),
        validate_images: false,
        ..Settings::default()
    }
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    auth: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(tok) = auth {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {tok}"));
    }
    let req = match body {
        Some(json_val) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json_val.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, headers, String::from_utf8_lossy(&bytes).to_string())
}

async fn spawn_mock_server(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn health_and_head_endpoints() {
    let (app, _state) = test_app(default_settings()).await;

    let (st, _, body) = send(&app, "GET", "/health", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), json!({"status": "ok"}));

    let (st_head, _, _) = send(&app, "HEAD", "/health", None, None).await;
    assert_eq!(st_head, StatusCode::OK);

    let (st_root, _, _) = send(&app, "HEAD", "/", None, None).await;
    assert_eq!(st_root, StatusCode::OK);

    let (st_ready, _, ready_body) = send(&app, "GET", "/health/ready", None, None).await;
    assert_eq!(st_ready, StatusCode::OK);
    let rj: Value = serde_json::from_str(&ready_body).unwrap();
    assert_eq!(rj["status"], "ready");
    assert_eq!(rj["database"], "connected");
    assert!(rj["latency_ms"].is_number());
    assert!(rj["version"].is_string());

    let (st_blog, _, blog_body) = send(&app, "GET", "/health/blog", None, None).await;
    assert_eq!(st_blog, StatusCode::OK);
    let bj: Value = serde_json::from_str(&blog_body).unwrap();
    assert_eq!(bj["status"], "problema");
    // Public health is reduced: no internal config/problem details leak.
    assert!(bj.get("ia_configurada").is_none());
    assert!(bj.get("problemas").is_none());
    assert!(bj["posts"]["published"].is_number());
    assert!(bj["fila_temas"]["pending"].is_number());
}

#[tokio::test]
async fn security_headers_on_api_responses() {
    let (app, state) = test_app(default_settings()).await;

    for uri in ["/health/blog", "/posts", "/rota-que-nao-existe"] {
        let (_, headers, _) = send(&app, "GET", uri, None, None).await;
        let get = |name: &str| {
            headers
                .get(name)
                .unwrap_or_else(|| panic!("{uri} sem header {name}"))
                .to_str()
                .unwrap()
                .to_string()
        };
        assert!(get("strict-transport-security").contains("max-age=31536000"), "{uri}");
        assert_eq!(get("x-content-type-options"), "nosniff", "{uri}");
        assert_eq!(get("x-frame-options"), "DENY", "{uri}");
        assert!(get("content-security-policy").contains("default-src 'none'"), "{uri}");
        assert!(get("content-security-policy").contains("frame-ancestors 'none'"), "{uri}");
        assert_eq!(get("referrer-policy"), "no-referrer", "{uri}");
        assert!(get("permissions-policy").contains("camera=()"), "{uri}");
        assert_eq!(get("cache-control"), "no-store", "{uri}");
    }

    // /images/ai keeps its own CSP + immutable cache (middleware only
    // fills in absent headers) and still gains the rest.
    let id = "0123456789abcdef0123456789abcdef";
    let mut jpeg = vec![0xFF, 0xD8];
    jpeg.resize(10_000, 0);
    crud::set_setting(&state.db, &format!("ai_image:{id}"), &encode_base64(&jpeg))
        .await
        .unwrap();
    let (st, headers, _) = send(&app, "GET", &format!("/images/ai/{id}.jpg"), None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        headers.get("content-security-policy").unwrap(),
        "default-src 'none'; sandbox"
    );
    assert_eq!(
        headers.get("cache-control").unwrap(),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(headers.get("x-frame-options").unwrap(), "DENY");
    assert!(headers.get("strict-transport-security").is_some());
}

#[tokio::test]
async fn auth_fail_closed_and_removed_routes() {
    assert!(constant_time_eq_secret("abc123", "abc123"));
    assert!(!constant_time_eq_secret("abc123", "abc124"));
    assert!(!constant_time_eq_secret("short", "much-longer-secret"));

    let mut prod = default_settings();
    prod.environment = "production".to_string();
    prod.admin_key = String::new();
    let (prod_app, _) = test_app(prod).await;
    let (st, _, _) = send(
        &prod_app,
        "POST",
        "/categories",
        Some("anything"),
        Some(json!({"name": "Roteiros"})),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (app, _) = test_app(default_settings()).await;
    assert_eq!(
        send(&app, "POST", "/auth/login", None, Some(json!({"password": "x"}))).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &app,
            "POST",
            "/newsletter/subscribe",
            None,
            Some(json!({"email": "a@b.com", "consent_lgpd": true}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, "GET", "/posts?status=draft", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn full_crud_double_option_patch_redirects_and_category_object() {
    let (app, state) = test_app(default_settings()).await;

    // 1. Create category
    let (st, _, body) = send(
        &app,
        "POST",
        "/categories",
        Some("teste123"),
        Some(json!({"name": "Roteiros", "description": "Roteiros de viagem"})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    let cat: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(cat["slug"], "roteiros");
    let cat_id = cat["id"].as_i64().unwrap() as i32;

    // 2. Create draft post with cover_image and scheduled_at
    let (st, _, body) = send(
        &app,
        "POST",
        "/posts",
        Some("teste123"),
        Some(json!({
            "title": "Roteiro de 3 dias em Gramado",
            "summary": "O que fazer e onde comer",
            "content": "# Gramado\n\nConteúdo completo.",
            "cover_image": "https://thumb.wikimedia.org/gramado.jpg",
            "status": "scheduled",
            "scheduled_at": "2020-01-01T00:00:00",
            "category_id": cat_id,
            "keywords": ["gramado", "roteiro"],
            "tags": ["sul", "Serra Gaúcha"]
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    let post: Value = serde_json::from_str(&body).unwrap();
    let pid = post["id"].as_i64().unwrap() as i32;
    assert_eq!(post["slug"], "roteiro-de-3-dias-em-gramado");
    // Contract fix: PostRead now includes nested category object for Worker SSR badges!
    assert_eq!(post["category"]["name"], "Roteiros");
    assert_eq!(post["category"]["slug"], "roteiros");

    // Non-published post hidden from anonymous caller
    assert_eq!(send(&app, "GET", &format!("/posts/{pid}"), None, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        send(&app, "GET", &format!("/posts/{pid}"), Some("teste123"), None).await.0,
        StatusCode::OK
    );

    // 3. Double-option PATCH: first omit both cover_image & scheduled_at (both preserved)
    let (st, _, body) = send(
        &app,
        "PATCH",
        &format!("/posts/{pid}"),
        Some("teste123"),
        Some(json!({ "summary": "Resumo atualizado" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let patched_omit: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(patched_omit["summary"], "Resumo atualizado");
    assert_eq!(patched_omit["cover_image"], "https://thumb.wikimedia.org/gramado.jpg");
    assert!(!patched_omit["scheduled_at"].is_null(), "omitted scheduled_at must be preserved");

    // Explicitly clear scheduled_at with null while omitting cover_image (cover_image preserved)
    let (st, _, body) = send(
        &app,
        "PATCH",
        &format!("/posts/{pid}"),
        Some("teste123"),
        Some(json!({ "scheduled_at": null })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let patched: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(patched["cover_image"], "https://thumb.wikimedia.org/gramado.jpg");
    assert!(patched["scheduled_at"].is_null());

    // Clear cover_image explicitly with null
    let (st, _, body) = send(
        &app,
        "PATCH",
        &format!("/posts/{pid}"),
        Some("teste123"),
        Some(json!({ "cover_image": null })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let patched2: Value = serde_json::from_str(&body).unwrap();
    assert!(patched2["cover_image"].is_null());

    // 4. Publish post & rename slug -> creates redirect with X-Canonical-Slug
    let (st, _, body) = send(
        &app,
        "POST",
        &format!("/posts/{pid}/publish"),
        Some("teste123"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["status"], "published");

    let (st, _, _) = send(
        &app,
        "PATCH",
        &format!("/posts/{pid}"),
        Some("teste123"),
        Some(json!({ "slug": "gramado-3-dias-novo" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, headers, redir_body) = send(
        &app,
        "GET",
        "/posts/roteiro-de-3-dias-em-gramado",
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        headers.get("x-canonical-slug").unwrap().to_str().unwrap(),
        "gramado-3-dias-novo"
    );
    assert_eq!(serde_json::from_str::<Value>(&redir_body).unwrap()["id"], pid);

    // 5. Compact, normalized tag filter, and q search
    let (st, _, body) = send(
        &app,
        "GET",
        "/posts?status=published&tag=serra-gaucha&q=gramado&compact=true",
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let list: Vec<Value> = serde_json::from_str(&body).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["content"], "");
    assert_eq!(list[0]["category"]["name"], "Roteiros");

    // 6. Cleanup stale drafts & orphaned redirects
    let old_draft = crud::create_post(
        &state.db,
        &PostCreate {
            title: "Rascunho Antigo".into(),
            summary: String::new(),
            content: "c".into(),
            cover_image: None,
            status: PostStatus::Draft,
            scheduled_at: None,
            keywords: vec![],
            tags: vec![],
            kit_recommendations: vec![],
            travel_meta: TravelMeta::default(),
            structured_meta: StructuredMeta::default(),
            meta_title: String::new(),
            meta_description: String::new(),
            category_id: None,
            related_post_id: None,
        },
    )
    .await
    .unwrap();
    crud::set_post_created_at(&state.db, old_draft.id, utcnow() - Duration::days(45))
        .await
        .unwrap();
    let (st, _, body) = send(&app, "POST", "/posts/cleanup?days=30", Some("teste123"), None).await;
    assert_eq!(st, StatusCode::OK);
    let cl: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(cl["stale_drafts"], 1);

    // 7. Delete post
    assert_eq!(
        send(&app, "DELETE", &format!("/posts/{pid}"), Some("teste123"), None).await.0,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn validator_autofix_idempotency_and_meta_rules() {
    let raw = "# Roteiro em Ubatuba\n\n\
---\n\n\
## Roteiro\n\n\
| Dia | Passeio |\n\
| :--- | :--- |\n\
| Dia 1 | Praia do Felix |\n\
![1280px-felix.jpg](https://thumb.wikimedia.org/wikipedia/commons/thumb/a/a1/Felix.jpg/1280px-Felix.jpg)\n\
| Dia 2 | Ilha Anchieta |\n\n\
Texto com **negrito aberto\n\
Reserve em [Booking](https://www.booking.com/city/br/ubatuba.html) e veja [busca](https://www.google.com/search?q=ubatuba).\n\
Texto gerado automaticamente.\n";

    let fake_post = PostRead {
        id: 1,
        title: "Roteiro em Ubatuba".into(),
        slug: "ubatuba-teste".into(),
        summary: String::new(),
        content: raw.into(),
        cover_image: Some("https://picsum.photos/seed/ubatuba/1200/600".into()),
        image_prompt: None,
        status: PostStatus::Published,
        scheduled_at: None,
        published_at: None,
        keywords: vec![],
        tags: vec![],
        kit_recommendations: vec![],
        travel_meta: TravelMeta {
            is_international: true,
            iata_code: "GRU".into(),
            ..Default::default()
        },
        structured_meta: StructuredMeta {
            destination: "Ubatuba".into(),
            state: "SP".into(),
            budget_estimate: "R$ 300/dia".into(),
            official_sources: vec!["http://inseguro.example".into()],
            ..Default::default()
        },
        meta_title: String::new(),
        meta_description: String::new(),
        is_ai_generated: false,
        created_at: utcnow(),
        updated_at: utcnow(),
        category_id: None,
        category: None,
        related_post: None,
    };

    let res = validate_post(&fake_post, false, None).await;
    assert!(!res.valid);
    for key in [
        "broken_table",
        "raw_markdown",
        "multiple_h1",
        "image_issues",
        "blocked_affiliate",
        "generic_search_link",
        "fallback_content",
        "missing_category",
        "missing_structured_todos",
        "deterministic_meta",
    ] {
        assert!(res.issues.contains_key(key), "missing issue {key}: {:?}", res.issues);
    }

    // All 33 blocked domains flagged
    for &domain in BLOCKED_AFFILIATE_DOMAINS {
        let mut p = fake_post.clone();
        p.content = format!("Confira [oferta](https://www.{domain}/test).");
        let r = validate_post(&p, false, None).await;
        assert!(r.issues.contains_key("blocked_affiliate"), "domain not blocked: {domain}");
    }

    // Missing cover is advisory only: no real photo (or Wikimedia down)
    // publishes without a cover instead of dying as a draft. A bad cover
    // (picsum above) still blocks via image_issues.
    let mut no_cover = fake_post.clone();
    no_cover.cover_image = None;
    no_cover.content = "## O que fazer\n\nTexto limpo sobre Ubatuba.".into();
    no_cover.category_id = Some(1);
    let r = validate_post(&no_cover, false, None).await;
    assert!(r.issues.contains_key("missing_cover"), "{:?}", r.issues);
    assert!(is_publishable(&r), "missing cover must not block: {:?}", r.issues);
    assert!(!is_publishable(&res), "picsum cover must still block");

    // Allowed affiliate NOT flagged
    let mut allowed_post = fake_post.clone();
    allowed_post.content = "Oferta em [parceiro](https://www.klook.com/tour).".into();
    assert!(!validate_post(&allowed_post, false, None).await.issues.contains_key("blocked_affiliate"));

    // Autofix & strict idempotency
    let (fixed1, actions1) = autofix_content(raw, "Roteiro em Ubatuba");
    assert!(!actions1.is_empty());
    assert!(!fixed1.contains("# Roteiro em Ubatuba"));
    assert!(!fixed1.contains("booking.com"));
    assert!(fixed1.contains("![Foto ilustrativa de Roteiro em Ubatuba]"));
    assert!(fixed1.contains("commons.wikimedia.org"));
    assert!(fixed1.contains("| Dia 1 | Praia do Felix |\n| Dia 2 | Ilha Anchieta |"));

    let (fixed2, actions2) = autofix_content(&fixed1, "Roteiro em Ubatuba");
    assert_eq!(fixed2, fixed1);
    assert!(actions2.is_empty());

    // Truncation guard (>15% shrink aborts)
    let long_body = format!(
        "{}https://www.booking.com/{}",
        "Conteúdo válido sobre o destino. ".repeat(20),
        "x".repeat(200)
    );
    let (guarded, guard_actions) = autofix_content(&long_body, "Destino");
    assert_eq!(guarded, long_body);
    assert!(guard_actions.is_empty());

    // Deterministic helpers
    assert!(validate_travel_meta_deterministic(&json!({"is_international": false, "iata_code": "LIS"}), &json!({})).contains(&"iata_estrangeiro_em_post_nacional:LIS".to_string()));
    assert!(missing_structured_fields(&json!({"destination": "A"})).contains(&"best_season".to_string()));
    assert_eq!(classify_category_name("Melhores praias de Ubatuba", &["litoral".into()]), "Praias");
    assert_eq!(classify_category_name("Trilhas na Chapada", &[]), "Ecoturismo");
    assert_eq!(classify_category_name("Onde comer em Gramado", &[]), "Gastronomia");
    assert_eq!(classify_category_name("Como economizar no aeroporto", &[]), "Dicas Praticas");
    assert_eq!(classify_category_name("3 dias em Ouro Preto", &[]), "Roteiros");
}

#[test]
fn afiliados_padrao_na_geracao_e_catalogo_corrige_iata() {
    // Internacional com aeroporto: Aviasales + Airalo (padrão 28/12/2026).
    let mut intl = TravelMeta {
        is_international: true,
        iata_code: "AKL".into(),
        ..Default::default()
    };
    assert!(intl.fill_default_programs("2026-12-31"));
    assert_eq!(intl.verified_programs, ["aviasales", "airalo"]);
    assert_eq!(intl.verified_at.as_deref(), Some("2026-12-31"));
    // Não sobrescreve curadoria existente (ex.: Klook por post).
    assert!(!intl.fill_default_programs("2027-01-01"));

    // Nacional com aeroporto: só Aviasales.
    let mut nac = TravelMeta {
        is_international: false,
        iata_code: "SSA".into(),
        ..Default::default()
    };
    assert!(nac.fill_default_programs("2026-12-31"));
    assert_eq!(nac.verified_programs, ["aviasales"]);

    // Sem âncora (sem IATA e nacional): fica sem programa, sem inventar.
    let mut sem_ancora = TravelMeta::default();
    assert!(!sem_ancora.fill_default_programs("2026-12-31"));
    assert!(sem_ancora.verified_programs.is_empty());

    // Catálogo atual corrige IATA antigo da fila/post.
    assert_eq!(
        catalog_travel_meta("Auckland", "Nova Zelândia"),
        Some((true, "AKL"))
    );
    assert_eq!(
        catalog_travel_meta_for_slug("cairo-e-as-piramides-de-gize-roteiro"),
        Some((true, "CAI"))
    );
    assert_eq!(
        catalog_travel_meta_for_slug("as-melhores-praias-do-nordeste"),
        None
    );
}

#[tokio::test]
async fn self_audit_endpoint_and_relink_and_publish_due() {
    let (app, state) = test_app(default_settings()).await;
    let p = crud::create_post(
        &state.db,
        &PostCreate {
            title: "Roteiro de Praias em Maceió".into(),
            summary: "Resumo".into(),
            content: "# Roteiro de Praias em Maceió\n\n---\n\nTexto útil sobre praias.".into(),
            cover_image: Some("https://thumb.wikimedia.org/maceio.jpg".into()),
            status: PostStatus::Published,
            scheduled_at: None,
            keywords: vec!["maceio".into()],
            tags: vec!["Maceió".into(), "Praias".into()],
            kit_recommendations: vec![],
            travel_meta: TravelMeta::default(),
            structured_meta: StructuredMeta::default(),
            meta_title: String::new(),
            meta_description: String::new(),
            category_id: None,
            related_post_id: None,
        },
    )
    .await
    .unwrap();

    let (st, _, body) = send(
        &app,
        "POST",
        "/posts/self-audit?fix=true",
        Some("teste123"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let rep: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(rep["fixed_categories"], 1);
    assert_eq!(rep["fixed_content"], 1);

    let updated = crud::get_post(&state.db, p.id).await.unwrap().unwrap();
    assert!(updated.category_id.is_some());
    // Slug sem destino do catálogo e sem IATA: continua sem programa.
    assert!(updated.travel_meta.verified_programs.is_empty());
    assert_eq!(rep["fixed_affiliates"], 0);
    assert!(!updated.content.contains("# Roteiro de Praias em Maceió"));
}

#[tokio::test]
async fn ai_cascade_fallback_think_strip_and_hourly_preserves_queue_on_fallback() {
    let primary_calls = Arc::new(AtomicUsize::new(0));
    let fallback_calls = Arc::new(AtomicUsize::new(0));
    let p_cnt = primary_calls.clone();
    let f_cnt = fallback_calls.clone();

    let mock_router = Router::new()
        .route(
            "/primary/chat/completions",
            post(move || {
                let c = p_cnt.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": "down"})))
                }
            }),
        )
        .route(
            "/fallback/chat/completions",
            post(move || {
                let c = f_cnt.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    let content = format!(
                        "<think>raciocinio interno</think>```json\n{}\n```",
                        json!({
                            "title": "Guia Completo de Lisboa.",
                            "meta_title": "Guia Lisboa",
                            "meta_description": "desc",
                            "summary": "Resumo prático de Lisboa.",
                            "content": format!("## O que fazer\n\n{}", "Lisboa tem bairros históricos e mirantes incríveis. ".repeat(20)),
                            "keywords": ["lisboa", "portugal"],
                            "tags": ["lisboa", "europa"],
                            "facts": {"melhor_epoca": "primavera"}
                        })
                    );
                    (
                        StatusCode::OK,
                        Json(json!({
                            "choices": [{"finish_reason": "stop", "message": {"content": content}}]
                        })),
                    )
                }
            }),
        )
        .route(
            "/fallback-generic/chat/completions",
            post(|| async {
                let content = json!({
                    "title": "Fallback Ruim",
                    "content": "curto"
                })
                .to_string();
                (
                    StatusCode::OK,
                    Json(json!({
                        "choices": [{"finish_reason": "stop", "message": {"content": content}}]
                    })),
                )
            }),
        )
        .route("/empty", get(|| async { (StatusCode::NOT_FOUND, "") }))
        // Deterministic Wikimedia stand-in: the real Commons search is a
        // live external dependency (it answers "search too busy" under
        // load), which made this test flaky — no photo, no cover, post
        // held as draft. The mock returns one valid travel photo.
        .route(
            "/wikimedia",
            get(|| async {
                Json(json!({
                    "query": {"pages": {"1": {
                        "index": 1,
                        "title": "File:Lisboa vista do mirante.jpg",
                        "imageinfo": [{
                            "thumburl": "https://upload.wikimedia.org/wikipedia/commons/thumb/lisboa-vista.jpg/1200px-lisboa-vista.jpg",
                            "mime": "image/jpeg",
                            "width": 2400,
                            "height": 1600,
                            "extmetadata": {
                                "Artist": {"value": "Autor Teste"},
                                "LicenseShortName": {"value": "CC BY-SA 4.0"}
                            }
                        }]
                    }}}
                }))
            }),
        );

    let base = spawn_mock_server(mock_router).await;
    let mut settings = default_settings();
    settings.wikimedia_api_url = format!("{base}/wikimedia");
    settings.ai_base_url = format!("{base}/primary");
    settings.ai_api_key = "k".into();
    settings.ai_model = "m".into();
    settings.ai_fallback_base_url = format!("{base}/fallback");
    settings.ai_fallback_api_key = "fbk".into();
    settings.ai_fallback_model = "fbm".into();

    let pool = db::connect("sqlite::memory:").await.unwrap();
    db::migrate(&pool).await.unwrap();
    let http = reqwest::Client::new();
    let ai = AiService::from_settings(http.clone(), &settings)
        .with_retry_delay_ms(0)
        .with_research_endpoints(ResearchEndpoints {
            wiki_pt_base: format!("{base}/empty"),
            wiki_en_base: format!("{base}/empty"),
            wikidata_base: format!("{base}/empty"),
            nominatim_base: format!("{base}/empty"),
            pubmed_base: format!("{base}/empty"),
            news_api_base: format!("{base}/empty"),
        });

    let state = AppState::new(pool.clone(), settings.clone()).with_ai(ai);
    let app = build_router(state.clone());

    // 1. POST /generate/hourly cascades from failing primary to fallback & seeds 99 destinations
    let (st, _, body) = send(
        &app,
        "POST",
        "/generate/hourly?publish=true",
        Some("teste123"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let generated: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(generated["title"], "Guia Completo de Lisboa");
    assert_eq!(generated["status"], "published");
    assert_eq!(generated["is_ai_generated"], true);
    assert!(generated["content"].as_str().unwrap().contains("Perguntas Frequentes"));
    assert!(primary_calls.load(Ordering::SeqCst) >= 1);
    assert!(fallback_calls.load(Ordering::SeqCst) >= 1);

    // 2. Cannibalization returns 409; force=true overrides to 201
    let (st_409, _, _) = send(
        &app,
        "POST",
        "/generate/post",
        Some("teste123"),
        Some(json!({"topic": "Guia de Lisboa Portugal"})),
    )
    .await;
    assert_eq!(st_409, StatusCode::CONFLICT);

    let (st_201, _, _) = send(
        &app,
        "POST",
        "/generate/post?force=true",
        Some("teste123"),
        Some(json!({"topic": "Guia de Lisboa Portugal"})),
    )
    .await;
    assert_eq!(st_201, StatusCode::CREATED);

    // 3. Fallback generic content on /generate/hourly deletes dead draft and keeps topic pending
    let mut bad_settings = default_settings();
    bad_settings.ai_base_url = format!("{base}/fallback-generic");
    bad_settings.ai_api_key = "k".into();
    bad_settings.ai_model = "m".into();
    let bad_ai = AiService::from_settings(http, &bad_settings)
        .with_retry_delay_ms(0)
        .with_research_endpoints(ResearchEndpoints {
            wiki_pt_base: format!("{base}/empty"),
            wiki_en_base: format!("{base}/empty"),
            wikidata_base: format!("{base}/empty"),
            nominatim_base: format!("{base}/empty"),
            pubmed_base: format!("{base}/empty"),
            news_api_base: format!("{base}/empty"),
        });
    let before_posts = crud::count_total_posts(&state.db).await.unwrap();
    let bad_app = build_router(state.clone().with_ai(bad_ai));
    let (st_fb, _, _) = send(
        &bad_app,
        "POST",
        "/generate/hourly?publish=true",
        Some("teste123"),
        None,
    )
    .await;
    assert_eq!(st_fb, StatusCode::BAD_GATEWAY);
    let after_posts = crud::count_total_posts(&state.db).await.unwrap();
    assert_eq!(before_posts, after_posts, "fallback draft must be cleaned up");
    let queue_counts = crud::count_queue_by_status(&state.db).await.unwrap();
    assert_eq!(queue_counts.get("generated").copied().unwrap_or(0), 1);
}

#[tokio::test]
async fn research_images_trends_memory_slug_and_cli_helpers() {
    // Slug boundaries
    assert_eq!(slugify("Serra Gaúcha", 200), "serra-gaucha");
    assert_eq!(slugify("Roteiro -- de_3 dias", 200), "roteiro-de-3-dias");
    assert_eq!(slugify(&"a".repeat(300), 200).len(), 200);
    assert_eq!(unique_slug("praia", &["praia".into(), "praia-2".into()]), "praia-3");

    // Quality gate & fallback detection & contextual kits
    let incomplete = "# Destino\n\nTexto simples.";
    assert!(!check_quality_gate(incomplete).valid);
    let augmented = ensure_quality_gate(incomplete, "Paraty");
    assert!(check_quality_gate(&augmented).valid);
    assert!(is_fallback_content("Texto gerado automaticamente sobre o local."));
    assert_eq!(contextual_kit("Praia de Jericoacoara", &["litoral".into()]).len(), 3);
    assert_eq!(contextual_kit("Trilha na Chapada", &["ecoturismo".into()]).len(), 3);
    assert_eq!(contextual_kit("Inverno em Gramado", &[]).len(), 3);
    assert_eq!(contextual_kit("Museus de SP", &[]).len(), 3);

    // Image validation & safe insertion
    assert!(!is_valid_travel_photo("File:Map.tif", "image/tiff", "https://x/lossy-page1.tif.jpg", Some(1200), Some(800)));
    assert!(!is_valid_travel_photo("File:Small.jpg", "image/jpeg", "https://x/s.jpg", Some(600), Some(400)));
    assert!(!is_valid_travel_photo("File:Port.jpg", "image/jpeg", "https://x/p.jpg", Some(800), Some(1200)));
    assert!(is_valid_travel_photo("File:Praia.jpg", "image/jpeg", "https://x/Praia.jpg", Some(1600), Some(900)));
    assert_eq!(extract_clean_keyword("Roteiro em Bonito MS", &[]), "bonito");

    let md = "Intro.\n\n| Dia | Atividade |\n| :--- | :--- |\n| Dia 1 | Praia |\n| Dia 2 | Trilha |\n\nFim.";
    let (with_imgs, cover) = insert_images(md, &["https://thumb.wikimedia.org/a.jpg".into()], "Paraty");
    assert_eq!(cover, "https://thumb.wikimedia.org/a.jpg");
    assert!(with_imgs.contains("| Dia 1 | Praia |\n| Dia 2 | Trilha |"));
    assert!(add_attribution("x", &["https://thumb.wikimedia.org/a.jpg".into()]).contains("commons.wikimedia.org"));
    assert!(!add_attribution("x", &["https://picsum.photos/a.jpg".into()]).contains("Wikimedia Commons"));

    // Trends RSS, dedupe, seasonal, purge, and sitemap XML
    assert_eq!(dedupe(&["Roteiro em Bonito".into(), "roteiro em bonito".into()], 4).len(), 1);
    assert!(!get_seasonal_topics(1).is_empty());
    assert!(!get_seasonal_topics(5).is_empty());
    assert!(!get_seasonal_topics(7).is_empty());
    assert!(!get_seasonal_topics(10).is_empty());
    let rss = "<rss><channel><item><title>Bonito MS</title></item><item><title>Gramado</title></item><item><title>Praia &amp; Sol</title></item></channel></rss>";
    assert_eq!(parse_trends_rss(rss), vec!["Bonito MS", "Gramado", "Praia & Sol"]);
    let mut cache = std::collections::BTreeMap::new();
    let today = chrono::Utc::now().date_naive();
    cache.insert((today - Duration::days(10)).format("%Y-%m-%d").to_string(), vec!["old".into()]);
    cache.insert(today.format("%Y-%m-%d").to_string(), vec!["new".into()]);
    purge_old_entries(&mut cache, today);
    assert_eq!(cache.len(), 1);
    let sitemap = r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><url><loc>https://example.com/</loc></url><url><loc>https://example.com/?a=1&amp;b=2</loc></url></urlset>"#;
    assert_eq!(
        parse_sitemap_locs(sitemap),
        vec!["https://example.com/", "https://example.com/?a=1&b=2"]
    );

    // Memory purge & DB persistence + Reflexion + CLI seed/stats
    let pool = db::connect("sqlite::memory:").await.unwrap();
    db::migrate(&pool).await.unwrap();
    let mut mem = MemoryData::default();
    for i in 0..35 {
        mem.topics.insert(
            format!("topico {i}"),
            MemoryTopicSlot {
                titles: vec![MemoryTitle {
                    title: format!("T{i}"),
                    slug: format!("s{i}"),
                    when: format!("2026-01-{:02}T10:00:00", (i % 28) + 1),
                }],
                facts: vec![],
                category: None,
            },
        );
    }
    memory::purge_old_topics(&mut mem);
    assert_eq!(mem.topics.len(), MAX_TOPICS_KEPT);

    let rules = record_reflexion_feedback(&pool, &["Evitar clichês".into(), "Incluir aeroporto".into()]).await;
    assert!(rules.contains(&"Evitar clichês".to_string()));
    assert_eq!(get_reflexion_rules(&pool).await.len(), 2);

    let added = seed_topic_queue(&pool).await.unwrap();
    assert_eq!(added as usize, GLOBAL_DESTINATIONS.len());
    assert_eq!(seed_topic_queue(&pool).await.unwrap(), 0, "idempotent seed");

    let seed_out = cmd_seed(&pool).await.unwrap();
    assert!(seed_out.contains("Roteiros"));
    let stats_out = cmd_stats(&pool).await.unwrap();
    assert!(stats_out.contains("Categorias cadastradas (5)"));

    // Concurrent mock research server
    assert!(!is_ecotourism_topic("Museus em Lisboa", &["europa".into()]));
    assert!(is_ecotourism_topic("Trilha em Machu Picchu", &[]));
    let mock_res = Router::new()
        .route(
            "/w/api.php",
            get(|axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                if q.get("action").map(String::as_str) == Some("wbsearchentities") {
                    Json(json!({"search": [{"id": "Q597", "label": "Lisboa", "description": "capital de Portugal"}]}))
                } else {
                    Json(json!(["Lisboa", ["Lisboa"], [""], ["https://pt.wikipedia.org/wiki/Lisboa"]]))
                }
            }),
        )
        .route(
            "/api/rest_v1/page/summary/{title}",
            get(|| async {
                Json(json!({
                    "extract": "Lisboa é a capital de Portugal.",
                    "content_urls": {"desktop": {"page": "https://pt.wikipedia.org/wiki/Lisboa"}}
                }))
            }),
        )
        .route(
            "/search",
            get(|| async {
                Json(json!([{"lat": "38.7223", "lon": "-9.1393", "display_name": "Lisboa, Portugal"}]))
            }),
        );
    let base = spawn_mock_server(mock_res).await;
    let endpoints = ResearchEndpoints {
        wiki_pt_base: base.clone(),
        wiki_en_base: base.clone(),
        wikidata_base: base.clone(),
        nominatim_base: base.clone(),
        pubmed_base: format!("{base}/none"),
        news_api_base: format!("{base}/none"),
    };
    let (ctx, srcs) = research_with_sources(
        &reqwest::Client::new(),
        &default_settings(),
        &endpoints,
        "Lisboa",
        &["europa".into()],
        6,
    )
    .await;
    assert!(ctx.contains("[Wikipedia PT] Lisboa:"));
    assert!(ctx.contains("[Wikidata Q597]"));
    assert!(ctx.contains("[OpenStreetMap]"));
    assert!(ctx.contains("38.7223,-9.1393"));
    assert!(srcs.iter().any(|u| u == "https://pt.wikipedia.org/wiki/Lisboa"));

    // Cannibalization check against real DB rows
    assert!(find_cannibalizing_post(&pool, "Sem post algum", 0.60).await.unwrap().is_none());
}

#[tokio::test]
async fn postgres_live_migration_rls_and_crud() {
    let Ok(pg_url) = std::env::var("TEST_POSTGRES_URL") else {
        return;
    };
    if pg_url.trim().is_empty() {
        return;
    }

    let pool = db::connect(&pg_url).await.expect("connect postgres");
    assert!(pool.is_postgres());

    // Verify migrations are strictly idempotent (including SERIAL/INT4 + RLS enablement)
    db::migrate(&pool).await.expect("first postgres migrate");
    db::migrate(&pool).await.expect("second idempotent postgres migrate");

    // Verify Row Level Security enabled on all 5 tables
    if let db::DbPool::Postgres(ref pg) = pool {
        let rls_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::BIGINT FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'public' \
               AND c.relname IN ('app_settings','categories','posts','post_redirects','topic_queue') \
               AND c.relrowsecurity = true",
        )
        .fetch_one(pg)
        .await
        .expect("check rls");
        assert_eq!(rls_count, 5);
    }

    let cat = crud::get_or_create_category(&pool, "Roteiros PG", Some("Desc"))
        .await
        .expect("category");
    let now = utcnow();
    let p1 = crud::create_post(
        &pool,
        &PostCreate {
            title: "Roteiro Postgres em Bonito MS".into(),
            summary: "Resumo bonito".into(),
            content: "# Roteiro Postgres em Bonito MS\n\n---\n\nTexto útil sobre flutuação.".into(),
            cover_image: Some("https://thumb.wikimedia.org/bonito.jpg".into()),
            status: PostStatus::Scheduled,
            scheduled_at: Some(now - Duration::hours(1)),
            keywords: vec!["bonito".into(), "flutuacao".into()],
            tags: vec!["Mato Grosso do Sul".into(), "Bonito".into()],
            kit_recommendations: vec![],
            travel_meta: TravelMeta::default(),
            structured_meta: StructuredMeta::default(),
            meta_title: String::new(),
            meta_description: String::new(),
            category_id: Some(cat.id),
            related_post_id: None,
        },
    )
    .await
    .expect("create p1");
    assert_eq!(p1.category.as_ref().unwrap().slug, "roteiros-pg");

    let published = crud::publish_due_posts(&pool, now).await.expect("publish due");
    assert!(published >= 1);

    // Double-option clear cover_image & rename slug -> redirect
    let patched = crud::update_post(
        &pool,
        p1.id,
        &blog_turismo_api::schemas::PostUpdate {
            cover_image: Some(None),
            slug: Some("bonito-postgres-novo".into()),
            ..Default::default()
        },
    )
    .await
    .expect("update p1")
    .expect("exists");
    assert!(patched.cover_image.is_none());

    let (redir_post, is_redir) = crud::get_post_by_slug_or_redirect(&pool, &p1.slug)
        .await
        .expect("redirect");
    assert!(is_redir);
    assert_eq!(redir_post.unwrap().id, p1.id);

    let list = crud::list_posts(
        &pool,
        crud::ListPostsFilter {
            status: Some("published"),
            q: Some("bonito"),
            tag: Some("mato-grosso-do-sul"),
            compact: true,
            limit: 10,
            offset: 0,
            ..Default::default()
        },
    )
    .await
    .expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].content, "");

    let added = seed_topic_queue(&pool).await.expect("seed queue");
    assert!(added > 0 || crud::count_queue_by_status(&pool).await.unwrap().values().sum::<i64>() > 0);
    let next = blog_turismo_api::services::destinations::pick_next_topic(&pool, false, &[])
        .await
        .expect("pick next");
    assert!(next.is_some());

    let audit = blog_turismo_api::services::validator::run_self_audit(&pool, None, true, false, 50, 10)
        .await
        .expect("self audit");
    assert!(audit.total_checked >= 1);

    let _relinked = crud::backfill_related_posts(&pool).await.expect("relink");

    crud::delete_post(&pool, p1.id).await.expect("cleanup p1");
}


#[tokio::test]
async fn image_fallback_chain_legal_sources_only() {
    // Wikimedia down -> Openverse supplies a commercial-license photo with
    // credit; NC-licensed results are rejected; everything down -> no
    // image at all (post publishes without a cover, never picsum/news).
    let mock_router = Router::new()
        .route(
            "/wikimedia-down",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "down") }),
        )
        .route(
            "/openverse",
            get(|| async {
                Json(json!({"results": [
                    {
                        "title": "Chapada foto nao comercial",
                        "url": "https://live.staticflickr.com/1/nc.jpg",
                        "foreign_landing_url": "https://flickr.com/photos/x/1",
                        "creator": "Autor NC",
                        "license": "by-nc",
                        "license_version": "4.0",
                        "filetype": "jpg",
                        "width": 2400,
                        "height": 1600
                    },
                    {
                        "title": "Cachoeira na Chapada dos Veadeiros",
                        "url": "https://live.staticflickr.com/2/veadeiros.jpg",
                        "foreign_landing_url": "https://flickr.com/photos/x/2",
                        "creator": "Ana Souza",
                        "license": "by-sa",
                        "license_version": "4.0",
                        "filetype": "jpg",
                        "width": 2400,
                        "height": 1600
                    }
                ]}))
            }),
        )
        .route(
            "/openverse-nc-only",
            get(|| async {
                Json(json!({"results": [{
                    "title": "Chapada somente NC",
                    "url": "https://live.staticflickr.com/3/nc.jpg",
                    "foreign_landing_url": "https://flickr.com/photos/x/3",
                    "creator": "Autor NC",
                    "license": "by-nc-nd",
                    "license_version": "4.0",
                    "filetype": "jpg",
                    "width": 2400,
                    "height": 1600
                }]}))
            }),
        )
        .route(
            "/workers-ai",
            post(|| async {
                let mut jpeg = vec![0xFFu8, 0xD8, 0xFF, 0xE0];
                jpeg.resize(12_000, 0xAB);
                Json(json!({
                    "success": true,
                    "result": {"image": blog_turismo_api::services::images::encode_base64(&jpeg)}
                }))
            }),
        )
        .route(
            "/pexels",
            get(|| async {
                Json(json!({"photos": [{
                    "alt": "Waterfall in Chapada dos Veadeiros",
                    "photographer": "Foto Autor",
                    "url": "https://www.pexels.com/photo/123/",
                    "width": 2400,
                    "height": 1600,
                    "src": {"large2x": "https://images.pexels.com/photos/123/veadeiros.jpeg"}
                }]}))
            }),
        );
    let base = spawn_mock_server(mock_router).await;
    let http = reqwest::Client::new();
    let tags = vec!["chapada-dos-veadeiros".to_string()];

    // 1. Wikimedia fails -> Openverse BY-SA photo, NC one rejected, credit kept.
    let mut settings = default_settings();
    settings.wikimedia_api_url = format!("{base}/wikimedia-down");
    settings.openverse_api_url = format!("{base}/openverse");
    let urls = image_urls(&http, &settings, None, "Chapada dos Veadeiros", &tags, 3).await;
    assert_eq!(urls, vec!["https://live.staticflickr.com/2/veadeiros.jpg"]);
    let (with_img, cover) = insert_images(
        "Parágrafo um.\n\nParágrafo dois.\n\nParágrafo três.\n\nParágrafo quatro.",
        &urls,
        "Chapada dos Veadeiros",
    );
    assert_eq!(cover, urls[0]);
    assert!(with_img.contains("Ana Souza (CC BY-SA 4.0) — via Openverse"), "{with_img}");
    let attributed = add_attribution(&with_img, &urls);
    assert!(attributed.contains("*Fotos: Ana Souza (CC BY-SA 4.0) — via Openverse"), "{attributed}");

    // 2. Openverse only NC -> rejected; no Pexels/Pixabay key -> no image.
    settings.openverse_api_url = format!("{base}/openverse-nc-only");
    let urls = image_urls(&http, &settings, None, "Chapada dos Veadeiros", &tags, 3).await;
    assert!(urls.is_empty(), "licença NC nunca entra: {urls:?}");

    // 3. With a Pexels key configured, the stock layer fills in.
    settings.pexels_api_key = "chave-de-teste".to_string();
    settings.pexels_api_url = format!("{base}/pexels");
    let urls = image_urls(&http, &settings, None, "Chapada dos Veadeiros", &tags, 3).await;
    assert_eq!(urls, vec!["https://images.pexels.com/photos/123/veadeiros.jpeg"]);
    let attributed = add_attribution("Texto.", &urls);
    assert!(attributed.contains("Foto Autor (Pexels License) — via Pexels"), "{attributed}");

    // 4. Everything down / no keys -> empty, never a placeholder.
    settings.pexels_api_key = String::new();
    settings.openverse_api_url = format!("{base}/wikimedia-down");
    let urls = image_urls(&http, &settings, None, "Chapada dos Veadeiros", &tags, 3).await;
    assert!(urls.is_empty());

    // 5. No real photo + Workers AI configured -> AI illustrative cover,
    //    credited as AI-generated and served by this API.
    let pool = db::connect("sqlite::memory:").await.unwrap();
    db::migrate(&pool).await.unwrap();
    settings.cf_ai_account_id = "conta-teste".to_string();
    settings.cf_ai_api_token = "token-de-teste".to_string();
    settings.cf_ai_image_api_url = format!("{base}/workers-ai");
    let urls = image_urls(
        &http,
        &settings,
        Some(&pool),
        "Chapada dos Veadeiros",
        &tags,
        3,
    )
    .await;
    assert_eq!(urls.len(), 1, "{urls:?}");
    assert!(
        urls[0].starts_with("https://blog-turismo-api.onrender.com/images/ai/")
            && urls[0].ends_with(".jpg"),
        "{}",
        urls[0]
    );
    let (with_img, cover) = insert_images(
        "Parágrafo um.\n\nParágrafo dois.\n\nParágrafo três.\n\nParágrafo quatro.",
        &urls,
        "Chapada dos Veadeiros",
    );
    assert_eq!(cover, urls[0]);
    assert!(
        with_img.contains("Imagem ilustrativa gerada por IA"),
        "{with_img}"
    );
    assert!(
        with_img.contains("![Imagem ilustrativa gerada por IA inspirada em"),
        "{with_img}"
    );

    // 6. AI not configured -> still no cover (never a placeholder).
    settings.cf_ai_api_token = String::new();
    let urls = image_urls(
        &http,
        &settings,
        Some(&pool),
        "Chapada dos Veadeiros",
        &tags,
        3,
    )
    .await;
    assert!(urls.is_empty());
}

#[tokio::test]
async fn destinations_iata_correto_e_seed_reconcilia_fila_pendente() {
    // IATA do próprio destino (não hub de outra cidade/país): regressão de
    // Melbourne=SYD, Marrakech=MAD, Cairo/Luxor/Zanzibar/Nairóbi=DOH etc.
    let iata_of = |dest: &str| {
        GLOBAL_DESTINATIONS
            .iter()
            .find(|(_, d, ..)| *d == dest)
            .map(|(.., iata)| *iata)
    };
    for (dest, expected) in [
        ("Melbourne", "MEL"),
        ("Marrakech", "RAK"),
        ("Auckland", "AKL"),
        ("Queenstown", "ZQN"),
        ("Gold Coast", "OOL"),
        ("Cairo", "CAI"),
        ("Luxor", "LXR"),
        ("Zanzibar", "ZNZ"),
        ("Nairóbi", "NBO"),
        ("Sydney", "SYD"),
        ("Doha", "DOH"),
        ("Madri", "MAD"),
    ] {
        assert_eq!(iata_of(dest), Some(expected), "IATA de {dest}");
    }

    // Fila já gravada com IATA errado: o seed reconcilia a linha 'pending'
    // sem duplicar tópicos e sem reescrever linha já gerada.
    let pool = db::connect("sqlite::memory:").await.unwrap();
    db::migrate(&pool).await.unwrap();
    assert_eq!(
        seed_topic_queue(&pool).await.unwrap() as usize,
        GLOBAL_DESTINATIONS.len()
    );
    let db::DbPool::Sqlite(p) = &pool else {
        panic!("sqlite esperado");
    };
    sqlx::query("UPDATE topic_queue SET iata_code = 'SYD' WHERE destination = 'Melbourne'")
        .execute(p)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE topic_queue SET iata_code = 'MAD', status = 'generated' \
         WHERE destination = 'Marrakech'",
    )
    .execute(p)
    .await
    .unwrap();

    assert_eq!(seed_topic_queue(&pool).await.unwrap(), 0, "seed idempotente");
    let mel: String =
        sqlx::query_scalar("SELECT iata_code FROM topic_queue WHERE destination = 'Melbourne'")
            .fetch_one(p)
            .await
            .unwrap();
    assert_eq!(mel, "MEL", "pendente reconciliado");
    let rak: String =
        sqlx::query_scalar("SELECT iata_code FROM topic_queue WHERE destination = 'Marrakech'")
            .fetch_one(p)
            .await
            .unwrap();
    assert_eq!(rak, "MAD", "gerado nao e reescrito");
}

// Posts redundantes arquivados (draft com published_at) nao podem ser
// apagados pelo cleanup nem aparecer como "relacionado" de outro post.
#[tokio::test]
async fn archived_redundant_post_survives_cleanup_and_is_never_related() {
    let (_app, state) = test_app(default_settings()).await;
    let mk = |title: &str, status: PostStatus| PostCreate {
        title: title.into(),
        summary: String::new(),
        content: "conteudo".into(),
        cover_image: None,
        status,
        scheduled_at: None,
        keywords: vec!["chapada veadeiros trilhas".into()],
        tags: vec!["Chapada dos Veadeiros".into()],
        kit_recommendations: vec![],
        travel_meta: TravelMeta::default(),
        structured_meta: StructuredMeta::default(),
        meta_title: String::new(),
        meta_description: String::new(),
        category_id: None,
        related_post_id: None,
    };
    let keeper = crud::create_post(&state.db, &mk("Chapada Guia Canonico", PostStatus::Published))
        .await
        .unwrap();
    // Redundante: nasceu publicado, depois arquivado como draft.
    let archived = crud::create_post(&state.db, &mk("Chapada Guia Repetido", PostStatus::Published))
        .await
        .unwrap();
    crud::update_post(
        &state.db,
        archived.id,
        &blog_turismo_api::schemas::PostUpdate {
            status: Some(PostStatus::Draft),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let plain_draft = crud::create_post(&state.db, &mk("Rascunho Nunca Publicado", PostStatus::Draft))
        .await
        .unwrap();
    for id in [archived.id, plain_draft.id] {
        crud::set_post_created_at(&state.db, id, utcnow() - Duration::days(90))
            .await
            .unwrap();
    }

    // Painel: arquivado nao conta como rascunho problematico.
    assert_eq!(crud::count_never_published_drafts(&state.db).await.unwrap(), 1);

    // Cleanup apaga so o rascunho que nunca foi publicado.
    let removed = crud::cleanup_stale_drafts(&state.db, 30).await.unwrap();
    assert_eq!(removed, 1);
    assert!(crud::get_post(&state.db, archived.id).await.unwrap().is_some());
    assert!(crud::get_post(&state.db, plain_draft.id).await.unwrap().is_none());

    // Backfill nunca escolhe o arquivado como relacionado.
    crud::backfill_related_posts(&state.db).await.unwrap();
    let keeper_after = crud::get_post(&state.db, keeper.id).await.unwrap().unwrap();
    assert!(keeper_after.related_post.is_none());

    // Mesmo com related_post_id apontando p/ o arquivado, o JOIN nao expoe.
    crud::update_post(
        &state.db,
        keeper.id,
        &blog_turismo_api::schemas::PostUpdate {
            related_post_id: Some(Some(archived.id)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let keeper_after = crud::get_post(&state.db, keeper.id).await.unwrap().unwrap();
    assert!(keeper_after.related_post.is_none());
}

// Trava anti-repetido: candidato quase igual a post publicado/agendado ou a
// tema ainda na fila e segurado antes de gerar; angulo distinto passa.
#[tokio::test]
async fn duplicate_guard_covers_posts_scheduled_and_queue() {
    let (_app, state) = test_app(default_settings()).await;
    let mk = |title: &str, status: PostStatus| PostCreate {
        title: title.into(),
        summary: String::new(),
        content: "conteudo".into(),
        cover_image: None,
        status,
        scheduled_at: None,
        keywords: vec![],
        tags: vec![],
        kit_recommendations: vec![],
        travel_meta: TravelMeta::default(),
        structured_meta: StructuredMeta::default(),
        meta_title: String::new(),
        meta_description: String::new(),
        category_id: None,
        related_post_id: None,
    };
    crud::create_post(
        &state.db,
        &mk(
            "Praias do Nordeste: guia prático e completo",
            PostStatus::Published,
        ),
    )
    .await
    .unwrap();
    crud::create_post(
        &state.db,
        &mk("Seul na Coreia do Sul: palácios e transporte", PostStatus::Scheduled),
    )
    .await
    .unwrap();

    // Par real de 30/12/2026: parafrase do post publicado e barrada.
    let hit = find_duplicate_topic(
        &state.db,
        "As melhores praias do Nordeste para visitar o ano todo",
        None,
    )
    .await
    .unwrap();
    assert!(hit.is_some(), "parafrase do Nordeste deveria ser segurada");

    // Agendado tambem barra.
    assert!(find_duplicate_topic(&state.db, "Palácios de Seul: roteiro completo", None)
        .await
        .unwrap()
        .is_some());

    // Tema ainda na fila barra candidato de outra rota...
    seed_topic_queue(&state.db).await.unwrap();
    let hit = find_duplicate_topic(&state.db, "Vinícolas de Mendoza: roteiro completo", None)
        .await
        .unwrap();
    assert!(
        hit.as_deref().is_some_and(|h| h.contains("fila")),
        "esperava bloqueio pela fila, veio: {hit:?}"
    );
    // ...mas o proprio tema da fila nao se bloqueia.
    assert!(find_duplicate_topic(
        &state.db,
        "Mendoza na Argentina: vinícolas e Cordilheira",
        Some(1),
    )
    .await
    .unwrap()
    .is_none());

    // Angulo distinto no mesmo destino passa.
    assert!(find_duplicate_topic(
        &state.db,
        "Onde comer em Lisboa: restaurantes e mercados",
        None,
    )
    .await
    .unwrap()
    .is_none());
}

#[tokio::test]
async fn hourly_tenta_ate_publicar_e_respeita_teto() {
    // Mock: primária sempre fora; reserva falha na 1ª chamada de geração e
    // depois entrega artigo válido. Tema 1 morre na IA, tema 2 publica na
    // MESMA janela (não espera o próximo horário).
    let fallback_calls = Arc::new(AtomicUsize::new(0));
    let f_cnt = fallback_calls.clone();
    let ok_content = json!({
        "title": "Guia Completo de Lisboa.",
        "meta_title": "Guia Lisboa",
        "meta_description": "desc",
        "summary": "Resumo prático de Lisboa.",
        "content": format!("## O que fazer\n\n{}", "Lisboa tem bairros históricos e mirantes incríveis. ".repeat(20)),
        "keywords": ["lisboa", "portugal"],
        "tags": ["lisboa", "europa"],
        "facts": {"melhor_epoca": "primavera"}
    })
    .to_string();
    let mock_router = Router::new()
        .route(
            "/primary/chat/completions",
            post(|| async { (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": "down"}))) }),
        )
        .route(
            "/fallback/chat/completions",
            post(move || {
                let c = f_cnt.clone();
                let content = ok_content.clone();
                async move {
                    // 3 retries da reserva no tema 1, sucesso no tema 2.
                    if c.fetch_add(1, Ordering::SeqCst) < 3 {
                        (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": "down"})))
                    } else {
                        (
                            StatusCode::OK,
                            Json(json!({"choices": [{"finish_reason": "stop", "message": {"content": content}}]})),
                        )
                    }
                }
            }),
        )
        .route("/empty", get(|| async { (StatusCode::NOT_FOUND, "") }))
        .route(
            "/wikimedia",
            get(|| async {
                Json(json!({"query": {"pages": {"1": {
                    "index": 1,
                    "title": "File:Lisboa vista do mirante.jpg",
                    "imageinfo": [{
                        "thumburl": "https://upload.wikimedia.org/wikipedia/commons/thumb/lisboa-vista.jpg/1200px-lisboa-vista.jpg",
                        "mime": "image/jpeg",
                        "width": 2400,
                        "height": 1600,
                        "extmetadata": {
                            "Artist": {"value": "Autor Teste"},
                            "LicenseShortName": {"value": "CC BY-SA 4.0"}
                        }
                    }]
                }}}}))
            }),
        );
    let base = spawn_mock_server(mock_router).await;
    let mut settings = default_settings();
    settings.wikimedia_api_url = format!("{base}/wikimedia");
    settings.ai_base_url = format!("{base}/primary");
    settings.ai_api_key = "k".into();
    settings.ai_model = "m".into();
    settings.ai_fallback_base_url = format!("{base}/fallback");
    settings.ai_fallback_api_key = "k".into();
    settings.ai_fallback_model = "fbm".into();

    let pool = db::connect("sqlite::memory:").await.unwrap();
    db::migrate(&pool).await.unwrap();
    let http = reqwest::Client::new();
    let ai = AiService::from_settings(http.clone(), &settings)
        .with_retry_delay_ms(0)
        .with_research_endpoints(ResearchEndpoints {
            wiki_pt_base: format!("{base}/empty"),
            wiki_en_base: format!("{base}/empty"),
            wikidata_base: format!("{base}/empty"),
            nominatim_base: format!("{base}/empty"),
            pubmed_base: format!("{base}/empty"),
            news_api_base: format!("{base}/empty"),
        });
    let state = AppState::new(pool.clone(), settings.clone()).with_ai(ai);
    let app = build_router(state.clone());

    let (st, _, body) = send(&app, "POST", "/generate/hourly?publish=true", Some("teste123"), None).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let generated: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(generated["status"], "published", "{body}");

    // Repetido na frente da fila: pula e publica o próximo na mesma janela.
    let pool2 = db::connect("sqlite::memory:").await.unwrap();
    db::migrate(&pool2).await.unwrap();
    crud::create_post(
        &pool2,
        &PostCreate {
            title: "Roteiro completo em Bonito MS: flutuação e grutas".into(),
            summary: "Resumo".into(),
            content: "## Bonito\n\nTexto.".into(),
            cover_image: None,
            status: PostStatus::Published,
            scheduled_at: None,
            keywords: vec![],
            tags: vec![],
            kit_recommendations: vec![],
            travel_meta: TravelMeta::default(),
            structured_meta: StructuredMeta::default(),
            meta_title: String::new(),
            meta_description: String::new(),
            category_id: None,
            related_post_id: None,
        },
    )
    .await
    .unwrap();
    let ai2 = AiService::from_settings(http.clone(), &settings)
        .with_retry_delay_ms(0)
        .with_research_endpoints(ResearchEndpoints {
            wiki_pt_base: format!("{base}/empty"),
            wiki_en_base: format!("{base}/empty"),
            wikidata_base: format!("{base}/empty"),
            nominatim_base: format!("{base}/empty"),
            pubmed_base: format!("{base}/empty"),
            news_api_base: format!("{base}/empty"),
        });
    let state2 = AppState::new(pool2, settings.clone()).with_ai(ai2);
    let app2 = build_router(state2.clone());
    let (st, _, body) = send(&app2, "POST", "/generate/hourly?publish=true", Some("teste123"), None).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["status"], "published");
    let queue = crud::count_queue_by_status(&state2.db).await.unwrap();
    assert!(queue.get("skipped").copied().unwrap_or(0) >= 1, "{queue:?}");

    // Tudo falhando: para no teto (6 temas), erro visível, sem loop infinito.
    let primary_calls = Arc::new(AtomicUsize::new(0));
    let p_cnt = primary_calls.clone();
    let down_router = Router::new()
        .route(
            "/primary/chat/completions",
            post(move || {
                let c = p_cnt.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": "down"})))
                }
            }),
        )
        .route("/empty", get(|| async { (StatusCode::NOT_FOUND, "") }));
    let down_base = spawn_mock_server(down_router).await;
    let mut down_settings = default_settings();
    down_settings.ai_base_url = format!("{down_base}/primary");
    down_settings.ai_api_key = "k".into();
    down_settings.ai_model = "m".into();
    let pool3 = db::connect("sqlite::memory:").await.unwrap();
    db::migrate(&pool3).await.unwrap();
    let down_ai = AiService::from_settings(http, &down_settings)
        .with_retry_delay_ms(0)
        .with_research_endpoints(ResearchEndpoints {
            wiki_pt_base: format!("{down_base}/empty"),
            wiki_en_base: format!("{down_base}/empty"),
            wikidata_base: format!("{down_base}/empty"),
            nominatim_base: format!("{down_base}/empty"),
            pubmed_base: format!("{down_base}/empty"),
            news_api_base: format!("{down_base}/empty"),
        });
    let state3 = AppState::new(pool3, down_settings).with_ai(down_ai);
    let app3 = build_router(state3);
    let (st, _, body) = send(&app3, "POST", "/generate/hourly?publish=true", Some("teste123"), None).await;
    assert_eq!(st, StatusCode::BAD_GATEWAY, "{body}");
    // 6 temas x 3 retries da primária = teto respeitado.
    assert_eq!(primary_calls.load(Ordering::SeqCst), 18);
}
