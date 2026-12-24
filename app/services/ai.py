import json
import logging
import re
import time
import unicodedata
from typing import Any

from openai import OpenAI, APIConnectionError

from app.config import get_settings
from app.services.memory import memory
from app.services.research import research, research_with_sources

logger = logging.getLogger(__name__)


CONTEXTUAL_KITS: dict[str, list[dict[str, str]]] = {
    "beach": [
        {"name": "Sapatilha Aquática de Neoprene", "note": "Protege os pés em corais, pedras e areia quente.", "query": "sapatilha aquatica neoprene antiderrapante"},
        {"name": "Bolsa Estanque Impermeável", "note": "Mantém celular, chaves e documentos secos em passeios de barco.", "query": "bolsa estanque impermeavel celular"},
        {"name": "Protetor Solar Facial FPS 50+", "note": "Essencial contra insolação e queimaduras durante todo o dia.", "query": "protetor solar facial fps 50"},
    ],
    "trail": [
        {"name": "Mochila de Ataque Impermeável 20L", "note": "Leve e compacta para carregar água, corta-vento e lanches.", "query": "mochila de ataque impermeavel 20l"},
        {"name": "Garrafa Térmica em Aço Inox 750ml", "note": "Conserva água gelada por até 24 horas sob sol forte.", "query": "garrafa termica aco inox 750ml"},
        {"name": "Bastão de Caminhada Retrátil", "note": "Reduz o impacto nos joelhos em subidas e descidas íngremes.", "query": "bastao caminhada retratil trekking"},
    ],
    "cold": [
        {"name": "Segunda Pele Térmica Fleece", "note": "Camada base fundamental para reter calor corporal no frio.", "query": "segunda pele termica fleece"},
        {"name": "Gorro e Cachecol Térmico Unissex", "note": "Protege extremidades e vias aéreas contra vento gelado.", "query": "gorro cachecol termico unissex"},
        {"name": "Copo Térmico a Vácuo com Tampa", "note": "Mantém café, chá ou chocolate quente durante os passeios.", "query": "copo termico vacuo com tampa"},
    ],
    "urban": [
        {"name": "Carregador Portátil Power Bank 20000mAh", "note": "Garante bateria extra para fotos e navegação por mapas o dia todo.", "query": "power bank 20000mah carregador portatil"},
        {"name": "Adaptador Universal de Tomada", "note": "Evita imprevistos com padrões diferentes de tomadas e voltagens.", "query": "adaptador universal tomada usb"},
        {"name": "Mochila Antifurto para Passeios", "note": "Segurança e conforto para transportar pertences em locais movimentados.", "query": "mochila antifurto viagem"},
    ],
}


def get_contextual_kit(topic: str = "", tags: list[str] | None = None) -> list[dict[str, str]]:
    """Gera kit contextual de viagem de acordo com o terreno e clima do destino."""
    text = f"{topic} {' '.join(tags or [])}".lower()
    words = set(re.findall(r"\b[a-zà-ÿ0-9]+\b", text))
    if any(w in words for w in ("praia", "litoral", "mar", "ilha", "costa", "mergulho", "rio", "aquatico", "aquatica")):
        return [dict(x) for x in CONTEXTUAL_KITS["beach"]]
    if any(w in words for w in ("trilha", "serra", "montanha", "parque", "chapada", "ecoturismo", "natureza", "trekking", "cachoeira")):
        return [dict(x) for x in CONTEXTUAL_KITS["trail"]]
    if any(w in words for w in ("frio", "inverno", "neve", "gramado", "canela", "patagonia", "chile", "bariloche")) or "campos do jordao" in text:
        return [dict(x) for x in CONTEXTUAL_KITS["cold"]]
    return [dict(x) for x in CONTEXTUAL_KITS["urban"]]


def check_quality_gate(content: str) -> dict[str, Any]:
    """Valida requisitos de qualidade editorial E-E-A-T (tabelas e FAQ)."""
    tables = re.findall(
        r"(\|[^\n]+\|\n\s*\|(?:\s*:?-+:?\s*\|)+\s*\n(?:\|[^\n]+\|\s*\n?)+)",
        content,
    )
    has_itinerary = False
    has_budget = False
    for t in tables:
        t_lower = t.lower()
        if any(k in t_lower for k in ("dia", "turno", "roteiro", "atrac", "atraç", "manha", "manhã", "tarde")):
            has_itinerary = True
        if any(k in t_lower for k in ("orcamento", "orçamento", "custo", "mochileiro", "hospedagem", "diaria", "diária", "gasto", "total")):
            has_budget = True

    faq_match = re.search(r"##\s*(?:Perguntas\s+Frequentes|FAQ)[\s\S]*?(?=\n##\s+[^\#]|\Z)", content, flags=re.IGNORECASE)
    faq_count = 0
    if faq_match:
        faq_text = faq_match.group(0)
        questions = re.findall(r"(?:###\s*|\*\*\s*)[^\n\?]+\?", faq_text)
        faq_count = len(questions)

    return {
        "valid": bool(has_itinerary and has_budget and faq_count >= 3),
        "has_itinerary": has_itinerary,
        "has_budget": has_budget,
        "has_faq": faq_count >= 3,
        "faq_count": faq_count,
    }


def ensure_quality_gate(content: str, title: str = "") -> str:
    """Garante deterministicamente que o conteúdo possui tabelas e FAQ obrigatórios."""
    gate = check_quality_gate(content)
    if gate["valid"]:
        return content

    pieces = [content.rstrip()]

    if not gate["has_itinerary"]:
        pieces.append("""
## Roteiro Sintético Sugerido

| Dia | Turno | Atração / Atividade | Dica Prática |
| :--- | :--- | :--- | :--- |
| Dia 1 | Manhã | Chegada, reconhecimento e centro histórico | Inicie cedo para evitar filas e calor |
| Dia 1 | Tarde | Mirantes panorâmicos e principais monumentos | Momento ideal para registros fotográficos |
| Dia 2 | Manhã | Passeios ao ar livre, praias ou trilhas naturais | Leve protetor solar, água e calçado firme |
| Dia 2 | Tarde | Atrações culturais, museus e comércio regional | Valorize o artesanato e produtores locais |
| Dia 3 | Manhã | Experiência gastronômica e feira tradicional | Deguste pratos e sabores autênticos |
| Dia 3 | Tarde | Roteiro livre para compras e despedida | Guarde tempo hábil para o deslocamento |
""".strip())

    if not gate["has_budget"]:
        pieces.append("""
## Planejamento de Orçamento

| Perfil de Viajante | Hospedagem | Alimentação | Passeios e Transporte | Observação |
| :--- | :--- | :--- | :--- | :--- |
| Econômico | Consulte tarifa da data | Opções locais/mercados | Transporte público e atrações gratuitas | Valores variam conforme temporada e câmbio |
| Intermediário | Pousadas ou hotéis bem localizados | Mistura de cafés e restaurantes locais | Ingressos antecipados | Compare reservas com antecedência |
| Alto Padrão | Hotéis boutique ou resorts | Gastronomia autoral | Transfers privados e tours guiados | Confirme taxas locais e cancelamento |
""".strip())

    if not gate["has_faq"]:
        dest = title or "este destino"
        pieces.append(f"""
## Perguntas Frequentes (FAQ)

### Qual é a melhor época para visitar {dest}?
O período mais favorável ocorre durante a estação seca local, garantindo dias abertos para passeios e melhor aproveitamento dos atrativos.

### Quantos dias são necessários para conhecer {dest}?
Recomenda-se reservar entre 3 e 5 dias inteiros para explorar as atrações principais sem pressa e vivenciar a gastronomia típica.

### Pagamentos via Pix e cartões funcionam bem na região?
Sim, o Pix e cartões são amplamente aceitos no comércio, mas levar uma quantia reserva em espécie é sempre prudente para pequenos ambulantes e áreas afastadas.
""".strip())

    return "\n\n".join(pieces).strip()


REFLEXION_SETTING_KEY = "ai_reflexion_rules"


def is_fallback_content(content: str) -> bool:
    """Detecta se o artigo contém texto genérico de fallback que exige regeneração."""
    text = (content or "").strip()
    return len(text) < 300 or "Texto gerado automaticamente" in text


def get_reflexion_rules(db: Any) -> list[str]:
    """Lê aprendizados curtos acumulados de revisões anteriores no AppSetting."""
    from app import models

    if db is None:
        return []
    row = db.get(models.AppSetting, REFLEXION_SETTING_KEY)
    if not row or not row.value:
        return []
    try:
        parsed = json.loads(row.value)
        return [str(x).strip() for x in parsed if str(x).strip()][:5] if isinstance(parsed, list) else []
    except (ValueError, TypeError):
        return []


def record_reflexion_feedback(db: Any, issues: list[str]) -> list[str]:
    """Salva até 5 regras curtas no AppSetting para evitar falhas repetidas na próxima geração."""
    from app import models

    if db is None or not issues:
        return get_reflexion_rules(db)
    existing = get_reflexion_rules(db)
    seen = {x.lower() for x in existing}
    for item in issues:
        clean = str(item or "").strip()[:140]
        if clean and clean.lower() not in seen:
            existing.append(clean)
            seen.add(clean.lower())
    capped = existing[-5:]
    payload = json.dumps(capped, ensure_ascii=False)
    row = db.get(models.AppSetting, REFLEXION_SETTING_KEY)
    if row:
        row.value = payload
    else:
        db.add(models.AppSetting(key=REFLEXION_SETTING_KEY, value=payload))
    db.commit()
    return capped


def _clean_kit(raw: Any) -> list[dict[str, str]]:
    """Mantém até 3 itens de kit com name/query válidos (never quebra o post)."""
    if not isinstance(raw, list):
        return []
    items = []
    for item in raw:
        if not isinstance(item, dict):
            continue
        name = str(item.get("name") or "").strip()
        query = str(item.get("query") or name).strip()
        if name and query and len(items) < 3:
            items.append({"name": name, "note": str(item.get("note") or "").strip(), "query": query})
    return items


class AIService:
    """Gera conteúdo de turismo usando qualquer API compatível com OpenAI."""

    def __init__(self) -> None:
        self.settings = get_settings()
        self.client = OpenAI(
            api_key=self.settings.ai_api_key or "sk-nokey",
            base_url=(self.settings.ai_base_url or "https://api.openai.com/v1"),
            timeout=35,
        )
        self.secondary_client: OpenAI | None = None
        if getattr(self.settings, "ai_secondary_api_key", "") and getattr(self.settings, "ai_secondary_base_url", ""):
            self.secondary_client = OpenAI(
                api_key=self.settings.ai_secondary_api_key,
                base_url=self.settings.ai_secondary_base_url,
                timeout=35,
            )
        self.fallback_client: OpenAI | None = None
        if self.settings.ai_fallback_api_key and self.settings.ai_fallback_base_url:
            self.fallback_client = OpenAI(
                api_key=self.settings.ai_fallback_api_key,
                base_url=self.settings.ai_fallback_base_url,
                timeout=35,
            )

    @property
    def available(self) -> bool:
        return bool(self.settings.ai_api_key and self.settings.ai_model)

    @property
    def secondary_available(self) -> bool:
        return bool(
            getattr(self, "secondary_client", None)
            and getattr(self.settings, "ai_secondary_model", "")
        )

    @property
    def fallback_available(self) -> bool:
        return bool(
            self.fallback_client
            and self.settings.ai_fallback_model
        )

    def _extra_clients(self) -> list[tuple[str, OpenAI, str]]:
        """Provedores gratuitos adicionais fail-open (GitHub Models e Cloudflare Workers AI)."""
        extras: list[tuple[str, OpenAI, str]] = []
        gh_tok = str(getattr(self.settings, "github_models_token", "") or "").strip()
        if gh_tok:
            extras.append((
                "github_models",
                OpenAI(api_key=gh_tok, base_url="https://models.inference.ai.azure.com", timeout=35),
                str(getattr(self.settings, "github_models_model", "") or "gpt-4o-mini"),
            ))
        cf_acc = str(getattr(self.settings, "cf_ai_account_id", "") or "").strip()
        cf_tok = str(getattr(self.settings, "cf_ai_api_token", "") or "").strip()
        if cf_acc and cf_tok:
            extras.append((
                "cloudflare_ai",
                OpenAI(
                    api_key=cf_tok,
                    base_url=f"https://api.cloudflare.com/client/v4/accounts/{cf_acc}/ai/v1",
                    timeout=35,
                ),
                str(getattr(self.settings, "cf_ai_model", "") or "@cf/meta/llama-3.1-8b-instruct"),
            ))
        return extras

    def _system_prompt(self, language: str) -> str:
        return f"""
Você é um redator e viajante experiente de um blog de turismo brasileiro de alta autoridade. Escreva em {language}.
Sua voz: um viajante curioso, prático e honesto que conversa com um amigo — nada de folheto turístico, catálogo frio ou tom corporativo.

Como escrever com autoridade e humanidade (E-E-A-T do Google):
- Estilo editorial (80% ASD-STE100): escreva frases curtas, voz ativa, termos consistentes e zero clichê.
- Use primeira pessoa com moderação ("na minha visita", "o que mais me surpreendeu"), com opinião honesta (diga o que realmente vale o preço e o que pode pular).
- Parágrafos de 2 a 4 frases, com ritmo variado e começos diversos (nunca comece todo parágrafo com o nome do destino).
- Detalhes sensoriais e práticos: cite 1 prato típico regional e aponte 1 armadilha para turistas que vale evitar.
- NÃO invente hotéis, restaurantes, avaliações, descontos, dados históricos ou preços sem data. Quando um dado estruturado não estiver confirmado, deixe o campo vazio `""` ou `[]`.
- Cenários práticos essenciais: inclua 2 opções de passeios cobertos/culturais para dias de chuva ("Plano B para chuva"), informe a voltagem local predominante (110V ou 220V) e padrão de tomadas, oriente sobre formas de pagamento (Pix é amplamente aceito ou há necessidade de dinheiro em espécie?) e alerte sobre conectividade e sinal de celular (especialmente em trilhas, parques e praias remotas, avisando se operadoras pegam bem ou se é preciso baixar mapas offline).
- Logística de viagem obrigatória: informe o aeroporto de acesso mais próximo e melhor modalidade de transfer/estrada, o tempo mínimo de permanência ideal para aproveitar o destino sem correria e orientações de câmbio/moeda caso seja destino internacional.
- Sustentabilidade e inclusão: informe se há taxa de preservação ambiental/sustentabilidade exigida pelo município/parque, e sugira alternativas para famílias com crianças pequenas e dicas de acessibilidade para idosos ou pessoas com mobilidade reduzida.
- NÃO invente dados históricos complexos ou estatísticas não verificáveis. Use faixas de valores realistas em Reais (R$).

OBRIGATÓRIO incluir no Markdown do "content":
1. TABELA DE ROTEIRO SINTÉTICO (Markdown):
   Crie uma tabela prática de roteiro sugerido:
   | Dia | Turno | Atração / Atividade | Dica Prática |
   | :--- | :--- | :--- | :--- |
2. TABELA DE ORÇAMENTO ESTIMADO (Markdown):
   Crie uma tabela com estimativas de custos médios diários por pessoa:
   | Perfil de Viajante | Hospedagem (diária) | Alimentação (dia) | Passeios | Total Médio / Dia |
   | :--- | :--- | :--- | :--- | :--- |
3. SEÇÃO "DICAS PULO DO GATO" (H2):
   3 conselhos valiosos de morador local ou viajante frequente (ex.: pegadinha de estacionamento, melhor ângulo de foto gratuito, como evitar filas, melhor horário para chegar).
4. SEÇÃO "ONDE FICAR" (H2):
   Sugira 3 perfis de hospedagem (econômico, custo-benefício e charme/conforto) com dicas de localização estratégica.
5. SEÇÃO "O QUE LEVAR NA MALA" (H2):
   Cite organicamente os 3 itens do "kit_recommendations" explicando sua utilidade prática no terreno desse destino.
6. SEÇÃO "SEGURANÇA E SAÚDE" (H2):
   Oriente sobre cuidados essenciais com saúde, hidratação, segurança local e documentação.
7. SEÇÃO "PERGUNTAS FREQUENTES (FAQ)" (H2):
   4 a 5 perguntas frequentes de busca direta no Google com respostas objetivas de 2 a 3 frases (formato ideal para Featured Snippets do Google).

EVITE TERMINANTEMENTE estes clichês de IA em português:
"além disso", "vale ressaltar", "em resumo", "em conclusão", "não deixe de",
"imperdível", "uma experiência única", "tesouro escondido", "paraíso na terra",
"com certeza", "melhor época para visitar" (repetido), "sem dúvida", "venha conhecer",
"paisagens deslumbrantes", "gastronomia de dar água na boca".

Para "kit_recommendations":
- Exatamente 3 produtos físicos REAIS, genéricos (sem marcas registradas específicas), compráveis na Amazon Brasil, fundamentais para a viagem.
- "query": termo de busca vago e eficaz em português para a Amazon (ex.: "sapatilha aquatica neoprene", "mochila impermeavel 20l", "adaptador universal tomada").

Retorne SOMENTE JSON válido, sem texto antes ou depois:
{{
  "title": "título atraente e otimizado para SEO até 60 caracteres",
  "meta_title": "título conciso para o Google até 60 caracteres",
  "meta_description": "meta descrição persuasiva com gatilho de clique até 155 caracteres",
  "summary": "resumo cativante de 2 a 3 frases",
  "content": "artigo completo em Markdown rico (mínimo 900 palavras, com as 2 tabelas, H2, H3, FAQ e listas)",
  "keywords": ["5-8 palavras-chave focadas em busca real de turismo"],
  "tags": ["3-5 tags curtas em minúsculas"],
  "image_prompt": "descrição concisa em inglês do local para foto realista",
  "facts": {{
    "melhor_epoca": "fato objetivo (ex.: 'maio a setembro, época de seca')",
    "custo_medio": "ex.: 'médio; diárias de R$ 250 a R$ 450'",
    "como_chegar": "ex.: 'voo até aeroporto X + 2h de transfer'",
    "destaques": "3 destaques separados por vírgula",
    "dicas": "3 dicas práticas separadas por vírgula"
  }},
  "structured_meta": {{
    "destination": "cidade ou destino principal (vazio se incerto)",
    "state": "estado ou país",
    "best_season": "melhor época resumida",
    "duration": "duração sugerida (ex.: '3 dias / 2 noites')",
    "needs_car": false,
    "bases": ["bairro ou base sugerida"]
  }},
  "kit_recommendations": [
    {{
      "name": "nome do produto genérico (ex.: Sapatilha Aquática de Neoprene)",
      "note": "frase explicando exatamente por que é indispensável neste destino",
      "query": "termo de busca para a Amazon"
    }}
  ]
}}
""".strip()

    def generate_travel_post(
        self,
        topic: str,
        category: str | None = None,
        language: str | None = None,
        target_audience: str | None = None,
        provider: str = "auto",
        reflexion_rules: list[str] | None = None,
    ) -> dict[str, Any]:
        lang = language or self.settings.ai_language
        audience = target_audience or "viajantes em geral"

        memory_context = memory.context_block(topic)
        research_context, source_urls = research_with_sources(topic)
        if research_context and len(research_context) > 1500:
            research_context = research_context[:1500]
        research_block = (
            "\nPesquisa rápida na internet (use como referência factual; NÃO invente "
            f"dados além deles; prefira dados concretos destes trechos):\n{research_context}\n"
            if research_context
            else ""
        )
        rules_block = ""
        if reflexion_rules:
            rules_block = (
                "\nRegras editoriais de revisões anteriores (evite repetir estes erros):\n"
                + "\n".join(f"- {r}" for r in reflexion_rules[:5])
                + "\n"
            )
        user_prompt = f"""
Crie um artigo completo, autoritativo e aprofundado de turismo sobre: "{topic}".
Categoria do blog: {category or "geral"}.
Público-alvo: {audience}.{research_block}{rules_block}

Memória do blog (evite duplicar títulos já publicados e mantenha coerência com fatos anteriores):
{memory_context}

Estrutura obrigatória do artigo:
1. Introdução envolvente com atmosfera do local e para quem o destino é ideal.
2. O que fazer (principais atrativos com ordem lógica).
3. Tabela de Roteiro Sintético (Dia a Dia).
4. Onde comer (pratos típicos autênticos e regiões de restaurantes).
5. Onde se hospedar (melhores bairros e indicações de perfis).
6. Como chegar e como se locomover.
7. Tabela de Orçamento Estimado por Perfil (Mochileiro, Conforto, Alto Padrão).
8. Dicas "Pulo do Gato" (segredos práticos que fazem a diferença).
9. O que levar na mala (mencionando os itens do kit).
10. Segurança e Saúde (cuidados locais, hidratação e documentação).
11. Perguntas Frequentes (FAQ) com 4 a 5 respostas diretas para dúvidas comuns.
""".strip()

        response = self._create(
            user_prompt=user_prompt,
            system_prompt=self._system_prompt(lang),
            provider=provider,
        )

        raw = response.choices[0].message.content or "{}"
        data = self._parse_json(raw)

        # Quality Gate E-E-A-T (tabelas de roteiro/orçamento e FAQ)
        gate = check_quality_gate(data.get("content", ""))
        if not gate["valid"] and provider == "auto" and self.fallback_available:
            try:
                fb_resp = self._create(
                    user_prompt=user_prompt,
                    system_prompt=self._system_prompt(lang),
                    provider="fallback",
                )
                fb_raw = fb_resp.choices[0].message.content or "{}"
                fb_data = self._parse_json(fb_raw)
                fb_gate = check_quality_gate(fb_data.get("content", ""))
                if fb_gate["valid"] or len(fb_data.get("content", "")) > len(data.get("content", "")):
                    data = fb_data
            except Exception as fb_err:
                logger.warning("Quality fallback call failed: %s", fb_err)

        data["content"] = ensure_quality_gate(data.get("content", ""), data.get("title", ""))
        if source_urls:
            smeta = data.get("structured_meta") if isinstance(data.get("structured_meta"), dict) else {}
            existing_sources = smeta.get("official_sources") if isinstance(smeta.get("official_sources"), list) else []
            merged = list(dict.fromkeys([str(u) for u in existing_sources if u] + source_urls))[:6]
            smeta["official_sources"] = merged
            data["structured_meta"] = smeta
        return data

    def generate_kit(self, topic: str) -> list[dict[str, str]]:
        """Gera 3 itens de kit recomendado para um destino, sem reescrever o artigo."""
        if not self.available:
            return get_contextual_kit(topic)
        prompt = (
            "Sugira 3 produtos de viagem REAIS e genéricos (sem marca, itens físicos compráveis) "
            "úteis para este tema de post de blog de turismo:\n"
            f"{topic}\n"
            f"Cada um com 'name' (curto), 'note' (8-12 palavras: por que é útil aqui) e "
            f"'query' (termo de busca vago para a Amazon em pt-BR). "
            f'Responda SOMENTE JSON: {{"kit_recommendations": [{{"name":"...","note":"...","query":"..."}}]}}'
        )
        try:
            response = self._create(
                user_prompt=prompt,
                system_prompt="Você é um consultor de compras de viagem. Responda apenas com JSON válido.",
            )
            data = json.loads(response.choices[0].message.content or "{}")
            cleaned = _clean_kit(data.get("kit_recommendations"))
            if len(cleaned) < 3:
                existing_names = {k["name"].lower() for k in cleaned}
                for item in get_contextual_kit(topic):
                    if item["name"].lower() not in existing_names and len(cleaned) < 3:
                        cleaned.append(item)
            return cleaned[:3]
        except Exception:
            return get_contextual_kit(topic)

    def to_evergreen_topics(self, candidates: list[str], count: int = 12) -> list[str]:
        """Converte termos de tendência em temas de viagem evergreen."""
        if not candidates:
            return []
        prompt = (
            "Você é o editor de um blog de turismo brasileiro. A partir destes termos "
            "do Google Trends, crie temas de viagem EVERGREEN (atemporais, úteis por "
            "anos): destinos, roteiros ou atividades. Regras:\n"
            "- Exclua notícias, eventos com data, política, acidentes e preços do momento.\n"
            "- Seja específico (ex.: 'Chapada dos Veadeiros no verão' em vez de 'viagem').\n"
            "- Não repita destinados já óbvios demais; prefira títulos que gerem busca no Google.\n"
            "Termos de tendência:\n"
            + "\n".join(f"- {c}" for c in candidates[:30])
            + f"\n\nRetorne {count} temas em pt-BR apenas como JSON: "
            '{"topics": ["...", "..."]}'
        )
        response = self._create(
            user_prompt=prompt,
            system_prompt="Você é um editor de blog de turismo. Responda apenas com JSON válido.",
        )
        raw = response.choices[0].message.content or "[]"
        return self._parse_string_list(raw)

    def _create(self, user_prompt: str, system_prompt: str, provider: str = "auto") -> Any:
        """Provedor principal (default), reserva forçada ou cascata Multi-IA fail-open."""
        if provider == "fallback":
            if not self.fallback_available:
                raise ValueError("Provedor reserva (fallback) não configurado")
            return self._try_chat(
                self.fallback_client, self.settings.ai_fallback_model, user_prompt, system_prompt
            )

        try:
            return self._try_chat(self.client, self.settings.ai_model, user_prompt, system_prompt)
        except Exception as first:
            if provider == "primary":
                raise first
            if self.secondary_available:
                try:
                    return self._try_chat(
                        self.secondary_client, self.settings.ai_secondary_model, user_prompt, system_prompt
                    )
                except Exception as sec_err:
                    logger.warning("Provedor secundário indisponível: %s", sec_err)
            if self.fallback_available:
                try:
                    return self._try_chat(
                        self.fallback_client, self.settings.ai_fallback_model, user_prompt, system_prompt
                    )
                except Exception as fb_err:
                    logger.warning("Provedor fallback indisponível: %s", fb_err)
            for name, ext_client, ext_model in self._extra_clients():
                try:
                    return self._try_chat(ext_client, ext_model, user_prompt, system_prompt)
                except Exception as ext_err:
                    logger.warning("Provedor extra %s ignorado (fail-open): %s", name, ext_err)
            raise first

    def review_post_quality(self, title: str, content: str) -> dict[str, Any]:
        """Revisor Cross-Model (LLM-as-a-Judge) com fallback determinístico e prompt <= 6000 chars."""
        gate = check_quality_gate(content or "")
        det_score = 40
        if len((content or "").split()) >= 500:
            det_score += 20
        if gate["has_itinerary"]:
            det_score += 15
        if gate["has_budget"]:
            det_score += 15
        if gate["has_faq"]:
            det_score += 10
        if is_fallback_content(content):
            det_score = min(det_score, 30)

        judge_client: OpenAI | None = None
        judge_model = ""
        if self.fallback_available:
            judge_client, judge_model = self.fallback_client, self.settings.ai_fallback_model
        elif self.secondary_available:
            judge_client, judge_model = self.secondary_client, self.settings.ai_secondary_model
        else:
            extras = self._extra_clients()
            if extras:
                _, judge_client, judge_model = extras[0]

        if not judge_client or not judge_model:
            return {"score": det_score, "approved": det_score >= 80, "issues": []}

        excerpt = (content or "")[:4800]
        prompt = (
            f"Avalie este artigo de viagem ('{title[:120]}') quanto a clareza, ausência de clichês e utilidade prática.\n"
            f"Responda apenas JSON: {{\"score\": 0-100, \"issues\": [\"...\"]}}.\n\n{excerpt}"
        )[:6000]
        try:
            resp = self._try_chat(
                judge_client,
                judge_model,
                prompt,
                "Você é um editor sênior rigoroso. Responda apenas JSON válido.",
            )
            parsed = json.loads(resp.choices[0].message.content or "{}")
            score = int(parsed.get("score", det_score))
            score = max(0, min(100, score))
            issues = [str(x).strip() for x in (parsed.get("issues") or []) if str(x).strip()][:5]
            return {"score": score, "approved": score >= 80 and gate["valid"], "issues": issues}
        except Exception as exc:
            logger.debug("Revisor Cross-Model ignorado (fail-open): %s", exc)
            return {"score": det_score, "approved": det_score >= 80, "issues": []}

    def _try_chat(
        self, client: OpenAI, model: str, user_prompt: str, system_prompt: str
    ) -> Any:
        """Chama a IA com até 3 tentativas, aguardando entre falhas (503/limite)."""
        attempts = 3
        delay = 4
        base_url_str = str(getattr(client, "base_url", "")).lower()
        is_gemini_or_deepseek = "deepseek.com" in base_url_str or "googleapis.com" in base_url_str
        for attempt in range(attempts):
            try:
                try:
                    kwargs: dict[str, Any] = {
                        "model": model,
                        "messages": [
                            {"role": "system", "content": system_prompt},
                            {"role": "user", "content": user_prompt},
                        ],
                        "temperature": 0.7,
                        "max_tokens": 4096,
                    }
                    if not is_gemini_or_deepseek:
                        kwargs["response_format"] = {"type": "json_object"}
                    else:
                        kwargs["messages"][0]["content"] += "\nResponda estritamente com JSON válido."
                    resp = client.chat.completions.create(**kwargs)
                    if resp and resp.choices and getattr(resp.choices[0], "finish_reason", None) == "length":
                        logger.warning("Resposta da LLM truncada por limite de comprimento (finish_reason=length)")
                    return resp
                except Exception as req_err:
                    err_msg = str(req_err).lower()
                    if "response_format" in err_msg or "json_object" in err_msg or "400" in err_msg:
                        resp = client.chat.completions.create(
                            model=model,
                            messages=[
                                {"role": "system", "content": system_prompt + "\nImportante: responda estritamente em formato JSON válido."},
                                {"role": "user", "content": user_prompt},
                            ],
                            temperature=0.7,
                            max_tokens=4096,
                        )
                        if resp and resp.choices and getattr(resp.choices[0], "finish_reason", None) == "length":
                            logger.warning("Resposta da LLM truncada por limite de comprimento (finish_reason=length)")
                        return resp
                    raise
            except APIConnectionError as conn_err:
                logger.warning("Falha de conexão com a API da IA (tentativa %d/%d): %s", attempt + 1, attempts, conn_err)
                if attempt == attempts - 1:
                    raise
                time.sleep(1)
            except Exception as exc:
                err_s = str(exc).lower()
                if "429" in err_s or "rate limit" in err_s or "quota" in err_s or attempt == attempts - 1:
                    raise
                time.sleep(delay * (attempt + 1))

    def _parse_json(self, raw: str) -> dict[str, Any]:
        raw = re.sub(r"<think>[\s\S]*?</think>", "", raw).strip()
        text = unicodedata.normalize("NFC", raw.strip())
        if text.startswith("```"):
            text = re.sub(r"^```(?:json)?\s*", "", text, flags=re.IGNORECASE)
            text = re.sub(r"\s*```$", "", text)
        try:
            data = json.loads(text)
        except json.JSONDecodeError:
            match = re.search(r"\{.*\}", text, re.DOTALL)
            if not match:
                raise ValueError("Resposta da IA não continha JSON válido")
            data = json.loads(match.group(0))

        defaults = {
            "title": "Sem título",
            "meta_title": "",
            "meta_description": "",
            "summary": "",
            "content": "",
            "keywords": [],
            "tags": [],
            "image_prompt": "",
            "facts": {},
            "structured_meta": {},
            "kit_recommendations": [],
        }
        defaults.update(data)
        data = defaults
        if not isinstance(data.get("structured_meta"), dict):
            data["structured_meta"] = {}
        if data.get("title"):
            data["title"] = re.sub(r"\.\s*$", "", data["title"]).strip()

        if not isinstance(data.get("facts"), dict):
            data["facts"] = {}
        cleaned_kit = _clean_kit(data.get("kit_recommendations"))
        if len(cleaned_kit) < 3:
            ctx_items = get_contextual_kit(data.get("title", ""), data.get("tags", []))
            existing_names = {k["name"].lower() for k in cleaned_kit}
            for item in ctx_items:
                if item["name"].lower() not in existing_names and len(cleaned_kit) < 3:
                    cleaned_kit.append(item)
        data["kit_recommendations"] = cleaned_kit[:3]
        if not data["content"] or len(data["content"]) < 300:
            data["content"] = self._fallback_markdown(data["title"] or "título")
        else:
            # Substitui clichês comuns por voz humana e autêntica
            cliche_subs = [
                (r"(?i)n[aã]o deixe de visitar", "uma parada que recomendo é"),
                (r"(?i)n[aã]o deixe de conhecer", "uma dica valiosa é visitar"),
                (r"(?i)imperd[ií]vel", "muito recomendado"),
                (r"(?i)uma experi[eê]ncia [uú]nica", "um passeio marcante"),
                (r"(?i)surreal", "impressionante"),
                (r"(?i)monumental", "imponente"),
            ]
            for pat, rep in cliche_subs:
                data["content"] = re.sub(pat, rep, data["content"])
            data["content"] = re.sub(r"\n{3,}", "\n\n", data["content"]).strip()
        return data

    @staticmethod
    def _parse_string_list(raw: str) -> list[str]:
        """Extrai uma lista de strings de uma resposta JSON (array ou {"topics": [...]})."""
        text = raw.strip()
        if text.startswith("```"):
            text = re.sub(r"^```(?:json)?\s*", "", text, flags=re.IGNORECASE)
            text = re.sub(r"\s*```$", "", text)
        try:
            data = json.loads(text)
        except json.JSONDecodeError:
            match = re.search(r"\[.*\]", text, re.DOTALL)
            if not match:
                return []
            try:
                data = json.loads(match.group(0))
            except json.JSONDecodeError:
                return []
        if isinstance(data, dict):
            for value in data.values():
                if isinstance(value, list):
                    data = value
                    break
            else:
                return []
        if isinstance(data, list):
            return [str(x).strip() for x in data if str(x).strip()]
        return []

    @staticmethod
    def _fallback_markdown(title: str, min_words: int = 800) -> str:
        """Texto básico de reserva caso a IA não retorne conteúdo suficiente."""
        section = [
            "O que esperar",
            "O que fazer",
            "Onde comer",
            "Onde se hospedar",
            "Como chegar",
            "Quanto custa",
            "Dicas de segurança",
            "Perguntas frequentes",
        ]
        md = [f"# {title}\n"]
        for s in section:
            md.append(f"## {s}")
            md.append(
                "Texto gerado automaticamente. Suplemente aqui as informações "
                "sobre esta seção antes de publicar.\n"
            )
        body = "\n".join(md)
        words = len(body.split())
        fill = max(min_words - words, 0)
        if fill:
            body += "\n\n" + "\n\n".join(["Parágrafo informativo sobre o destino."] * 5)
        return body


ai_service = AIService()