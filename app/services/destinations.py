"""Fila global de destinos com rotação por região e anti-repetição persistente no banco."""
from __future__ import annotations

import re
import unicodedata
from typing import Callable

from sqlalchemy import select
from sqlalchemy.orm import Session

from app import models
from app.timeutil import utcnow

REGION_ORDER: tuple[str, ...] = (
    "brasil",
    "europa",
    "america_sul",
    "asia",
    "america_norte",
    "africa",
    "oceania",
)

# (topic, destination, country, region, is_international, iata_code)
GLOBAL_DESTINATIONS: list[tuple[str, str, str, str, bool, str]] = [
    # Brasil
    ("Roteiro completo em Bonito MS: flutuação e grutas", "Bonito", "Brasil", "brasil", False, "CGR"),
    ("Guia prático de Fernando de Noronha: praias e taxas", "Fernando de Noronha", "Brasil", "brasil", False, "FEN"),
    ("Chapada dos Veadeiros: melhores trilhas e cachoeiras", "Chapada dos Veadeiros", "Brasil", "brasil", False, "BSB"),
    ("Jalapão no Tocantins: fervedouros e dunas", "Jalapão", "Brasil", "brasil", False, "PMW"),
    ("Roteiro em Gramado e Canela na Serra Gaúcha", "Gramado", "Brasil", "brasil", False, "POA"),
    ("O que fazer em Florianópolis: praias e trilhas", "Florianópolis", "Brasil", "brasil", False, "FLN"),
    ("Paraty e Trindade RJ: centro histórico e mar", "Paraty", "Brasil", "brasil", False, "GIG"),
    ("Ilha Grande RJ: praias, trilhas e barco", "Ilha Grande", "Brasil", "brasil", False, "GIG"),
    ("Arraial do Cabo RJ: melhores praias e mergulho", "Arraial do Cabo", "Brasil", "brasil", False, "GIG"),
    ("Chapada Diamantina BA: bases, grutas e trilhas", "Chapada Diamantina", "Brasil", "brasil", False, "SSA"),
    ("Morro de São Paulo BA: praias e como chegar", "Morro de São Paulo", "Brasil", "brasil", False, "SSA"),
    ("Porto de Galinhas e Praia dos Carneiros PE", "Porto de Galinhas", "Brasil", "brasil", False, "REC"),
    ("Jericoacoara CE: lagoas, dunas e pôr do sol", "Jericoacoara", "Brasil", "brasil", False, "FOR"),
    ("Foz do Iguaçu PR: Cataratas e lados brasileiro e argentino", "Foz do Iguaçu", "Brasil", "brasil", False, "IGU"),
    ("Ouro Preto e Tiradentes MG: roteiro histórico", "Ouro Preto", "Brasil", "brasil", False, "CNF"),
    ("Alter do Chão PA: o Caribe amazônico no Rio Tapajós", "Alter do Chão", "Brasil", "brasil", False, "STM"),
    ("Manaus e Amazônia: ecoturismo e passeios de barco", "Manaus", "Brasil", "brasil", False, "MAO"),
    ("Pantanal Sul: melhor época para ver fauna", "Pantanal", "Brasil", "brasil", False, "CGR"),
    ("Urubici e Serra Catarinense: mirantes e frio", "Urubici", "Brasil", "brasil", False, "FLN"),
    ("Campos do Jordão SP: roteiro de inverno e natureza", "Campos do Jordão", "Brasil", "brasil", False, "GRU"),
    # Europa
    ("Roteiro em Lisboa: bairros, mirantes e bate-voltas", "Lisboa", "Portugal", "europa", True, "LIS"),
    ("Porto e Vale do Douro: vinícolas e centro histórico", "Porto", "Portugal", "europa", True, "OPO"),
    ("Algarve em Portugal: melhores praias e falésias", "Algarve", "Portugal", "europa", True, "OPO"),
    ("Madri na Espanha: museus, parques e tapas", "Madri", "Espanha", "europa", True, "MAD"),
    ("Barcelona em 4 dias: Gaudí, bairros e praia", "Barcelona", "Espanha", "europa", True, "BCN"),
    ("Sevilha e Andaluzia: arquitetura e cultura", "Sevilha", "Espanha", "europa", True, "MAD"),
    ("Paris em 5 dias: bairros, museus e transporte", "Paris", "França", "europa", True, "CDG"),
    ("Roma em 4 dias: história, gastronomia e ingressos", "Roma", "Itália", "europa", True, "FCO"),
    ("Florença e Toscana: arte, vilas e estradas", "Florença", "Itália", "europa", True, "FCO"),
    ("Veneza em 2 dias: canais, ilhas e como economizar", "Veneza", "Itália", "europa", True, "MXP"),
    ("Milão e Lago de Como: roteiro de arte e lagos", "Milão", "Itália", "europa", True, "MXP"),
    ("Londres em 5 dias: bairros, museus grátis e metrô", "Londres", "Reino Unido", "europa", True, "LHR"),
    ("Edimburgo na Escócia: castelo, trilhas e pubs", "Edimburgo", "Reino Unido", "europa", True, "LHR"),
    ("Amsterdã em 3 dias: canais, bikes e museus", "Amsterdã", "Países Baixos", "europa", True, "AMS"),
    ("Praga na República Tcheca: centro histórico e custos", "Praga", "República Tcheca", "europa", True, "FRA"),
    ("Viena na Áustria: palácios, música e cafés", "Viena", "Áustria", "europa", True, "MUC"),
    ("Munique e Baviera: castelos e bate-voltas", "Munique", "Alemanha", "europa", True, "MUC"),
    ("Berlim em 4 dias: história, cultura e vida urbana", "Berlim", "Alemanha", "europa", True, "FRA"),
    ("Zurique e Alpes Suíços: trens panorâmicos e custos", "Zurique", "Suíça", "europa", True, "ZRH"),
    ("Atenas e ilhas gregas: como planejar o roteiro", "Atenas", "Grécia", "europa", True, "ATH"),
    ("Santorini na Grécia: melhor época e como economizar", "Santorini", "Grécia", "europa", True, "ATH"),
    ("Istambul na Turquia: Ásia e Europa no mesmo roteiro", "Istambul", "Turquia", "europa", True, "IST"),
    ("Capadócia na Turquia: balões, vales e cavernas", "Capadócia", "Turquia", "europa", True, "IST"),
    ("Dublin na Irlanda: cidade, falésias e bate-voltas", "Dublin", "Irlanda", "europa", True, "LHR"),
    ("Dubrovnik na Croácia: muralhas e Mar Adriático", "Dubrovnik", "Croácia", "europa", True, "FCO"),
    # América do Sul
    ("Buenos Aires em 4 dias: bairros, tango e câmbio", "Buenos Aires", "Argentina", "america_sul", True, "EZE"),
    ("Bariloche na Argentina: inverno, lagos e trilhas", "Bariloche", "Argentina", "america_sul", True, "BRC"),
    ("Mendoza na Argentina: vinícolas e Cordilheira", "Mendoza", "Argentina", "america_sul", True, "EZE"),
    ("Santiago do Chile: bairros, vinícolas e neve", "Santiago", "Chile", "america_sul", True, "SCL"),
    ("Deserto do Atacama no Chile: altitude e passeios", "San Pedro de Atacama", "Chile", "america_sul", True, "SCL"),
    ("Patagônia Chilena: Torres del Paine e trilhas", "Torres del Paine", "Chile", "america_sul", True, "SCL"),
    ("Montevidéu no Uruguai: rambla, mercados e vinícolas", "Montevidéu", "Uruguai", "america_sul", True, "MVD"),
    ("Colônia do Sacramento e Punta del Este: bate-volta", "Punta del Este", "Uruguai", "america_sul", True, "MVD"),
    ("Cusco e Machu Picchu no Peru: altitude e ingressos", "Cusco", "Peru", "america_sul", True, "CUZ"),
    ("Lima no Peru: gastronomia, Miraflores e centro", "Lima", "Peru", "america_sul", True, "LIM"),
    ("Bogotá na Colômbia: cultura, Monserrate e altitude", "Bogotá", "Colômbia", "america_sul", True, "BOG"),
    ("Cartagena na Colômbia: cidade murada e ilhas", "Cartagena", "Colômbia", "america_sul", True, "CTG"),
    ("Medellín na Colômbia: bairros, inovação e bate-voltas", "Medellín", "Colômbia", "america_sul", True, "BOG"),
    ("Salar de Uyuni na Bolívia: guia de travessia", "Uyuni", "Bolívia", "america_sul", True, "LIM"),
    ("Quito e Galápagos no Equador: planejamento prático", "Quito", "Equador", "america_sul", True, "BOG"),
    # Ásia
    ("Tóquio no Japão: bairros, metrô e gastronomia", "Tóquio", "Japão", "asia", True, "HND"),
    ("Kyoto no Japão: templos, tradições e melhor época", "Kyoto", "Japão", "asia", True, "KIX"),
    ("Osaka no Japão: comida de rua e bate-voltas", "Osaka", "Japão", "asia", True, "KIX"),
    ("Seul na Coreia do Sul: palácios, cultura e transporte", "Seul", "Coreia do Sul", "asia", True, "ICN"),
    ("Bangkok na Tailândia: templos, mercados e custos", "Bangkok", "Tailândia", "asia", True, "BKK"),
    ("Chiang Mai na Tailândia: cultura e natureza", "Chiang Mai", "Tailândia", "asia", True, "BKK"),
    ("Ilhas Phi Phi e Krabi na Tailândia: roteiro prático", "Krabi", "Tailândia", "asia", True, "BKK"),
    ("Singapura em 3 dias: atrações, metrô e gastronomia", "Singapura", "Singapura", "asia", True, "SIN"),
    ("Bali na Indonésia: Ubud, praias e templos", "Bali", "Indonésia", "asia", True, "SIN"),
    ("Dubai nos Emirados Árabes: deserto, bairros e custos", "Dubai", "Emirados Árabes", "asia", True, "DXB"),
    ("Doha no Catar: escala longa, museus e souq", "Doha", "Catar", "asia", True, "DOH"),
    ("Hanói e Baía de Ha Long no Vietnã: guia prático", "Hanói", "Vietnã", "asia", True, "BKK"),
    ("Siem Reap e Angkor Wat no Camboja: ingressos e dicas", "Siem Reap", "Camboja", "asia", True, "BKK"),
    ("Petra e Wadi Rum na Jordânia: roteiro pelo deserto", "Petra", "Jordânia", "asia", True, "DOH"),
    # América do Norte
    ("Nova York em 5 dias: bairros, metrô e economia", "Nova York", "Estados Unidos", "america_norte", True, "JFK"),
    ("Miami na Flórida: praias, bairros e compras", "Miami", "Estados Unidos", "america_norte", True, "MIA"),
    ("Orlando na Flórida: parques, transporte e dicas", "Orlando", "Estados Unidos", "america_norte", True, "MCO"),
    ("Los Angeles na Califórnia: praias e logística de carro", "Los Angeles", "Estados Unidos", "america_norte", True, "LAX"),
    ("São Francisco na Califórnia: bairros e pontes", "São Francisco", "Estados Unidos", "america_norte", True, "SFO"),
    ("Las Vegas e Grand Canyon: roteiro e bate-voltas", "Las Vegas", "Estados Unidos", "america_norte", True, "LAS"),
    ("Toronto no Canadá: bairros, lagos e Cataratas", "Toronto", "Canadá", "america_norte", True, "YYZ"),
    ("Vancouver e Banff no Canadá: natureza e montanhas", "Vancouver", "Canadá", "america_norte", True, "YYZ"),
    ("Cidade do México: bairros, museus e gastronomia", "Cidade do México", "México", "america_norte", True, "MEX"),
    ("Cancún e Riviera Maya: praias, cenotes e ruínas", "Cancún", "México", "america_norte", True, "CUN"),
    ("Punta Cana na República Dominicana: praias e dicas", "Punta Cana", "República Dominicana", "america_norte", True, "PUJ"),
    ("Cidade do Panamá: canal, casco viejo e conexão", "Cidade do Panamá", "Panamá", "america_norte", True, "PTY"),
    # África
    ("Cidade do Cabo na África do Sul: Table Mountain e vinícolas", "Cidade do Cabo", "África do Sul", "africa", True, "CPT"),
    ("Johanesburgo e Parque Kruger: guia de safári", "Kruger", "África do Sul", "africa", True, "JNB"),
    ("Marrakech no Marrocos: medina, souks e deserto", "Marrakech", "Marrocos", "africa", True, "MAD"),
    ("Cairo e Pirâmides de Gizé no Egito: roteiro prático", "Cairo", "Egito", "africa", True, "DOH"),
    ("Luxor e Vale dos Reis no Egito: templos e Nilo", "Luxor", "Egito", "africa", True, "DOH"),
    ("Zanzibar na Tanzânia: praias e Stone Town", "Zanzibar", "Tanzânia", "africa", True, "DOH"),
    ("Ilhas Maurício: praias, lagos e melhor época", "Ilhas Maurício", "Maurício", "africa", True, "DXB"),
    ("Nairóbi e safári no Quênia: planejamento básico", "Nairóbi", "Quênia", "africa", True, "DOH"),
    # Oceania
    ("Sydney na Austrália: ópera, praias e Blue Mountains", "Sydney", "Austrália", "oceania", True, "SYD"),
    ("Melbourne na Austrália: cultura, cafés e Great Ocean Road", "Melbourne", "Austrália", "oceania", True, "SYD"),
    ("Auckland na Nova Zelândia: ilhas e ponto de partida", "Auckland", "Nova Zelândia", "oceania", True, "SYD"),
    ("Queenstown na Nova Zelândia: aventura e fiordes", "Queenstown", "Nova Zelândia", "oceania", True, "SYD"),
    ("Gold Coast e Grande Barreira de Corais na Austrália", "Gold Coast", "Austrália", "oceania", True, "SYD"),
]


def canonical_topic_key(text: str) -> str:
    """Chave canônica determinística sem acentos/pontuação para impedir duplicidade."""
    cleaned = unicodedata.normalize("NFKD", text or "").encode("ascii", "ignore").decode("ascii")
    cleaned = re.sub(r"[^a-z0-9\s]", " ", cleaned.lower())
    return re.sub(r"\s+", " ", cleaned).strip()[:190]


def seed_topic_queue(db: Session) -> int:
    """Insere destinos globais na fila de forma idempotente (ignora chaves já existentes)."""
    existing_keys = set(db.scalars(select(models.TopicQueue.canonical_key)).all())
    added = 0
    for topic, destination, country, region, is_intl, iata in GLOBAL_DESTINATIONS:
        key = canonical_topic_key(f"{destination} {country}")
        if not key or key in existing_keys:
            continue
        db.add(
            models.TopicQueue(
                topic=topic,
                canonical_key=key,
                destination=destination,
                country=country,
                region=region,
                is_international=is_intl,
                iata_code=iata,
                status="pending",
            )
        )
        existing_keys.add(key)
        added += 1
    if added:
        db.commit()
    return added


def pick_next_topic(
    db: Session,
    cannibal_check: Callable[[Session, str], models.Post | None] | None = None,
) -> models.TopicQueue | None:
    """Seleciona o próximo destino pendente em round-robin por região, evitando repetição."""
    last_used = db.scalar(
        select(models.TopicQueue)
        .where(models.TopicQueue.status == "generated")
        .order_by(models.TopicQueue.used_at.desc(), models.TopicQueue.id.desc())
        .limit(1)
    )
    if last_used and last_used.region in REGION_ORDER:
        start_idx = (REGION_ORDER.index(last_used.region) + 1) % len(REGION_ORDER)
    else:
        start_idx = 0

    rotated_regions = list(REGION_ORDER[start_idx:]) + list(REGION_ORDER[:start_idx])
    for region in rotated_regions:
        candidates = db.scalars(
            select(models.TopicQueue)
            .where(models.TopicQueue.status == "pending", models.TopicQueue.region == region)
            .order_by(models.TopicQueue.id.asc())
            .limit(10)
        ).all()
        for item in candidates:
            if cannibal_check and cannibal_check(db, item.topic):
                item.status = "skipped"
                item.used_at = utcnow()
                db.commit()
                continue
            return item

    # Fallback se houver região fora de REGION_ORDER
    pending = db.scalars(
        select(models.TopicQueue)
        .where(models.TopicQueue.status == "pending")
        .order_by(models.TopicQueue.id.asc())
        .limit(10)
    ).all()
    for item in pending:
        if cannibal_check and cannibal_check(db, item.topic):
            item.status = "skipped"
            item.used_at = utcnow()
            db.commit()
            continue
        return item
    return None


def mark_topic_generated(db: Session, queue_id: int, post_id: int) -> None:
    row = db.get(models.TopicQueue, queue_id)
    if row:
        row.status = "generated"
        row.post_id = post_id
        row.used_at = utcnow()
        db.commit()


def mark_topic_failed(db: Session, queue_id: int) -> None:
    row = db.get(models.TopicQueue, queue_id)
    if row:
        row.status = "failed"
        row.used_at = utcnow()
        db.commit()
