use std::time::Duration;

use chrono::Utc;
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use quick_xml::{events::Event, Reader};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::DEFAULT_SITE_URL;

pub const INDEXING_SCOPE: &str = "https://www.googleapis.com/auth/indexing";
pub const INDEXING_ENDPOINT: &str = "https://indexing.googleapis.com/v3/urlNotifications:publish";
pub const OAUTH_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

#[derive(Debug, Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default)]
    token_uri: Option<String>,
}

#[derive(Debug, Serialize)]
struct JwtClaims<'a> {
    iss: &'a str,
    scope: &'a str,
    aud: &'a str,
    exp: i64,
    iat: i64,
}

pub async fn get_access_token(client: &Client, credentials_source: &str) -> Result<String, String> {
    let raw_json = if std::path::Path::new(credentials_source).is_file() {
        tokio::fs::read_to_string(credentials_source)
            .await
            .map_err(|e| format!("Falha ao ler arquivo de credenciais: {e}"))?
    } else {
        credentials_source.to_string()
    };

    let sa: ServiceAccount = serde_json::from_str(&raw_json)
        .map_err(|e| format!("Credenciais JSON inválidas: {e}"))?;
    let token_uri = sa
        .token_uri
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(OAUTH_TOKEN_URL);

    let now = Utc::now().timestamp();
    let claims = JwtClaims {
        iss: &sa.client_email,
        scope: INDEXING_SCOPE,
        aud: token_uri,
        iat: now,
        exp: now + 3600,
    };

    let key = EncodingKey::from_rsa_pem(sa.private_key.as_bytes())
        .map_err(|e| format!("Chave privada RSA inválida: {e}"))?;
    let assertion = encode(&Header::new(Algorithm::RS256), &claims, &key)
        .map_err(|e| format!("Falha ao assinar JWT: {e}"))?;

    let resp = client
        .post(token_uri)
        .timeout(Duration::from_secs(20))
        .form(&[
            ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
            ("assertion", assertion.as_str()),
        ])
        .send()
        .await
        .map_err(|e| format!("Erro ao solicitar token OAuth2: {e}"))?;

    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("OAuth2 recusado: {body}"));
    }

    let payload: Value = resp
        .json()
        .await
        .map_err(|e| format!("Resposta OAuth2 inválida: {e}"))?;
    payload
        .get("access_token")
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
        .ok_or_else(|| "access_token ausente na resposta OAuth2".to_string())
}

pub fn parse_sitemap_locs(xml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    // No trim_text: entities arrive as separate GeneralRef events
    // (a loc with `?a=1&amp;b=2` is Text + GeneralRef + Text), so
    // accumulate the whole loc and trim once at `</loc>`.
    let mut buf = Vec::new();
    let mut in_loc = false;
    let mut current = String::new();
    let mut locs = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let local = e.local_name();
                if local.as_ref() == b"loc" {
                    in_loc = true;
                    current.clear();
                }
            }
            Ok(Event::End(ref e)) => {
                let local = e.local_name();
                if local.as_ref() == b"loc" && in_loc {
                    in_loc = false;
                    let s = current.trim().to_string();
                    if !s.is_empty() {
                        locs.push(s);
                    }
                }
            }
            Ok(Event::Text(e)) if in_loc => {
                if let Ok(t) = e.xml10_content() {
                    if let Ok(t) = quick_xml::escape::unescape(&t) {
                        current.push_str(&t);
                    }
                }
            }
            Ok(Event::CData(e)) if in_loc => {
                if let Ok(t) = std::str::from_utf8(e.as_ref()) {
                    current.push_str(t);
                }
            }
            Ok(Event::GeneralRef(e)) if in_loc => {
                crate::services::push_general_ref(&mut current, &e);
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    locs
}

pub async fn fetch_sitemap_urls(client: &Client, sitemap_url: Option<&str>) -> Result<Vec<String>, String> {
    let target = sitemap_url
        .map(str::to_string)
        .unwrap_or_else(|| format!("{DEFAULT_SITE_URL}/sitemap.xml"));
    println!("Buscando sitemap em: {target}...");
    let resp = client
        .get(&target)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("Erro ao buscar sitemap: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Sitemap retornou HTTP {}", resp.status()));
    }
    let xml = resp
        .text()
        .await
        .map_err(|e| format!("Erro ao ler sitemap XML: {e}"))?;
    Ok(parse_sitemap_locs(&xml))
}

pub async fn run_index_google(
    client: &Client,
    credentials: Option<String>,
    url: Option<String>,
    limit: usize,
) -> Result<(), String> {
    let creds = credentials
        .or_else(|| std::env::var("GOOGLE_CREDENTIALS").ok())
        .or_else(|| std::env::var("GOOGLE_APPLICATION_CREDENTIALS").ok())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Credenciais da conta de serviço não informadas (--credentials ou GOOGLE_CREDENTIALS).".to_string())?;

    println!("{}", "=".repeat(65));
    println!(" GOOGLE CLOUD INDEXING API - BLOG TURISMO");
    println!("{}", "=".repeat(65));
    println!("\n[1/3] Autenticando com o Google Cloud...");
    let token = get_access_token(client, &creds).await?;
    println!("  [OK] Token OAuth 2.0 gerado com sucesso!");

    let urls = match url {
        Some(u) => vec![u],
        None => {
            let list = fetch_sitemap_urls(client, None).await?;
            println!("  [OK] Encontradas {} URLs no sitemap.", list.len());
            list
        }
    };
    if urls.is_empty() {
        println!("Nenhuma URL para indexar.");
        return Ok(());
    }

    let targets: Vec<String> = urls.into_iter().take(limit).collect();
    println!(
        "\n[2/3] Submetendo {} URLs para a Google Indexing API...",
        targets.len()
    );

    let mut success_count = 0usize;
    let mut quota_reached = false;
    for (idx, target_url) in targets.iter().enumerate() {
        let resp = client
            .post(INDEXING_ENDPOINT)
            .timeout(Duration::from_secs(20))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "url": target_url, "type": "URL_UPDATED" }))
            .send()
            .await;

        match resp {
            Ok(r) => {
                let code = r.status().as_u16();
                let body = r.text().await.unwrap_or_default();
                if code == 200 {
                    println!("  [{}/{}] [HTTP 200] OK -> {target_url}", idx + 1, targets.len());
                    success_count += 1;
                } else if code == 429 {
                    println!("  [ALERTA] Cota diária de 200 requisições do Google atingida (HTTP 429).");
                    quota_reached = true;
                    break;
                } else if code == 403 {
                    println!("  [{}/{}] [HTTP 403] Permissão negada: {body}", idx + 1, targets.len());
                    break;
                } else {
                    println!("  [{}/{}] [HTTP {code}] {target_url} -> {body}", idx + 1, targets.len());
                }
            }
            Err(e) => {
                println!("  [{}/{}] [ERRO] {target_url}: {e}", idx + 1, targets.len());
            }
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    println!("\n[3/3] Resumo da execução:");
    println!("  - URLs enviadas com sucesso: {success_count}/{}", targets.len());
    if quota_reached {
        println!("  - Nota: Cota de hoje concluída. O restante pode ser enviado amanhã.");
    }
    println!("{}", "=".repeat(65));
    Ok(())
}
