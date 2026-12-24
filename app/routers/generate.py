import json
import logging
import re
import unicodedata
from datetime import datetime, timedelta

from fastapi import APIRouter, Depends, HTTPException, Query, status
from sqlalchemy import select
from sqlalchemy.orm import Session, load_only

from app import crud, models, schemas
from app.config import get_settings
from app.database import get_db
from app.routers.deps import require_admin
from app.services.ai import (
    ai_service,
    get_reflexion_rules,
    is_fallback_content,
    record_reflexion_feedback,
)
from app.services.destinations import (
    mark_topic_generated,
    pick_next_topic,
    seed_topic_queue,
)
from app.services.images import add_attribution, image_urls, insert_images
from app.services.memory import memory
from app.services.trends import SEED_TOPICS as FALLBACK_TOPICS, trends
from app.timeutil import utcnow

logger = logging.getLogger(__name__)

router = APIRouter(prefix="/generate", tags=["generate"])

CANNIBALIZATION_STOPWORDS = {
    "para", "como", "onde", "qual", "fazer", "melhor", "dias", "roteiro",
    "dicas", "viagem", "guia", "tudo", "sobre", "visitar", "completo", "quando",
}


def _normalize_tokens(text: str) -> set[str]:
    """Extrai conjunto de tokens significativos para cálculo de sobreposição."""
    if not text:
        return set()
    cleaned = unicodedata.normalize("NFKD", text).encode("ascii", "ignore").decode("ascii").lower()
    words = set(re.findall(r"\b[a-z]{3,}\b", cleaned))
    return words - CANNIBALIZATION_STOPWORDS


def find_cannibalizing_post(db: Session, topic: str, threshold: float = 0.60) -> models.Post | None:
    """Detecta se um tema canibaliza palavras-chave de post já existente (>= 60% sobreposição)."""
    topic_tokens = _normalize_tokens(topic)
    if len(topic_tokens) < 2:
        return None

    posts = db.scalars(
        select(models.Post)
        .options(load_only(models.Post.id, models.Post.title, models.Post.slug))
        .where(models.Post.status.in_(["published", "scheduled", "draft"]))
    ).all()
    for post in posts:
        post_tokens = _normalize_tokens(post.title) | _normalize_tokens(post.slug.replace("-", " "))
        if len(post_tokens) < 2:
            continue
        common = topic_tokens & post_tokens
        overlap = len(common) / len(topic_tokens)
        if overlap >= threshold and len(common) >= 2:
            return post
    return None


def _to_post(
    db: Session,
    topic: str,
    category_name: str | None,
    scheduled_at: datetime | None,
    provider: str = "auto",
    travel_meta_override: dict | None = None,
) -> models.Post:
    category: models.Category | None = None
    if category_name:
        category = crud.get_or_create_category(db, category_name)

    rules = get_reflexion_rules(db)
    gen_kwargs = {
        "topic": topic,
        "category": category.name if category else "geral",
        "provider": provider,
    }
    if rules:
        gen_kwargs["reflexion_rules"] = rules
    data = ai_service.generate_travel_post(**gen_kwargs)

    # Loop Reflexion: avalia o artigo e guarda até 5 regras curtas de melhoria
    review = ai_service.review_post_quality(data.get("title", topic), data.get("content", ""))
    if review.get("issues"):
        record_reflexion_feedback(db, review["issues"])

    # Nunca publica automaticamente se o texto caiu no fallback genérico
    final_status = "scheduled" if scheduled_at else "draft"
    if is_fallback_content(data.get("content", "")):
        final_status = "draft"
        scheduled_at = None

    urls = image_urls(topic, tags=data.get("tags"))
    content, cover = insert_images(data["content"], urls, title=data["title"])
    content = add_attribution(content, urls)
    smeta = data.get("structured_meta") if isinstance(data.get("structured_meta"), dict) else {}
    tmeta_payload = dict(travel_meta_override or {})
    post = crud.create_post(
        db,
        schemas.PostCreate(
            title=data["title"],
            summary=data["summary"],
            content=content,
            status=final_status,
            scheduled_at=scheduled_at,
            keywords=data["keywords"],
            tags=data["tags"],
            kit_recommendations=data.get("kit_recommendations", []),
            travel_meta=schemas.TravelMeta(**{
                k: v for k, v in tmeta_payload.items() if k in schemas.TravelMeta.model_fields
            }),
            structured_meta=schemas.StructuredMeta(**{
                k: v for k, v in smeta.items() if k in schemas.StructuredMeta.model_fields
            }),
            meta_title=data["meta_title"] or data["title"],
            meta_description=data["meta_description"] or data["summary"][:155],
            category_id=category.id if category else None,
        ),
    )
    post.cover_image = cover or None
    post.image_prompt = data.get("image_prompt") or None
    post.is_ai_generated = True
    db.commit()
    db.refresh(post)

    memory.remember(topic, data.get("facts", {}), post.title, post.slug, category_name)
    return post



def _registrar_geracao(db: Session, ok: bool, detalhe: str) -> None:
    """Guarda o resultado da última geração para o /health/blog mostrar."""
    valor = json.dumps(
        {"ok": ok, "em": utcnow().isoformat(), "detalhe": detalhe[:300]},
        ensure_ascii=False,
    )
    registro = db.get(models.AppSetting, "last_generation")
    if registro is None:
        db.add(models.AppSetting(key="last_generation", value=valor))
    else:
        registro.value = valor
    db.commit()

@router.post("/post", response_model=schemas.GenerateResponse, status_code=status.HTTP_201_CREATED)
def generate_post(
    request: schemas.GenerateRequest,
    provider: str = Query("auto", pattern="^(auto|primary|fallback)$"),
    force: bool = Query(False, description="Forçar geração mesmo se houver risco de canibalização"),
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    if not ai_service.available:
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail="Geração de conteúdo não configurada. Defina AI_API_KEY e AI_MODEL no ambiente.",
        )
    if provider == "fallback" and not ai_service.fallback_available:
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail="Provedor reserva (Groq) não configurado no ambiente.",
        )

    if not force:
        cannibal = find_cannibalizing_post(db, request.topic, threshold=0.60)
        if cannibal:
            raise HTTPException(
                status_code=status.HTTP_409_CONFLICT,
                detail=f"Possível canibalização de palavras-chave com o post existente '{cannibal.title}'. Use force=true para prosseguir.",
            )

    category_name = None
    if request.category_id:
        category = db.get(models.Category, request.category_id)
        if not category:
            raise HTTPException(status_code=status.HTTP_404_NOT_FOUND, detail="Categoria não encontrada")
        category_name = category.name

    try:
        post = _to_post(db, request.topic, category_name, request.scheduled_at, provider)
    except Exception as exc:
        logger.warning("Falha ao gerar conteúdo: %s", exc)
        raise HTTPException(
            status_code=status.HTTP_502_BAD_GATEWAY,
            detail="Falha ao gerar conteúdo. Tente novamente mais tarde.",
        )

    return schemas.GenerateResponse(
        post=schemas.PostRead.model_validate(post),
        message="Artigo gerado. Revise antes de publicar.",
    )


def _topics_of_the_day() -> list[str]:
    """Temas do dia: fila configurada (DAILY_TOPICS) ou tendências → evergreen."""
    settings = get_settings()

    queued = memory.queue_topics()
    if queued:
        return queued

    candidates = trends.daily_candidates()
    evergreen = ai_service.to_evergreen_topics(
        candidates, count=settings.max_posts_per_day + 3
    )
    fresh = [t for t in evergreen if memory._key(t) not in set(memory.data["topics"])]
    return fresh or evergreen or FALLBACK_TOPICS


@router.get("/topics", response_model=list[str])
def topics_preview(_: None = Depends(require_admin)):
    """Mostra os temas que seriam gerados hoje (não gera nada)."""
    return _topics_of_the_day()


@router.post("/hourly", response_model=schemas.PostRead | dict)
def generate_hourly(
    publish: bool = True,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Gera 1 post único a partir da fila global de destinos (rotação por região)."""
    if not ai_service.available:
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail="Geração de conteúdo não configurada.",
        )

    item = pick_next_topic(db, cannibal_check=find_cannibalizing_post)
    if item is None:
        seed_topic_queue(db)
        item = pick_next_topic(db, cannibal_check=find_cannibalizing_post)
    if item is None:
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail="Fila de temas vazia: nenhum tema pendente para gerar.",
        )

    try:
        tmeta = {
            "is_international": item.is_international,
            "iata_code": item.iata_code or "",
        }
        post = _to_post(
            db,
            item.topic,
            None,
            scheduled_at=None,
            travel_meta_override=tmeta,
        )
        if is_fallback_content(post.content or ""):
            # Tema continua pendente para tentar de novo na próxima janela.
            raise HTTPException(
                status_code=status.HTTP_502_BAD_GATEWAY,
                detail="IA caiu no conteúdo genérico (fallback); tema mantido na fila.",
            )
        if publish:
            post = crud.publish_post(db, post.id) or post
        mark_topic_generated(db, item.id, post.id)
        _registrar_geracao(db, True, f"post publicado: {post.slug}")
        return schemas.PostRead.model_validate(post)
    except HTTPException as exc:
        _registrar_geracao(db, False, str(exc.detail))
        raise
    except Exception as exc:
        # Falha transitória (ex.: 429 da IA) não pode aposentar o tema:
        # ele fica pendente e a próxima janela tenta de novo.
        _registrar_geracao(db, False, f"{item.topic}: {exc}")
        logger.warning("Falha na geração horária para '%s': %s", item.topic, exc)
        raise HTTPException(
            status_code=status.HTTP_502_BAD_GATEWAY,
            detail="Falha ao gerar artigo horário.",
        )


@router.post("/daily", response_model=list[schemas.PostRead])
def generate_daily(
    count: int | None = None,
    publish: bool = False,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Gera artigos diários para temas ainda não cobertos e agenda a publicação.

    Temas: preferencialmente a fila DAILY_TOPICS; senão, Google Trends do dia
    transformado em tópicos evergreen (atemporais).
    """
    if not ai_service.available:
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail="Geração de conteúdo não configurada.",
        )

    settings = get_settings()
    topics = _topics_of_the_day()
    limit = min(count or settings.max_posts_per_day, settings.max_posts_per_day)
    posts: list[models.Post] = []
    now = utcnow()

    valid_topics: list[str] = []
    for candidate in topics:
        cannibal = find_cannibalizing_post(db, candidate.strip(), threshold=0.60)
        if cannibal:
            logger.info("Tópico '%s' ignorado por risco de canibalização com '%s'", candidate, cannibal.title)
            continue
        valid_topics.append(candidate.strip())
        if len(valid_topics) >= limit:
            break

    selected_topics = valid_topics

    for i, topic in enumerate(selected_topics):
        scheduled_at = now + timedelta(hours=24 + i * 6) if publish else None
        try:
            posts.append(_to_post(db, topic, None, scheduled_at))
        except Exception as exc:
            logger.warning("Falha ao gerar post para '%s': %s", topic, exc)
            continue

    return [schemas.PostRead.model_validate(p) for p in posts]