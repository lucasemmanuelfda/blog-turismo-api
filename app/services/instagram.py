from __future__ import annotations

import logging
import httpx

from app.config import get_settings
from app.models import Post
from app.services.ai import ai_service

logger = logging.getLogger(__name__)

GRAPH_API_VERSION = "v21.0"
GRAPH_BASE_URL = f"https://graph.facebook.com/{GRAPH_API_VERSION}"

_IG_SYSTEM_PROMPT = """Você escreve legendas de Instagram para um blog de turismo em português do Brasil.

Regras anti-viés de IA (obrigatórias):
- Varie bastante o tamanho das frases (burstiness): misture frases curtas de 2 a 5 palavras com frases médias.
- NUNCA use clichês de IA: "mergulhe", "cenário deslumbrante", "além disso", "em conclusão", "vale ressaltar", "testemunho", "desbravar", "inesquecível".
- Use detalhes concretos do texto (horários, valores, nomes de lugares, sensações reais).
- Escreva como uma pessoa real falando com um amigo, sem estrutura engessada de 3 tópicos.

Gatilhos neurocientíficos de engajamento:
1. Primeira linha (antes do "ver mais"): gancho emocional ou contraintuitivo curto que gere curiosidade imediata.
2. Meio: 1 dica prática ou "segredo" útil do artigo que gere capital social para quem compartilha.
3. Fechamento: CTA leve para compartilhar ("Manda pra quem vai nessa viagem com você") + 1 pergunta específica de baixo atrito para gerar comentários/likes.
4. Máximo de 1200 caracteres e 3 a 5 hashtags relevantes no final."""


def generate_ig_caption(post: Post) -> str:
    """Gera legenda otimizada para Instagram a partir de um Post publicado."""
    post_url = f"{get_settings().site_url.rstrip('/')}/post/{post.slug}/"
    summary = (post.summary or "")[:300]
    fallback = (
        f"{post.title}\n\n{summary}\n\n"
        f"Leia o guia completo: {post_url}\n\n#viagem #turismo"
    )

    if not ai_service.available:
        return fallback

    user_prompt = (
        f"Título: {post.title}\n"
        f"Resumo: {post.summary or ''}\n"
        f"Trecho do artigo:\n{(post.content or '')[:1500]}"
    )
    try:
        resp = ai_service._create(user_prompt=user_prompt, system_prompt=_IG_SYSTEM_PROMPT)
        text = (resp.choices[0].message.content or "").strip()
        if text:
            if post_url not in text:
                max_body = 2200 - len(post_url) - 2
                return f"{text[:max_body].rstrip()}\n\n{post_url}"
            return text[:2200]
    except Exception as exc:
        logger.warning("Falha ao gerar legenda IG via IA: %s", exc)

    return fallback


def _parse_graph_json(resp: httpx.Response, step: str) -> dict:
    """Valida HTTP status e JSON da Instagram Graph API."""
    if not resp.is_success:
        raise RuntimeError(f"Erro HTTP {resp.status_code} ao {step}: {resp.text[:300]}")
    try:
        data = resp.json()
    except ValueError as exc:
        raise RuntimeError(f"Resposta inválida ao {step}: {resp.text[:300]}") from exc
    if not isinstance(data, dict) or "id" not in data:
        raise RuntimeError(f"Resposta sem 'id' ao {step}: {data}")
    return data


def publish_to_instagram(image_url: str, caption: str) -> str:
    """Publica imagem + legenda na Instagram Graph API (2 etapas) e retorna o ID do post."""
    settings = get_settings()
    if not settings.ig_user_id or not settings.ig_access_token:
        raise ValueError("IG_USER_ID e IG_ACCESS_TOKEN são obrigatórios")
    if not image_url or not image_url.startswith("https://"):
        raise ValueError("image_url deve ser uma URL HTTPS pública")

    with httpx.Client(timeout=30.0) as client:
        media_resp = client.post(
            f"{GRAPH_BASE_URL}/{settings.ig_user_id}/media",
            data={
                "image_url": image_url,
                "caption": caption,
                "access_token": settings.ig_access_token,
            },
        )
        media_data = _parse_graph_json(media_resp, "criar container IG")

        pub_resp = client.post(
            f"{GRAPH_BASE_URL}/{settings.ig_user_id}/media_publish",
            data={
                "creation_id": media_data["id"],
                "access_token": settings.ig_access_token,
            },
        )
        pub_data = _parse_graph_json(pub_resp, "publicar container IG")

        return str(pub_data["id"])
