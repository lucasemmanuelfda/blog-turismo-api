use std::collections::HashSet;

use crate::{
    db::DbPool, models::TopicQueueRow, services::slug::norm_text, timeutil::utcnow,
};

/// A topic that fails generation this many times is retired as 'failed'
/// instead of blocking the head of the queue forever.
pub const MAX_TOPIC_ATTEMPTS: i32 = 3;

/// A 'processing' claim older than this is assumed abandoned (crash/restart
/// mid-generation) and returned to the queue, counting as one failed attempt.
pub const CLAIM_STALE_MINUTES: i64 = 30;

pub const REGION_ORDER: &[&str] = &[
    "brasil",
    "europa",
    "america_sul",
    "asia",
    "america_norte",
    "africa",
    "oceania",
];

/// (topic, destination, country, region, is_international, iata_code)
/// iata_code = aeroporto do próprio destino quando ele tem voo comercial
/// (Melbourne=MEL, Marrakech=RAK, Cairo=CAI...); gateway próximo só quando
/// o destino não tem aeroporto comercial (Kyoto=KIX, Kruger=JNB, Paraty=GIG).
/// Todo código aqui precisa estar em VALID_IATA_CODES (worker/affiliates.js),
/// senão o worker zera o iata_code e o botão de voos não hidrata {IATA}.
pub const GLOBAL_DESTINATIONS: &[(&str, &str, &str, &str, bool, &str)] = &[
    // Brasil
    ("Roteiro completo em Bonito MS: flutuação e grutas", "Bonito", "Brasil", "brasil", false, "CGR"),
    ("Guia prático de Fernando de Noronha: praias e taxas", "Fernando de Noronha", "Brasil", "brasil", false, "FEN"),
    ("Chapada dos Veadeiros: melhores trilhas e cachoeiras", "Chapada dos Veadeiros", "Brasil", "brasil", false, "BSB"),
    ("Jalapão no Tocantins: fervedouros e dunas", "Jalapão", "Brasil", "brasil", false, "PMW"),
    ("Roteiro em Gramado e Canela na Serra Gaúcha", "Gramado", "Brasil", "brasil", false, "POA"),
    ("O que fazer em Florianópolis: praias e trilhas", "Florianópolis", "Brasil", "brasil", false, "FLN"),
    ("Paraty e Trindade RJ: centro histórico e mar", "Paraty", "Brasil", "brasil", false, "GIG"),
    ("Ilha Grande RJ: praias, trilhas e barco", "Ilha Grande", "Brasil", "brasil", false, "GIG"),
    ("Arraial do Cabo RJ: melhores praias e mergulho", "Arraial do Cabo", "Brasil", "brasil", false, "GIG"),
    ("Chapada Diamantina BA: bases, grutas e trilhas", "Chapada Diamantina", "Brasil", "brasil", false, "SSA"),
    ("Morro de São Paulo BA: praias e como chegar", "Morro de São Paulo", "Brasil", "brasil", false, "SSA"),
    ("Porto de Galinhas e Praia dos Carneiros PE", "Porto de Galinhas", "Brasil", "brasil", false, "REC"),
    ("Jericoacoara CE: lagoas, dunas e pôr do sol", "Jericoacoara", "Brasil", "brasil", false, "FOR"),
    ("Foz do Iguaçu PR: Cataratas e lados brasileiro e argentino", "Foz do Iguaçu", "Brasil", "brasil", false, "IGU"),
    ("Ouro Preto e Tiradentes MG: roteiro histórico", "Ouro Preto", "Brasil", "brasil", false, "CNF"),
    ("Alter do Chão PA: o Caribe amazônico no Rio Tapajós", "Alter do Chão", "Brasil", "brasil", false, "STM"),
    ("Manaus e Amazônia: ecoturismo e passeios de barco", "Manaus", "Brasil", "brasil", false, "MAO"),
    ("Pantanal Sul: melhor época para ver fauna", "Pantanal", "Brasil", "brasil", false, "CGR"),
    ("Urubici e Serra Catarinense: mirantes e frio", "Urubici", "Brasil", "brasil", false, "FLN"),
    ("Campos do Jordão SP: roteiro de inverno e natureza", "Campos do Jordão", "Brasil", "brasil", false, "GRU"),
    // Europa
    ("Roteiro em Lisboa: bairros, mirantes e bate-voltas", "Lisboa", "Portugal", "europa", true, "LIS"),
    ("Porto e Vale do Douro: vinícolas e centro histórico", "Porto", "Portugal", "europa", true, "OPO"),
    ("Algarve em Portugal: melhores praias e falésias", "Algarve", "Portugal", "europa", true, "FAO"),
    ("Madri na Espanha: museus, parques e tapas", "Madri", "Espanha", "europa", true, "MAD"),
    ("Barcelona em 4 dias: Gaudí, bairros e praia", "Barcelona", "Espanha", "europa", true, "BCN"),
    ("Sevilha e Andaluzia: arquitetura e cultura", "Sevilha", "Espanha", "europa", true, "SVQ"),
    ("Paris em 5 dias: bairros, museus e transporte", "Paris", "França", "europa", true, "CDG"),
    ("Roma em 4 dias: história, gastronomia e ingressos", "Roma", "Itália", "europa", true, "FCO"),
    ("Florença e Toscana: arte, vilas e estradas", "Florença", "Itália", "europa", true, "FLR"),
    ("Veneza em 2 dias: canais, ilhas e como economizar", "Veneza", "Itália", "europa", true, "VCE"),
    ("Milão e Lago de Como: roteiro de arte e lagos", "Milão", "Itália", "europa", true, "MXP"),
    ("Londres em 5 dias: bairros, museus grátis e metrô", "Londres", "Reino Unido", "europa", true, "LHR"),
    ("Edimburgo na Escócia: castelo, trilhas e pubs", "Edimburgo", "Reino Unido", "europa", true, "EDI"),
    ("Amsterdã em 3 dias: canais, bikes e museus", "Amsterdã", "Países Baixos", "europa", true, "AMS"),
    ("Praga na República Tcheca: centro histórico e custos", "Praga", "República Tcheca", "europa", true, "PRG"),
    ("Viena na Áustria: palácios, música e cafés", "Viena", "Áustria", "europa", true, "VIE"),
    ("Munique e Baviera: castelos e bate-voltas", "Munique", "Alemanha", "europa", true, "MUC"),
    ("Berlim em 4 dias: história, cultura e vida urbana", "Berlim", "Alemanha", "europa", true, "BER"),
    ("Zurique e Alpes Suíços: trens panorâmicos e custos", "Zurique", "Suíça", "europa", true, "ZRH"),
    ("Atenas e ilhas gregas: como planejar o roteiro", "Atenas", "Grécia", "europa", true, "ATH"),
    ("Santorini na Grécia: melhor época e como economizar", "Santorini", "Grécia", "europa", true, "JTR"),
    ("Istambul na Turquia: Ásia e Europa no mesmo roteiro", "Istambul", "Turquia", "europa", true, "IST"),
    ("Capadócia na Turquia: balões, vales e cavernas", "Capadócia", "Turquia", "europa", true, "ASR"),
    ("Dublin na Irlanda: cidade, falésias e bate-voltas", "Dublin", "Irlanda", "europa", true, "DUB"),
    ("Dubrovnik na Croácia: muralhas e Mar Adriático", "Dubrovnik", "Croácia", "europa", true, "DBV"),
    // América do Sul
    ("Buenos Aires em 4 dias: bairros, tango e câmbio", "Buenos Aires", "Argentina", "america_sul", true, "EZE"),
    ("Bariloche na Argentina: inverno, lagos e trilhas", "Bariloche", "Argentina", "america_sul", true, "BRC"),
    ("Mendoza na Argentina: vinícolas e Cordilheira", "Mendoza", "Argentina", "america_sul", true, "MDZ"),
    ("Santiago do Chile: bairros, vinícolas e neve", "Santiago", "Chile", "america_sul", true, "SCL"),
    ("Deserto do Atacama no Chile: altitude e passeios", "San Pedro de Atacama", "Chile", "america_sul", true, "CJC"),
    ("Patagônia Chilena: Torres del Paine e trilhas", "Torres del Paine", "Chile", "america_sul", true, "PUQ"),
    ("Montevidéu no Uruguai: rambla, mercados e vinícolas", "Montevidéu", "Uruguai", "america_sul", true, "MVD"),
    ("Colônia do Sacramento e Punta del Este: bate-volta", "Punta del Este", "Uruguai", "america_sul", true, "MVD"),
    ("Cusco e Machu Picchu no Peru: altitude e ingressos", "Cusco", "Peru", "america_sul", true, "CUZ"),
    ("Lima no Peru: gastronomia, Miraflores e centro", "Lima", "Peru", "america_sul", true, "LIM"),
    ("Bogotá na Colômbia: cultura, Monserrate e altitude", "Bogotá", "Colômbia", "america_sul", true, "BOG"),
    ("Cartagena na Colômbia: cidade murada e ilhas", "Cartagena", "Colômbia", "america_sul", true, "CTG"),
    ("Medellín na Colômbia: bairros, inovação e bate-voltas", "Medellín", "Colômbia", "america_sul", true, "MDE"),
    ("Salar de Uyuni na Bolívia: guia de travessia", "Uyuni", "Bolívia", "america_sul", true, "UYU"),
    ("Quito e Galápagos no Equador: planejamento prático", "Quito", "Equador", "america_sul", true, "UIO"),
    // Ásia
    ("Tóquio no Japão: bairros, metrô e gastronomia", "Tóquio", "Japão", "asia", true, "HND"),
    ("Kyoto no Japão: templos, tradições e melhor época", "Kyoto", "Japão", "asia", true, "KIX"),
    ("Osaka no Japão: comida de rua e bate-voltas", "Osaka", "Japão", "asia", true, "KIX"),
    ("Seul na Coreia do Sul: palácios, cultura e transporte", "Seul", "Coreia do Sul", "asia", true, "ICN"),
    ("Bangkok na Tailândia: templos, mercados e custos", "Bangkok", "Tailândia", "asia", true, "BKK"),
    ("Chiang Mai na Tailândia: cultura e natureza", "Chiang Mai", "Tailândia", "asia", true, "CNX"),
    ("Ilhas Phi Phi e Krabi na Tailândia: roteiro prático", "Krabi", "Tailândia", "asia", true, "KBV"),
    ("Singapura em 3 dias: atrações, metrô e gastronomia", "Singapura", "Singapura", "asia", true, "SIN"),
    ("Bali na Indonésia: Ubud, praias e templos", "Bali", "Indonésia", "asia", true, "DPS"),
    ("Dubai nos Emirados Árabes: deserto, bairros e custos", "Dubai", "Emirados Árabes", "asia", true, "DXB"),
    ("Doha no Catar: escala longa, museus e souq", "Doha", "Catar", "asia", true, "DOH"),
    ("Hanói e Baía de Ha Long no Vietnã: guia prático", "Hanói", "Vietnã", "asia", true, "HAN"),
    ("Siem Reap e Angkor Wat no Camboja: ingressos e dicas", "Siem Reap", "Camboja", "asia", true, "SAI"),
    ("Petra e Wadi Rum na Jordânia: roteiro pelo deserto", "Petra", "Jordânia", "asia", true, "AMM"),
    // América do Norte
    ("Nova York em 5 dias: bairros, metrô e economia", "Nova York", "Estados Unidos", "america_norte", true, "JFK"),
    ("Miami na Flórida: praias, bairros e compras", "Miami", "Estados Unidos", "america_norte", true, "MIA"),
    ("Orlando na Flórida: parques, transporte e dicas", "Orlando", "Estados Unidos", "america_norte", true, "MCO"),
    ("Los Angeles na Califórnia: praias e logística de carro", "Los Angeles", "Estados Unidos", "america_norte", true, "LAX"),
    ("São Francisco na Califórnia: bairros e pontes", "São Francisco", "Estados Unidos", "america_norte", true, "SFO"),
    ("Las Vegas e Grand Canyon: roteiro e bate-voltas", "Las Vegas", "Estados Unidos", "america_norte", true, "LAS"),
    ("Toronto no Canadá: bairros, lagos e Cataratas", "Toronto", "Canadá", "america_norte", true, "YYZ"),
    ("Vancouver e Banff no Canadá: natureza e montanhas", "Vancouver", "Canadá", "america_norte", true, "YVR"),
    ("Cidade do México: bairros, museus e gastronomia", "Cidade do México", "México", "america_norte", true, "MEX"),
    ("Cancún e Riviera Maya: praias, cenotes e ruínas", "Cancún", "México", "america_norte", true, "CUN"),
    ("Punta Cana na República Dominicana: praias e dicas", "Punta Cana", "República Dominicana", "america_norte", true, "PUJ"),
    ("Cidade do Panamá: canal, casco viejo e conexão", "Cidade do Panamá", "Panamá", "america_norte", true, "PTY"),
    // África
    ("Cidade do Cabo na África do Sul: Table Mountain e vinícolas", "Cidade do Cabo", "África do Sul", "africa", true, "CPT"),
    ("Johanesburgo e Parque Kruger: guia de safári", "Kruger", "África do Sul", "africa", true, "JNB"),
    ("Marrakech no Marrocos: medina, souks e deserto", "Marrakech", "Marrocos", "africa", true, "RAK"),
    ("Cairo e Pirâmides de Gizé no Egito: roteiro prático", "Cairo", "Egito", "africa", true, "CAI"),
    ("Luxor e Vale dos Reis no Egito: templos e Nilo", "Luxor", "Egito", "africa", true, "LXR"),
    ("Zanzibar na Tanzânia: praias e Stone Town", "Zanzibar", "Tanzânia", "africa", true, "ZNZ"),
    ("Ilhas Maurício: praias, lagos e melhor época", "Ilhas Maurício", "Maurício", "africa", true, "MRU"),
    ("Nairóbi e safári no Quênia: planejamento básico", "Nairóbi", "Quênia", "africa", true, "NBO"),
    // Oceania
    ("Sydney na Austrália: ópera, praias e Blue Mountains", "Sydney", "Austrália", "oceania", true, "SYD"),
    ("Melbourne na Austrália: cultura, cafés e Great Ocean Road", "Melbourne", "Austrália", "oceania", true, "MEL"),
    ("Auckland na Nova Zelândia: ilhas e ponto de partida", "Auckland", "Nova Zelândia", "oceania", true, "AKL"),
    ("Queenstown na Nova Zelândia: aventura e fiordes", "Queenstown", "Nova Zelândia", "oceania", true, "ZQN"),
    ("Gold Coast e Grande Barreira de Corais na Austrália", "Gold Coast", "Austrália", "oceania", true, "OOL"),
];

/// (is_international, iata_code) do catálogo para destino+país exatos.
/// A fila gravada pode ter IATA antigo (ex.: Auckland=SYD); o catálogo
/// atual vence na hora de gerar.
pub fn catalog_travel_meta(destination: &str, country: &str) -> Option<(bool, &'static str)> {
    GLOBAL_DESTINATIONS
        .iter()
        .find(|(_, d, c, _, _, _)| {
            norm_text(d) == norm_text(destination) && norm_text(c) == norm_text(country)
        })
        .map(|(_, _, _, _, is_intl, iata)| (*is_intl, *iata))
}

/// Idem pelo slug do post, só quando o slug começa pelo nome do destino
/// (ex.: "auckland-nova-zelandia-..."), para corrigir post já publicado
/// sem programa. Destino mais longo vence (Chapada Diamantina > Chapada
/// dos Veadeiros não colidem, mas o critério evita prefixo curto errado).
pub fn catalog_travel_meta_for_slug(slug: &str) -> Option<(bool, &'static str)> {
    let slug_norm = norm_text(&slug.replace('-', " "));
    GLOBAL_DESTINATIONS
        .iter()
        .filter(|(_, d, _, _, _, _)| {
            let dest = norm_text(d);
            slug_norm == dest || slug_norm.starts_with(&format!("{dest} "))
        })
        .max_by_key(|(_, d, _, _, _, _)| norm_text(d).len())
        .map(|(_, _, _, _, is_intl, iata)| (*is_intl, *iata))
}

pub fn canonical_topic_key(text: &str) -> String {
    let s = norm_text(text);
    s.chars().take(190).collect::<String>().trim().to_string()
}

pub async fn seed_topic_queue(pool: &DbPool) -> Result<u64, sqlx::Error> {
    let existing: HashSet<String> = match pool {
        DbPool::Sqlite(p) => sqlx::query_scalar::<_, String>("SELECT canonical_key FROM topic_queue")
            .fetch_all(p)
            .await?
            .into_iter()
            .collect(),
        DbPool::Postgres(p) => sqlx::query_scalar::<_, String>("SELECT canonical_key FROM topic_queue")
            .persistent(false)
            .fetch_all(p)
            .await?
            .into_iter()
            .collect(),
    };

    let mut seen = existing;
    let mut added = 0u64;
    let now = utcnow();

    for &(topic, destination, country, region, is_intl, iata) in GLOBAL_DESTINATIONS {
        let topic: String = topic.chars().take(200).collect();
        let key = canonical_topic_key(&format!("{destination} {country}"));
        if key.is_empty() {
            continue;
        }
        if !seen.insert(key.clone()) {
            // Reconcilia a fila já gravada: corrigir o IATA/is_international
            // nesta tabela só vale para tópicos novos se a linha pendente
            // antiga (ex.: Melbourne=SYD, Marrakech=MAD) não for atualizada.
            // Só 'pending' — gerado/processando não é reescrito.
            match pool {
                DbPool::Sqlite(p) => {
                    sqlx::query(
                        "UPDATE topic_queue SET iata_code = ?, is_international = ? \
                         WHERE canonical_key = ? AND status = 'pending' \
                         AND (iata_code IS NULL OR iata_code <> ? OR is_international <> ?)",
                    )
                    .bind(iata)
                    .bind(is_intl)
                    .bind(&key)
                    .bind(iata)
                    .bind(is_intl)
                    .execute(p)
                    .await?;
                }
                DbPool::Postgres(p) => {
                    sqlx::query(
                        "UPDATE topic_queue SET iata_code = $1, is_international = $2 \
                         WHERE canonical_key = $3 AND status = 'pending' \
                         AND (iata_code IS DISTINCT FROM $1 OR is_international IS DISTINCT FROM $2)",
                    )
                    .persistent(false)
                    .bind(iata)
                    .bind(is_intl)
                    .bind(&key)
                    .execute(p)
                    .await?;
                }
            }
            continue;
        }
        match pool {
            DbPool::Sqlite(p) => {
                sqlx::query(
                    "INSERT INTO topic_queue (topic, canonical_key, destination, country, region, is_international, iata_code, status, created_at) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, 'pending', ?)",
                )
                .bind(&topic)
                .bind(&key)
                .bind(destination)
                .bind(country)
                .bind(region)
                .bind(is_intl)
                .bind(iata)
                .bind(now)
                .execute(p)
                .await?;
            }
            DbPool::Postgres(p) => {
                sqlx::query(
                    "INSERT INTO topic_queue (topic, canonical_key, destination, country, region, is_international, iata_code, status, created_at) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending', $8)",
                )
                .persistent(false)
                .bind(&topic)
                .bind(&key)
                .bind(destination)
                .bind(country)
                .bind(region)
                .bind(is_intl)
                .bind(iata)
                .bind(now)
                .execute(p)
                .await?;
            }
        }
        added += 1;
    }
    Ok(added)
}

async fn last_generated_region(pool: &DbPool) -> Result<Option<String>, sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_scalar(
                "SELECT region FROM topic_queue WHERE status = 'generated' \
                 ORDER BY used_at DESC NULLS LAST, id DESC LIMIT 1",
            )
            .fetch_optional(p)
            .await
        }
        DbPool::Postgres(p) => {
            sqlx::query_scalar(
                "SELECT region FROM topic_queue WHERE status = 'generated' \
                 ORDER BY used_at DESC NULLS LAST, id DESC LIMIT 1",
            )
            .persistent(false)
            .fetch_optional(p)
            .await
        }
    }
}

async fn pending_for_region(pool: &DbPool, region: &str) -> Result<Vec<TopicQueueRow>, sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "SELECT id, topic, canonical_key, destination, country, region, is_international, iata_code, status, post_id, created_at, used_at \
                 FROM topic_queue WHERE status = 'pending' AND attempts < ? AND region = ? ORDER BY id ASC LIMIT 10",
            )
            .bind(MAX_TOPIC_ATTEMPTS)
            .bind(region)
            .fetch_all(p)
            .await
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "SELECT id, topic, canonical_key, destination, country, region, is_international, iata_code, status, post_id, created_at, used_at \
                 FROM topic_queue WHERE status = 'pending' AND attempts < $1 AND region = $2 ORDER BY id ASC LIMIT 10",
            )
            .persistent(false)
            .bind(MAX_TOPIC_ATTEMPTS)
            .bind(region)
            .fetch_all(p)
            .await
        }
    }
}

async fn pending_any(pool: &DbPool) -> Result<Vec<TopicQueueRow>, sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "SELECT id, topic, canonical_key, destination, country, region, is_international, iata_code, status, post_id, created_at, used_at \
                 FROM topic_queue WHERE status = 'pending' AND attempts < ? ORDER BY id ASC LIMIT 10",
            )
            .bind(MAX_TOPIC_ATTEMPTS)
            .fetch_all(p)
            .await
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "SELECT id, topic, canonical_key, destination, country, region, is_international, iata_code, status, post_id, created_at, used_at \
                 FROM topic_queue WHERE status = 'pending' AND attempts < $1 ORDER BY id ASC LIMIT 10",
            )
            .persistent(false)
            .bind(MAX_TOPIC_ATTEMPTS)
            .fetch_all(p)
            .await
        }
    }
}

pub async fn mark_topic_skipped(pool: &DbPool, queue_id: i32) -> Result<(), sqlx::Error> {
    let now = utcnow();
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query("UPDATE topic_queue SET status = 'skipped', used_at = ? WHERE id = ? AND status IN ('pending', 'processing')")
                .bind(now)
                .bind(queue_id)
                .execute(p)
                .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query("UPDATE topic_queue SET status = 'skipped', used_at = $1 WHERE id = $2 AND status IN ('pending', 'processing')")
                .persistent(false)
                .bind(now)
                .bind(queue_id)
                .execute(p)
                .await?;
        }
    }
    Ok(())
}

pub async fn mark_topic_generated(
    pool: &DbPool,
    queue_id: i32,
    post_id: i32,
) -> Result<(), sqlx::Error> {
    let now = utcnow();
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query(
                "UPDATE topic_queue SET status = 'generated', post_id = ?, used_at = ? WHERE id = ? AND status IN ('pending', 'processing')",
            )
            .bind(post_id)
            .bind(now)
            .bind(queue_id)
            .execute(p)
            .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "UPDATE topic_queue SET status = 'generated', post_id = $1, used_at = $2 WHERE id = $3 AND status IN ('pending', 'processing')",
            )
            .persistent(false)
            .bind(post_id)
            .bind(now)
            .bind(queue_id)
            .execute(p)
            .await?;
        }
    }
    Ok(())
}

/// Retires a topic immediately as 'failed', counting the attempt.
pub async fn mark_topic_failed(pool: &DbPool, queue_id: i32) -> Result<(), sqlx::Error> {
    let now = utcnow();
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query(
                "UPDATE topic_queue SET status = 'failed', attempts = attempts + 1, used_at = ? \
                 WHERE id = ? AND status IN ('pending', 'processing')",
            )
            .bind(now)
            .bind(queue_id)
            .execute(p)
            .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "UPDATE topic_queue SET status = 'failed', attempts = attempts + 1, used_at = $1 \
                 WHERE id = $2 AND status IN ('pending', 'processing')",
            )
            .persistent(false)
            .bind(now)
            .bind(queue_id)
            .execute(p)
            .await?;
        }
    }
    Ok(())
}

/// Records one failed generation attempt atomically: increments the counter,
/// returns the topic to 'pending' for the next window, or retires it as
/// 'failed' once MAX_TOPIC_ATTEMPTS is reached. Returns (attempts, exhausted),
/// or None if the topic was no longer pending/processing.
pub async fn record_topic_failure(
    pool: &DbPool,
    queue_id: i32,
) -> Result<Option<(i32, bool)>, sqlx::Error> {
    let now = utcnow();
    let row: Option<(i32, String)> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "UPDATE topic_queue SET attempts = attempts + 1, \
                 status = CASE WHEN attempts + 1 >= ? THEN 'failed' ELSE 'pending' END, \
                 used_at = CASE WHEN attempts + 1 >= ? THEN ? ELSE NULL END \
                 WHERE id = ? AND status IN ('pending', 'processing') \
                 RETURNING attempts, status",
            )
            .bind(MAX_TOPIC_ATTEMPTS)
            .bind(MAX_TOPIC_ATTEMPTS)
            .bind(now)
            .bind(queue_id)
            .fetch_optional(p)
            .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "UPDATE topic_queue SET attempts = attempts + 1, \
                 status = CASE WHEN attempts + 1 >= $1 THEN 'failed' ELSE 'pending' END, \
                 used_at = CASE WHEN attempts + 1 >= $1 THEN $2 ELSE NULL END \
                 WHERE id = $3 AND status IN ('pending', 'processing') \
                 RETURNING attempts, status",
            )
            .persistent(false)
            .bind(MAX_TOPIC_ATTEMPTS)
            .bind(now)
            .bind(queue_id)
            .fetch_optional(p)
            .await?
        }
    };
    Ok(row.map(|(attempts, status)| (attempts, status == "failed")))
}

/// Atomically claims one pending topic ('pending' -> 'processing'). Only the
/// caller whose UPDATE matches gets the row back; concurrent callers get
/// None and must move on to another candidate. used_at doubles as claim time.
pub async fn claim_topic(
    pool: &DbPool,
    queue_id: i32,
) -> Result<Option<TopicQueueRow>, sqlx::Error> {
    let now = utcnow();
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "UPDATE topic_queue SET status = 'processing', used_at = ? \
                 WHERE id = ? AND status = 'pending' AND attempts < ? \
                 RETURNING id, topic, canonical_key, destination, country, region, \
                 is_international, iata_code, status, post_id, created_at, used_at",
            )
            .bind(now)
            .bind(queue_id)
            .bind(MAX_TOPIC_ATTEMPTS)
            .fetch_optional(p)
            .await
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "UPDATE topic_queue SET status = 'processing', used_at = $1 \
                 WHERE id = $2 AND status = 'pending' AND attempts < $3 \
                 RETURNING id, topic, canonical_key, destination, country, region, \
                 is_international, iata_code, status, post_id, created_at, used_at",
            )
            .persistent(false)
            .bind(now)
            .bind(queue_id)
            .bind(MAX_TOPIC_ATTEMPTS)
            .fetch_optional(p)
            .await
        }
    }
}

/// Housekeeping before picking: retire exhausted pending topics and reclaim
/// stale 'processing' claims (counting the abandoned claim as an attempt, so
/// a crash loop also stops after MAX_TOPIC_ATTEMPTS).
async fn sweep_queue(pool: &DbPool) -> Result<(), sqlx::Error> {
    let now = utcnow();
    let stale_before = now - chrono::Duration::minutes(CLAIM_STALE_MINUTES);
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query(
                "UPDATE topic_queue SET status = 'failed', used_at = COALESCE(used_at, ?) \
                 WHERE status = 'pending' AND attempts >= ?",
            )
            .bind(now)
            .bind(MAX_TOPIC_ATTEMPTS)
            .execute(p)
            .await?;
            sqlx::query(
                "UPDATE topic_queue SET attempts = attempts + 1, \
                 status = CASE WHEN attempts + 1 >= ? THEN 'failed' ELSE 'pending' END, \
                 used_at = CASE WHEN attempts + 1 >= ? THEN ? ELSE NULL END \
                 WHERE status = 'processing' AND (used_at IS NULL OR used_at < ?)",
            )
            .bind(MAX_TOPIC_ATTEMPTS)
            .bind(MAX_TOPIC_ATTEMPTS)
            .bind(now)
            .bind(stale_before)
            .execute(p)
            .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "UPDATE topic_queue SET status = 'failed', used_at = COALESCE(used_at, $1) \
                 WHERE status = 'pending' AND attempts >= $2",
            )
            .persistent(false)
            .bind(now)
            .bind(MAX_TOPIC_ATTEMPTS)
            .execute(p)
            .await?;
            sqlx::query(
                "UPDATE topic_queue SET attempts = attempts + 1, \
                 status = CASE WHEN attempts + 1 >= $1 THEN 'failed' ELSE 'pending' END, \
                 used_at = CASE WHEN attempts + 1 >= $1 THEN $2 ELSE NULL END \
                 WHERE status = 'processing' AND (used_at IS NULL OR used_at < $3)",
            )
            .persistent(false)
            .bind(MAX_TOPIC_ATTEMPTS)
            .bind(now)
            .bind(stale_before)
            .execute(p)
            .await?;
        }
    }
    Ok(())
}

/// Selects and atomically claims ('processing') the next pending destination
/// using regional round-robin, skipping cannibalizing topics. The caller must
/// resolve the claim with mark_topic_generated or record_topic_failure;
/// abandoned claims are reclaimed by sweep_queue after CLAIM_STALE_MINUTES.
pub async fn pick_next_topic(
    pool: &DbPool,
    skip_cannibalizing: bool,
    exclude_ids: &[i32],
) -> Result<Option<TopicQueueRow>, sqlx::Error> {
    sweep_queue(pool).await?;
    let last_region = last_generated_region(pool).await?;
    let start_idx = last_region
        .as_deref()
        .and_then(|r| REGION_ORDER.iter().position(|x| *x == r))
        .map(|idx| (idx + 1) % REGION_ORDER.len())
        .unwrap_or(0);

    let existing_posts = if skip_cannibalizing {
        crate::crud::fetch_post_light_all(pool).await?
    } else {
        Vec::new()
    };

    for offset in 0..REGION_ORDER.len() {
        let region = REGION_ORDER[(start_idx + offset) % REGION_ORDER.len()];
        let candidates = pending_for_region(pool, region).await?;
        for item in candidates {
            if exclude_ids.contains(&item.id) {
                continue;
            }
            if skip_cannibalizing {
                if let Some(existing) =
                    crate::services::cannibalization::find_cannibalizing_in_rows(
                        &existing_posts,
                        &item.topic,
                        0.60,
                    )
                {
                    tracing::warn!(
                        topic = %item.topic,
                        existing = %existing.title,
                        "Tema da fila pulado por repetido"
                    );
                    mark_topic_skipped(pool, item.id).await?;
                    continue;
                }
            }
            // Atomic claim: if another run grabbed it first, try the next.
            if let Some(claimed) = claim_topic(pool, item.id).await? {
                return Ok(Some(claimed));
            }
        }
    }

    for item in pending_any(pool).await? {
        if exclude_ids.contains(&item.id) {
            continue;
        }
        if skip_cannibalizing {
            if let Some(existing) =
                crate::services::cannibalization::find_cannibalizing_in_rows(
                    &existing_posts,
                    &item.topic,
                    0.60,
                )
            {
                tracing::warn!(
                    topic = %item.topic,
                    existing = %existing.title,
                    "Tema da fila pulado por repetido"
                );
                mark_topic_skipped(pool, item.id).await?;
                continue;
            }
        }
        if let Some(claimed) = claim_topic(pool, item.id).await? {
            return Ok(Some(claimed));
        }
    }

    Ok(None)
}
