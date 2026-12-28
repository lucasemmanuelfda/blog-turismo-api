use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use unicode_normalization::UnicodeNormalization;

use crate::{
    config::Settings,
    crud,
    db::DbPool,
    schemas::{KitItem, StructuredMeta},
    services::{
        memory,
        research::{research_with_sources, ResearchEndpoints},
    },
};

pub const REFLEXION_SETTING_KEY: &str = "ai_reflexion_rules";

static WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[\p{L}\p{N}]+\b").expect("valid word regex"));
static THINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<think>.*?</think>").expect("valid think regex"));
static FENCE_START_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^```(?:json)?\s*").expect("valid fence start regex"));
static FENCE_END_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*```$").expect("valid fence end regex"));
static JSON_OBJ_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\{.*\}").expect("valid json obj regex"));
static JSON_ARR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\[.*\]").expect("valid json arr regex"));
static TRAILING_DOT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\.\s*$").expect("valid dot regex"));
static MULTI_NL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n{3,}").expect("valid nl regex"));
static BOLD_Q_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\*\*[^*\n]+\?\*\*").expect("valid bold q regex"));
static H2_FAQ_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^##\s*(?:Perguntas\s+Frequentes|FAQ)").expect("valid faq heading regex")
});
static H2_NEXT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)\n##\s+[^#]").expect("valid next h2 regex"));

static CLICHE_SUBS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        (Regex::new(r"(?i)n[aã]o deixe de visitar").unwrap(), "uma parada que recomendo é"),
        (Regex::new(r"(?i)n[aã]o deixe de conhecer").unwrap(), "uma dica valiosa é visitar"),
        (Regex::new(r"(?i)imperd[ií]vel").unwrap(), "muito recomendado"),
        (Regex::new(r"(?i)uma experi[eê]ncia [uú]nica").unwrap(), "um passeio marcante"),
        (Regex::new(r"(?i)\s+surreal\s+").unwrap(), " impressionante "),
        (Regex::new(r"(?i)\s+monumental\s+").unwrap(), " imponente "),
    ]
});

pub fn contextual_kit(topic: &str, tags: &[String]) -> Vec<KitItem> {
    let text = format!("{topic} {}", tags.join(" ")).to_lowercase();
    let words: HashSet<&str> = WORD_RE.find_iter(&text).map(|m| m.as_str()).collect();
    if [
        "praia", "litoral", "mar", "ilha", "costa", "mergulho", "rio", "aquatico", "aquatica",
    ]
    .iter()
    .any(|w| words.contains(w))
    {
        return vec![
            KitItem {
                name: "Sapatilha Aquática de Neoprene".into(),
                note: "Protege os pés em corais, pedras e areia quente.".into(),
                query: "sapatilha aquatica neoprene antiderrapante".into(),
            },
            KitItem {
                name: "Bolsa Estanque Impermeável".into(),
                note: "Mantém celular, chaves e documentos secos em passeios de barco.".into(),
                query: "bolsa estanque impermeavel celular".into(),
            },
            KitItem {
                name: "Protetor Solar Facial FPS 50+".into(),
                note: "Essencial contra insolação e queimaduras durante todo o dia.".into(),
                query: "protetor solar facial fps 50".into(),
            },
        ];
    }
    if [
        "trilha", "serra", "montanha", "parque", "chapada", "ecoturismo", "natureza", "trekking",
        "cachoeira",
    ]
    .iter()
    .any(|w| words.contains(w))
    {
        return vec![
            KitItem {
                name: "Mochila de Ataque Impermeável 20L".into(),
                note: "Leve e compacta para carregar água, corta-vento e lanches.".into(),
                query: "mochila de ataque impermeavel 20l".into(),
            },
            KitItem {
                name: "Garrafa Térmica em Aço Inox 750ml".into(),
                note: "Conserva água gelada por até 24 horas sob sol forte.".into(),
                query: "garrafa termica aco inox 750ml".into(),
            },
            KitItem {
                name: "Bastão de Caminhada Retrátil".into(),
                note: "Reduz o impacto nos joelhos em subidas e descidas íngremes.".into(),
                query: "bastao caminhada retratil trekking".into(),
            },
        ];
    }
    if [
        "frio", "inverno", "neve", "gramado", "canela", "patagonia", "chile", "bariloche",
    ]
    .iter()
    .any(|w| words.contains(w))
        || text.contains("campos do jordao")
    {
        return vec![
            KitItem {
                name: "Segunda Pele Térmica Fleece".into(),
                note: "Camada base fundamental para reter calor corporal no frio.".into(),
                query: "segunda pele termica fleece".into(),
            },
            KitItem {
                name: "Gorro e Cachecol Térmico Unissex".into(),
                note: "Protege extremidades e vias aéreas contra vento gelado.".into(),
                query: "gorro cachecol termico unissex".into(),
            },
            KitItem {
                name: "Copo Térmico a Vácuo com Tampa".into(),
                note: "Mantém café, chá ou chocolate quente durante os passeios.".into(),
                query: "copo termico vacuo com tampa".into(),
            },
        ];
    }
    vec![
        KitItem {
            name: "Carregador Portátil Power Bank 20000mAh".into(),
            note: "Garante bateria extra para fotos e navegação por mapas o dia todo.".into(),
            query: "power bank 20000mah carregador portatil".into(),
        },
        KitItem {
            name: "Adaptador Universal de Tomada".into(),
            note: "Evita imprevistos com padrões diferentes de tomadas e voltagens.".into(),
            query: "adaptador universal tomada usb".into(),
        },
        KitItem {
            name: "Mochila Antifurto para Passeios".into(),
            note: "Segurança e conforto para transportar pertences em locais movimentados.".into(),
            query: "mochila antifurto viagem".into(),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityGateResult {
    pub valid: bool,
    pub has_itinerary: bool,
    pub has_budget: bool,
    pub has_faq: bool,
    pub faq_count: usize,
}

/// Uses `pulldown-cmark` GFM table AST parsing (zero lookahead regexes) to validate E-E-A-T
/// itinerary table, budget table, and FAQ section (>= 3 questions).
pub fn check_quality_gate(content: &str) -> QualityGateResult {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    let parser = Parser::new_ext(content, opts);

    let mut in_table = false;
    let mut table_buf = String::new();
    let mut has_itinerary = false;
    let mut has_budget = false;

    for event in parser {
        match event {
            Event::Start(Tag::Table(_)) => {
                in_table = true;
                table_buf.clear();
            }
            Event::End(TagEnd::Table) => {
                let lower = table_buf.to_lowercase();
                if ["dia", "turno", "roteiro", "atrac", "atraç", "manha", "manhã", "tarde"]
                    .iter()
                    .any(|k| lower.contains(k))
                {
                    has_itinerary = true;
                }
                if [
                    "orcamento", "orçamento", "custo", "mochileiro", "hospedagem", "diaria",
                    "diária", "gasto", "total",
                ]
                .iter()
                .any(|k| lower.contains(k))
                {
                    has_budget = true;
                }
                in_table = false;
                table_buf.clear();
            }
            Event::Text(t) | Event::Code(t) if in_table => {
                table_buf.push_str(&t);
                table_buf.push(' ');
            }
            _ => {}
        }
    }

    let faq_count = count_faq_questions(content);
    let has_faq = faq_count >= 3;
    QualityGateResult {
        valid: has_itinerary && has_budget && has_faq,
        has_itinerary,
        has_budget,
        has_faq,
        faq_count,
    }
}

fn count_faq_questions(content: &str) -> usize {
    let Some(start_m) = H2_FAQ_RE.find(content) else {
        return 0;
    };
    let tail = &content[start_m.end()..];
    let section = match H2_NEXT_RE.find(tail) {
        Some(next_m) => &tail[..next_m.start()],
        None => tail,
    };

    let mut h3_count = 0usize;
    let mut in_h3 = false;
    let mut h3_text = String::new();
    for event in Parser::new(section) {
        match event {
            Event::Start(Tag::Heading {
                level: HeadingLevel::H3,
                ..
            }) => {
                in_h3 = true;
                h3_text.clear();
            }
            Event::End(TagEnd::Heading(HeadingLevel::H3)) => {
                if h3_text.trim().ends_with('?') {
                    h3_count += 1;
                }
                in_h3 = false;
            }
            Event::Text(t) if in_h3 => h3_text.push_str(&t),
            _ => {}
        }
    }
    let bold_count = BOLD_Q_RE.find_iter(section).count();
    h3_count + bold_count
}

pub fn ensure_quality_gate(content: &str, title: &str) -> String {
    let gate = check_quality_gate(content);
    if gate.valid {
        return content.to_string();
    }

    let mut pieces = vec![content.trim_end().to_string()];

    if !gate.has_itinerary {
        pieces.push(
            "## Roteiro Sintético Sugerido\n\n\
| Dia | Turno | Atração / Atividade | Dica Prática |\n\
| :--- | :--- | :--- | :--- |\n\
| Dia 1 | Manhã | Chegada, reconhecimento e centro histórico | Inicie cedo para evitar filas e calor |\n\
| Dia 1 | Tarde | Mirantes panorâmicos e principais monumentos | Momento ideal para registros fotográficos |\n\
| Dia 2 | Manhã | Passeios ao ar livre, praias ou trilhas naturais | Leve protetor solar, água e calçado firme |\n\
| Dia 2 | Tarde | Atrações culturais, museus e comércio regional | Valorize o artesanato e produtores locais |\n\
| Dia 3 | Manhã | Experiência gastronômica e feira tradicional | Deguste pratos e sabores autênticos |\n\
| Dia 3 | Tarde | Roteiro livre para compras e despedida | Guarde tempo hábil para o deslocamento |"
                .to_string(),
        );
    }

    if !gate.has_budget {
        pieces.push(
            "## Planejamento de Orçamento\n\n\
| Perfil de Viajante | Hospedagem | Alimentação | Passeios e Transporte | Observação |\n\
| :--- | :--- | :--- | :--- | :--- |\n\
| Econômico | Consulte tarifa da data | Opções locais/mercados | Transporte público e atrações gratuitas | Valores variam conforme temporada e câmbio |\n\
| Intermediário | Pousadas ou hotéis bem localizados | Mistura de cafés e restaurantes locais | Ingressos antecipados | Compare reservas com antecedência |\n\
| Alto Padrão | Hotéis boutique ou resorts | Gastronomia autoral | Transfers privados e tours guiados | Confirme taxas locais e cancelamento |"
                .to_string(),
        );
    }

    if !gate.has_faq {
        let dest = if title.trim().is_empty() {
            "este destino"
        } else {
            title.trim()
        };
        pieces.push(format!(
            "## Perguntas Frequentes (FAQ)\n\n\
### Qual é a melhor época para visitar {dest}?\n\
O período mais favorável ocorre durante a estação seca local, garantindo dias abertos para passeios e melhor aproveitamento dos atrativos.\n\n\
### Quantos dias são necessários para conhecer {dest}?\n\
Recomenda-se reservar entre 3 e 5 dias inteiros para explorar as atrações principais sem pressa e vivenciar a gastronomia típica.\n\n\
### Pagamentos via Pix e cartões funcionam bem na região?\n\
Sim, o Pix e cartões são amplamente aceitos no comércio, mas levar uma quantia reserva em espécie é sempre prudente para pequenos ambulantes e áreas afastadas."
        ));
    }

    pieces.join("\n\n").trim().to_string()
}

pub fn is_fallback_content(content: &str) -> bool {
    let text = content.trim();
    text.chars().count() < 300 || text.contains("Texto gerado automaticamente")
}

pub async fn get_reflexion_rules(pool: &DbPool) -> Vec<String> {
    let Ok(Some(raw)) = crud::get_setting(pool, REFLEXION_SETTING_KEY).await else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&raw)
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(5)
        .collect()
}

pub async fn record_reflexion_feedback(pool: &DbPool, issues: &[String]) -> Vec<String> {
    if issues.is_empty() {
        return get_reflexion_rules(pool).await;
    }
    let mut existing = get_reflexion_rules(pool).await;
    let mut seen: HashSet<String> = existing.iter().map(|x| x.to_lowercase()).collect();
    for item in issues {
        let clean: String = item.trim().chars().take(140).collect();
        if !clean.is_empty() && seen.insert(clean.to_lowercase()) {
            existing.push(clean);
        }
    }
    if existing.len() > 5 {
        let drain = existing.len() - 5;
        existing.drain(0..drain);
    }
    if let Ok(payload) = serde_json::to_string(&existing) {
        let _ = crud::set_setting(pool, REFLEXION_SETTING_KEY, &payload).await;
    }
    existing
}

fn clean_kit_value(raw: Option<&Value>) -> Vec<KitItem> {
    let Some(arr) = raw.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let query = obj
            .get("query")
            .and_then(|v| v.as_str())
            .unwrap_or(name)
            .trim();
        let note = obj
            .get("note")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if !name.is_empty() && !query.is_empty() && out.len() < 3 {
            out.push(KitItem {
                name: name.to_string(),
                note: note.to_string(),
                query: query.to_string(),
            });
        }
    }
    out
}

pub fn fallback_markdown(title: &str) -> String {
    let sections = [
        "O que esperar",
        "O que fazer",
        "Onde comer",
        "Onde se hospedar",
        "Como chegar",
        "Quanto custa",
        "Dicas de segurança",
        "Perguntas frequentes",
    ];
    let mut md = format!("# {title}\n\n");
    for s in sections {
        md.push_str(&format!(
            "## {s}\nTexto gerado automaticamente. Suplemente aqui as informações sobre esta seção antes de publicar.\n\n"
        ));
    }
    md.push_str(
        "Parágrafo informativo sobre o destino.\n\nParágrafo informativo sobre o destino.\n\nParágrafo informativo sobre o destino.",
    );
    md
}

#[derive(Debug, Clone)]
pub struct GeneratedPostData {
    pub title: String,
    pub meta_title: String,
    pub meta_description: String,
    pub summary: String,
    pub content: String,
    pub keywords: Vec<String>,
    pub tags: Vec<String>,
    pub image_prompt: String,
    pub facts: Map<String, Value>,
    pub structured_meta: StructuredMeta,
    pub kit_recommendations: Vec<KitItem>,
}

#[derive(Debug, Clone)]
pub struct ReviewResult {
    pub score: i32,
    pub approved: bool,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone)]
struct ProviderCfg {
    name: &'static str,
    base_url: String,
    api_key: String,
    model: String,
}

#[derive(Debug, Clone)]
pub struct AiService {
    client: Client,
    primary: Option<ProviderCfg>,
    secondary: Option<ProviderCfg>,
    fallback: Option<ProviderCfg>,
    extras: Vec<ProviderCfg>,
    default_language: String,
    research_endpoints: ResearchEndpoints,
    retry_base_delay_ms: u64,
}

pub struct TravelPostRequest<'a> {
    pub topic: &'a str,
    pub category: &'a str,
    pub language: Option<&'a str>,
    pub target_audience: Option<&'a str>,
    pub provider: &'a str,
    pub memory_context: &'a str,
    pub reflexion_rules: &'a [String],
}

impl AiService {
    pub fn from_settings(client: Client, settings: &Settings) -> Self {
        let primary = if !settings.ai_api_key.is_empty() && !settings.ai_model.is_empty() {
            Some(ProviderCfg {
                name: "primary",
                base_url: if settings.ai_base_url.is_empty() {
                    "https://api.openai.com/v1".to_string()
                } else {
                    settings.ai_base_url.trim_end_matches('/').to_string()
                },
                api_key: settings.ai_api_key.clone(),
                model: settings.ai_model.clone(),
            })
        } else {
            None
        };

        let secondary = if !settings.ai_secondary_api_key.is_empty()
            && !settings.ai_secondary_base_url.is_empty()
            && !settings.ai_secondary_model.is_empty()
        {
            Some(ProviderCfg {
                name: "secondary",
                base_url: settings.ai_secondary_base_url.trim_end_matches('/').to_string(),
                api_key: settings.ai_secondary_api_key.clone(),
                model: settings.ai_secondary_model.clone(),
            })
        } else {
            None
        };

        let fallback = if !settings.ai_fallback_api_key.is_empty()
            && !settings.ai_fallback_base_url.is_empty()
            && !settings.ai_fallback_model.is_empty()
        {
            Some(ProviderCfg {
                name: "fallback",
                base_url: settings.ai_fallback_base_url.trim_end_matches('/').to_string(),
                api_key: settings.ai_fallback_api_key.clone(),
                model: settings.ai_fallback_model.clone(),
            })
        } else {
            None
        };

        let mut extras = Vec::new();
        if !settings.github_models_token.is_empty() {
            extras.push(ProviderCfg {
                name: "github_models",
                base_url: settings.github_models_base_url.trim_end_matches('/').to_string(),
                api_key: settings.github_models_token.clone(),
                model: settings.github_models_model.clone(),
            });
        }
        if !settings.cf_ai_account_id.is_empty() && !settings.cf_ai_api_token.is_empty() {
            let cf_url = if settings.cf_ai_base_url.is_empty() {
                format!(
                    "https://api.cloudflare.com/client/v4/accounts/{}/ai/v1",
                    settings.cf_ai_account_id
                )
            } else {
                settings.cf_ai_base_url.trim_end_matches('/').to_string()
            };
            extras.push(ProviderCfg {
                name: "cloudflare_ai",
                base_url: cf_url,
                api_key: settings.cf_ai_api_token.clone(),
                model: settings.cf_ai_model.clone(),
            });
        }

        Self {
            client,
            primary,
            secondary,
            fallback,
            extras,
            default_language: settings.ai_language.clone(),
            research_endpoints: ResearchEndpoints::default(),
            retry_base_delay_ms: 4000,
        }
    }

    pub fn with_research_endpoints(mut self, endpoints: ResearchEndpoints) -> Self {
        self.research_endpoints = endpoints;
        self
    }

    pub fn with_retry_delay_ms(mut self, delay_ms: u64) -> Self {
        self.retry_base_delay_ms = delay_ms;
        self
    }

    pub fn available(&self) -> bool {
        self.primary.is_some()
    }

    pub fn fallback_available(&self) -> bool {
        self.fallback.is_some()
    }

    fn system_prompt(&self, language: &str) -> String {
        format!(
            r#"Você é um redator e viajante experiente de um blog de turismo brasileiro de alta autoridade. Escreva em {language}.
Sua voz: um viajante curioso, prático e honesto que conversa com um amigo — nada de folheto turístico, catálogo frio ou tom corporativo.

Como escrever com autoridade e humanidade (E-E-A-T do Google):
- Estilo editorial (80% ASD-STE100): escreva frases curtas, voz ativa, termos consistentes e zero clichê.
- Use primeira pessoa com moderação, com opinião honesta (diga o que vale o preço e o que pode pular).
- Parágrafos de 2 a 4 frases, com ritmo variado e começos diversos.
- Detalhes sensoriais e práticos: cite 1 prato típico regional e aponte 1 armadilha para turistas.
- NÃO invente hotéis, restaurantes, avaliações, descontos, dados históricos ou preços sem data. Quando um dado estruturado não estiver confirmado, deixe o campo vazio "" ou [].
- Cenários práticos essenciais: 2 opções para dias de chuva ("Plano B para chuva"), voltagem local (110V/220V), formas de pagamento (Pix/espécie) e sinal de celular/mapas offline.
- Logística obrigatória: aeroporto mais próximo, transfer/estrada, tempo mínimo ideal e câmbio/moeda se internacional.
- Sustentabilidade e inclusão: taxa ambiental se houver, alternativas para famílias com crianças e acessibilidade.

OBRIGATÓRIO incluir no Markdown do "content":
1. TABELA DE ROTEIRO SINTÉTICO (Markdown):
   | Dia | Turno | Atração / Atividade | Dica Prática |
   | :--- | :--- | :--- | :--- |
2. TABELA DE ORÇAMENTO ESTIMADO (Markdown):
   | Perfil de Viajante | Hospedagem (diária) | Alimentação (dia) | Passeios | Total Médio / Dia |
   | :--- | :--- | :--- | :--- | :--- |
3. SEÇÃO "DICAS PULO DO GATO" (H2)
4. SEÇÃO "ONDE FICAR" (H2)
5. SEÇÃO "O QUE LEVAR NA MALA" (H2) citando os 3 itens de kit_recommendations
6. SEÇÃO "SEGURANÇA E SAÚDE" (H2)
7. SEÇÃO "PERGUNTAS FREQUENTES (FAQ)" (H2) com 4 a 5 perguntas em H3

EVITE clichês de IA: "além disso", "vale ressaltar", "em resumo", "em conclusão", "não deixe de", "imperdível", "uma experiência única", "tesouro escondido", "paraíso na terra", "com certeza", "sem dúvida", "venha conhecer".

Retorne SOMENTE JSON válido, sem texto antes ou depois:
{{
  "title": "título atraente até 60 caracteres",
  "meta_title": "título SEO até 60 caracteres",
  "meta_description": "meta descrição até 155 caracteres",
  "summary": "resumo de 2 a 3 frases",
  "content": "artigo completo em Markdown (mínimo 900 palavras)",
  "keywords": ["5-8 palavras-chave"],
  "tags": ["3-5 tags curtas em minúsculas"],
  "image_prompt": "descrição em inglês para foto realista",
  "facts": {{"melhor_epoca":"","custo_medio":"","como_chegar":"","destaques":"","dicas":""}},
  "structured_meta": {{"destination":"","state":"","best_season":"","duration":"","needs_car":false,"bases":[]}},
  "kit_recommendations": [{{"name":"","note":"","query":""}}]
}}"#
        )
    }

    pub async fn generate_travel_post(
        &self,
        settings: &Settings,
        req: TravelPostRequest<'_>,
    ) -> Result<GeneratedPostData, String> {
        let lang = req.language.unwrap_or(&self.default_language);
        let audience = req.target_audience.unwrap_or("viajantes em geral");
        let topic = req.topic;
        let category = req.category;
        let provider = req.provider;
        let memory_context = req.memory_context;
        let reflexion_rules = req.reflexion_rules;

        let (mut research_ctx, source_urls) =
            research_with_sources(&self.client, settings, &self.research_endpoints, topic, &[], 6)
                .await;
        if research_ctx.chars().count() > 1500 {
            research_ctx = research_ctx.chars().take(1500).collect();
        }

        let research_block = if research_ctx.is_empty() {
            String::new()
        } else {
            format!(
                "\nPesquisa rápida na internet (use como referência factual; NÃO invente dados além deles):\n{research_ctx}\n"
            )
        };
        let rules_block = if reflexion_rules.is_empty() {
            String::new()
        } else {
            format!(
                "\nRegras editoriais de revisões anteriores (evite repetir estes erros):\n{}\n",
                reflexion_rules
                    .iter()
                    .take(5)
                    .map(|r| format!("- {r}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        };

        let user_prompt = format!(
            "Crie um artigo completo, autoritativo e aprofundado de turismo sobre: \"{topic}\".\n\
Categoria do blog: {category}.\n\
Público-alvo: {audience}.{research_block}{rules_block}\n\
Memória do blog (evite duplicar títulos já publicados e mantenha coerência):\n{memory_context}"
        );
        let sys_prompt = self.system_prompt(lang);

        let raw = self.create_completion(&user_prompt, &sys_prompt, provider).await?;
        // A provider can answer HTTP 200 with truncated/invalid JSON. That
        // must fail over to the reserve providers too, not kill the run:
        // previously only HTTP errors failed over, parse errors did not.
        let mut data = match parse_generated_json(&raw) {
            Ok(data) => data,
            Err(parse_err) if provider == "auto" => {
                let mut recovered = None;
                let mut causes = vec![format!("principal: {parse_err}")];
                for reserve in ["fallback", "secondary"] {
                    match self.create_completion(&user_prompt, &sys_prompt, reserve).await {
                        Ok(reserve_raw) => match parse_generated_json(&reserve_raw) {
                            Ok(reserve_data) => {
                                recovered = Some(reserve_data);
                                break;
                            }
                            Err(e) => causes.push(format!("{reserve}: {e}")),
                        },
                        Err(e) => causes.push(format!("{reserve}: {e}")),
                    }
                }
                match recovered {
                    Some(data) => data,
                    None => {
                        return Err(format!(
                            "Resposta da IA inválida em todos os provedores ({})",
                            causes.join(" | ")
                        ))
                    }
                }
            }
            Err(parse_err) => return Err(parse_err),
        };

        // Quality gate E-E-A-T retry with fallback provider if incomplete
        let gate = check_quality_gate(&data.content);
        if !gate.valid && provider == "auto" && self.fallback.is_some() {
            if let Ok(fb_raw) = self
                .create_completion(&user_prompt, &sys_prompt, "fallback")
                .await
            {
                if let Ok(fb_data) = parse_generated_json(&fb_raw) {
                    let fb_gate = check_quality_gate(&fb_data.content);
                    if fb_gate.valid || fb_data.content.len() > data.content.len() {
                        data = fb_data;
                    }
                }
            }
        }

        data.content = ensure_quality_gate(&data.content, &data.title);
        if !source_urls.is_empty() {
            let mut merged = data.structured_meta.official_sources.clone();
            for u in source_urls {
                if !merged.contains(&u) {
                    merged.push(u);
                }
            }
            merged.truncate(6);
            data.structured_meta.official_sources = merged;
        }
        Ok(data)
    }

    pub async fn generate_kit(&self, topic: &str) -> Vec<KitItem> {
        if !self.available() {
            return contextual_kit(topic, &[]);
        }
        let prompt = format!(
            "Sugira 3 produtos de viagem REAIS e genéricos (sem marca, itens físicos compráveis) úteis para:\n{topic}\n\
Responda SOMENTE JSON: {{\"kit_recommendations\": [{{\"name\":\"...\",\"note\":\"...\",\"query\":\"...\"}}]}}"
        );
        let Ok(raw) = self
            .create_completion(
                &prompt,
                "Você é um consultor de compras de viagem. Responda apenas com JSON válido.",
                "auto",
            )
            .await
        else {
            return contextual_kit(topic, &[]);
        };
        let Ok(val) = serde_json::from_str::<Value>(&clean_json_text(&raw)) else {
            return contextual_kit(topic, &[]);
        };
        let mut cleaned = clean_kit_value(val.get("kit_recommendations"));
        if cleaned.len() < 3 {
            let names: HashSet<String> = cleaned.iter().map(|k| k.name.to_lowercase()).collect();
            for item in contextual_kit(topic, &[]) {
                if !names.contains(&item.name.to_lowercase()) && cleaned.len() < 3 {
                    cleaned.push(item);
                }
            }
        }
        cleaned.truncate(3);
        cleaned
    }

    pub async fn to_evergreen_topics(&self, candidates: &[String], count: usize) -> Vec<String> {
        if candidates.is_empty() || !self.available() {
            return Vec::new();
        }
        let list = candidates
            .iter()
            .take(30)
            .map(|c| format!("- {c}"))
            .collect::<Vec<_>>()
            .join("\n");
        let prompt = format!(
            "A partir destes termos de tendência, crie {count} temas de viagem EVERGREEN em pt-BR (sem notícias/datas/política).\n\
Termos:\n{list}\n\nRetorne apenas JSON: {{\"topics\": [\"...\"]}}"
        );
        let Ok(raw) = self
            .create_completion(
                &prompt,
                "Você é um editor de blog de turismo. Responda apenas com JSON válido.",
                "auto",
            )
            .await
        else {
            return Vec::new();
        };
        parse_string_list(&raw)
    }

    pub async fn review_post_quality(&self, title: &str, content: &str) -> ReviewResult {
        let gate = check_quality_gate(content);
        let mut det_score = 40i32;
        if content.split_whitespace().count() >= 500 {
            det_score += 20;
        }
        if gate.has_itinerary {
            det_score += 15;
        }
        if gate.has_budget {
            det_score += 15;
        }
        if gate.has_faq {
            det_score += 10;
        }
        if is_fallback_content(content) {
            det_score = det_score.min(30);
        }

        let judge = self
            .fallback
            .as_ref()
            .or(self.secondary.as_ref())
            .or_else(|| self.extras.first());

        let Some(judge_cfg) = judge else {
            return ReviewResult {
                score: det_score,
                approved: det_score >= 80,
                issues: Vec::new(),
            };
        };

        let excerpt: String = content.chars().take(4800).collect();
        let short_title: String = title.chars().take(120).collect();
        let prompt: String = format!(
            "Avalie este artigo de viagem ('{short_title}') quanto a clareza, ausência de clichês e utilidade prática.\n\
Responda apenas JSON: {{\"score\": 0-100, \"issues\": [\"...\"]}}.\n\n{excerpt}"
        )
        .chars()
        .take(6000)
        .collect();

        match self
            .try_chat(
                judge_cfg,
                &prompt,
                "Você é um editor sênior rigoroso. Responda apenas JSON válido.",
            )
            .await
        {
            Ok(raw) => {
                let Ok(val) = serde_json::from_str::<Value>(&clean_json_text(&raw)) else {
                    return ReviewResult {
                        score: det_score,
                        approved: det_score >= 80,
                        issues: Vec::new(),
                    };
                };
                let score = val
                    .get("score")
                    .and_then(|v| v.as_i64())
                    .map(|s| (s as i32).clamp(0, 100))
                    .unwrap_or(det_score);
                let issues = val
                    .get("issues")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(str::trim))
                            .filter(|s| !s.is_empty())
                            .take(5)
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                ReviewResult {
                    score,
                    approved: score >= 80 && gate.valid,
                    issues,
                }
            }
            Err(_) => ReviewResult {
                score: det_score,
                approved: det_score >= 80,
                issues: Vec::new(),
            },
        }
    }

    async fn create_completion(
        &self,
        user_prompt: &str,
        system_prompt: &str,
        provider: &str,
    ) -> Result<String, String> {
        if provider == "fallback" {
            let cfg = self
                .fallback
                .as_ref()
                .ok_or_else(|| "Provedor reserva (fallback) não configurado".to_string())?;
            return self.try_chat(cfg, user_prompt, system_prompt).await;
        }
        if provider == "secondary" {
            let cfg = self
                .secondary
                .as_ref()
                .ok_or_else(|| "Provedor secundário não configurado".to_string())?;
            return self.try_chat(cfg, user_prompt, system_prompt).await;
        }

        let primary = self
            .primary
            .as_ref()
            .ok_or_else(|| "Provedor principal de IA não configurado".to_string())?;

        let first_err = match self.try_chat(primary, user_prompt, system_prompt).await {
            Ok(out) => return Ok(out),
            Err(e) => e,
        };

        if provider == "primary" {
            return Err(first_err);
        }

        // Aggregate every provider's cause: returning only the first error
        // hid whether the reserve providers were even reached.
        let mut causes = vec![format!("principal: {first_err}")];
        if let Some(ref sec) = self.secondary {
            match self.try_chat(sec, user_prompt, system_prompt).await {
                Ok(out) => return Ok(out),
                Err(e) => {
                    tracing::warn!(error = %e, "Provedor secundário indisponível");
                    causes.push(format!("secundário: {e}"));
                }
            }
        }
        if let Some(ref fb) = self.fallback {
            match self.try_chat(fb, user_prompt, system_prompt).await {
                Ok(out) => return Ok(out),
                Err(e) => {
                    tracing::warn!(error = %e, "Provedor fallback indisponível");
                    causes.push(format!("reserva: {e}"));
                }
            }
        }
        for ext in &self.extras {
            match self.try_chat(ext, user_prompt, system_prompt).await {
                Ok(out) => return Ok(out),
                Err(e) => {
                    tracing::warn!(provider = ext.name, error = %e, "Provedor extra ignorado");
                    causes.push(format!("{}: {e}", ext.name));
                }
            }
        }
        Err(causes.join(" | "))
    }

    async fn try_chat(
        &self,
        cfg: &ProviderCfg,
        user_prompt: &str,
        system_prompt: &str,
    ) -> Result<String, String> {
        let endpoint = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
        let lower_url = cfg.base_url.to_lowercase();
        let skip_response_format =
            lower_url.contains("deepseek.com") || lower_url.contains("googleapis.com");
        let attempts = 3u64;
        let mut last_err = String::new();

        for attempt in 0..attempts {
            let sys_content = if skip_response_format {
                format!("{system_prompt}\nResponda estritamente com JSON válido.")
            } else {
                system_prompt.to_string()
            };
            let mut body = json!({
                "model": cfg.model,
                "messages": [
                    { "role": "system", "content": sys_content },
                    { "role": "user", "content": user_prompt }
                ],
                "temperature": 0.7,
                "max_tokens": 4096
            });
            if !skip_response_format {
                body["response_format"] = json!({ "type": "json_object" });
            }

            let resp = self
                .client
                .post(&endpoint)
                .timeout(Duration::from_secs(35))
                .bearer_auth(&cfg.api_key)
                .json(&body)
                .send()
                .await;

            match resp {
                Ok(r) if r.status().is_success() => {
                    return extract_chat_content(r).await;
                }
                Ok(r) => {
                    let status = r.status().as_u16();
                    let err_text = r.text().await.unwrap_or_default();
                    let err_lower = err_text.to_lowercase();

                    // Retry once without response_format if provider rejects json_object (HTTP 400)
                    if status == 400
                        && !skip_response_format
                        && (err_lower.contains("response_format")
                            || err_lower.contains("json_object")
                            || err_lower.contains("400"))
                    {
                        let retry_body = json!({
                            "model": cfg.model,
                            "messages": [
                                { "role": "system", "content": format!("{system_prompt}\nImportante: responda estritamente em formato JSON válido.") },
                                { "role": "user", "content": user_prompt }
                            ],
                            "temperature": 0.7,
                            "max_tokens": 4096
                        });
                        if let Ok(r2) = self
                            .client
                            .post(&endpoint)
                            .timeout(Duration::from_secs(35))
                            .bearer_auth(&cfg.api_key)
                            .json(&retry_body)
                            .send()
                            .await
                        {
                            if r2.status().is_success() {
                                return extract_chat_content(r2).await;
                            }
                        }
                    }

                    last_err = format!("HTTP {status} ({}): {err_text}", cfg.name);
                    if status == 429
                        || err_lower.contains("rate limit")
                        || err_lower.contains("quota")
                        || attempt == attempts - 1
                    {
                        return Err(last_err);
                    }
                    if self.retry_base_delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(
                            self.retry_base_delay_ms * (attempt + 1),
                        ))
                        .await;
                    }
                }
                Err(e) => {
                    // without_url: a URL do provedor nunca vai para log/erro.
                    let e = e.without_url();
                    last_err = format!("Falha de conexão ({}): {e}", cfg.name);
                    tracing::warn!(provider = cfg.name, attempt = attempt + 1, error = %e, "Erro de rede IA");
                    if attempt == attempts - 1 {
                        return Err(last_err);
                    }
                    if self.retry_base_delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(
                            (self.retry_base_delay_ms / 4).max(10),
                        ))
                        .await;
                    }
                }
            }
        }
        Err(last_err)
    }
}

async fn extract_chat_content(resp: reqwest::Response) -> Result<String, String> {
    let val: Value = resp
        .json()
        .await
        .map_err(|e| format!("Resposta da IA inválida: {e}"))?;
    let choice = val
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first());
    if let Some("length") = choice
        .and_then(|c| c.get("finish_reason"))
        .and_then(|v| v.as_str())
    {
        // Truncated JSON cannot parse; fail here so create_completion
        // fails over to the reserve provider instead of dying on parse.
        return Err(
            "Resposta da IA truncada por limite de comprimento (finish_reason=length)"
                .to_string(),
        );
    }
    let content = choice
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if content.trim().is_empty() {
        return Err("Resposta da IA vazia (sem content)".to_string());
    }
    Ok(content.to_string())
}

fn clean_json_text(raw: &str) -> String {
    let no_think = THINK_RE.replace_all(raw, "");
    let normalized: String = no_think.trim().nfc().collect();
    if normalized.starts_with("```") {
        let stripped = FENCE_START_RE.replace(&normalized, "");
        return FENCE_END_RE.replace(&stripped, "").trim().to_string();
    }
    normalized
}

pub fn parse_generated_json(raw: &str) -> Result<GeneratedPostData, String> {
    let text = clean_json_text(raw);
    let parsed: Value = serde_json::from_str(&text).or_else(|_| {
        let m = JSON_OBJ_RE
            .find(&text)
            .ok_or_else(|| "Resposta da IA não continha JSON válido".to_string())?;
        serde_json::from_str::<Value>(m.as_str())
            .map_err(|e| format!("JSON inválido na resposta da IA: {e}"))
    })?;

    let obj = parsed
        .as_object()
        .ok_or_else(|| "Resposta da IA não é um objeto JSON".to_string())?;

    let mut title = obj
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Sem título")
        .to_string();
    title = TRAILING_DOT_RE.replace(&title, "").trim().to_string();

    let meta_title = obj
        .get("meta_title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let meta_description = obj
        .get("meta_description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let summary = obj
        .get("summary")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let image_prompt = obj
        .get("image_prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let keywords = value_to_string_vec(obj.get("keywords"));
    let tags = value_to_string_vec(obj.get("tags"));
    let facts = obj
        .get("facts")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let structured_meta: StructuredMeta = obj
        .get("structured_meta")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    let mut kit = clean_kit_value(obj.get("kit_recommendations"));
    if kit.len() < 3 {
        let existing: HashSet<String> = kit.iter().map(|k| k.name.to_lowercase()).collect();
        for item in contextual_kit(&title, &tags) {
            if !existing.contains(&item.name.to_lowercase()) && kit.len() < 3 {
                kit.push(item);
            }
        }
    }
    kit.truncate(3);

    let raw_content = obj
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let content = if raw_content.chars().count() < 300 {
        fallback_markdown(if title.is_empty() { "título" } else { &title })
    } else {
        let mut c = raw_content;
        for (re, rep) in CLICHE_SUBS.iter() {
            c = re.replace_all(&c, *rep).into_owned();
        }
        MULTI_NL_RE.replace_all(&c, "\n\n").trim().to_string()
    };

    Ok(GeneratedPostData {
        title,
        meta_title,
        meta_description,
        summary,
        content,
        keywords,
        tags,
        image_prompt,
        facts,
        structured_meta,
        kit_recommendations: kit,
    })
}

fn value_to_string_vec(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_string_list(raw: &str) -> Vec<String> {
    let text = clean_json_text(raw);
    let parsed: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            let Some(m) = JSON_ARR_RE.find(&text) else {
                return Vec::new();
            };
            match serde_json::from_str::<Value>(m.as_str()) {
                Ok(v) => v,
                Err(_) => return Vec::new(),
            }
        }
    };
    let arr = match parsed {
        Value::Array(a) => a,
        Value::Object(map) => match map.into_values().find_map(|v| match v {
            Value::Array(a) => Some(a),
            _ => None,
        }) {
            Some(a) => a,
            None => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    arr.into_iter()
        .filter_map(|v| match v {
            Value::String(s) => {
                let t = s.trim().to_string();
                if t.is_empty() { None } else { Some(t) }
            }
            _ => None,
        })
        .collect()
}

/// Loads prompt memory context from DB/file (convenience wrapper).
pub async fn load_memory_context(pool: &DbPool, settings: &Settings, topic: &str) -> String {
    memory::context_block(pool, &settings.memory_file, topic).await
}
