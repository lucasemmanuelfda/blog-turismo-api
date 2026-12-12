import re
import logging

from fastapi import APIRouter, Depends, HTTPException, Query, Response, status
from sqlalchemy import select
from sqlalchemy.orm import Session

from app import crud, models, schemas
from app.config import get_settings
from app.database import get_db
from app.routers.deps import require_admin
from app.services.ai import ai_service
from app.services.images import add_attribution, image_urls, insert_images
from app.services.instagram import generate_ig_caption, publish_to_instagram
from app.services.validator import run_self_audit
from app.timeutil import utcnow

import httpx

logger = logging.getLogger(__name__)

router = APIRouter(prefix="/posts", tags=["posts"])


def _image_keyword(post: models.Post) -> str:
    """Descobre o destino para busca de imagens priorizando tags e título."""
    from app.services.images import _extract_clean_keyword
    return _extract_clean_keyword(post.title or "", post.tags or [])


@router.get("", response_model=list[schemas.PostRead])
def list_posts(
    status_f: str | None = Query(default=None, alias="status", pattern="^(draft|scheduled|published)$"),
    category: str | None = None,
    tag: str | None = None,
    q: str | None = None,
    compact: bool = False,
    limit: int = Query(default=20, ge=1, le=200),
    offset: int = Query(default=0, ge=0),
    db: Session = Depends(get_db),
):
    return crud.list_posts(
        db, status=status_f, category=category, tag=tag, q=q, compact=compact, limit=limit, offset=offset
    )


@router.post("/publish-due", response_model=dict)
def publish_due(
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Publica todos os posts agendados cuja data já expirou."""
    count = crud.publish_due_posts(db)
    return {"published": count}


def _publish_post_to_ig(post: models.Post, db: Session) -> dict:
    caption = generate_ig_caption(post)
    try:
        ig_id = publish_to_instagram(post.cover_image, caption)
    except (RuntimeError, ValueError, httpx.HTTPError) as exc:
        raise HTTPException(status_code=502, detail=f"Falha ao publicar no Instagram: {exc}") from exc

    post.ig_post_id = ig_id
    post.ig_published_at = utcnow()
    db.commit()
    return {"status": "published", "post_id": post.id, "ig_post_id": ig_id}


@router.post("/publish-instagram", response_model=dict)
def publish_instagram(
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Publica no Instagram o post publicado mais recente ainda não enviado."""
    settings = get_settings()
    if not settings.ig_user_id or not settings.ig_access_token:
        return {"status": "skipped", "reason": "instagram_not_configured"}

    post = (
        db.query(models.Post)
        .filter(
            models.Post.status == "published",
            models.Post.ig_post_id.is_(None),
            models.Post.cover_image.like("https://%"),
        )
        .order_by(models.Post.published_at.desc())
        .first()
    )
    if not post or not post.cover_image:
        return {"status": "skipped", "reason": "no_eligible_post"}

    return _publish_post_to_ig(post, db)


@router.post("/{post_id}/publish-instagram", response_model=dict)
def publish_post_instagram(
    post_id: int,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Publica no Instagram um post publicado específico."""
    post = crud.get_post(db, post_id)
    if not post:
        raise HTTPException(status_code=status.HTTP_404_NOT_FOUND, detail="Post não encontrado")
    if post.status != "published" or not post.cover_image or not post.cover_image.startswith("https://"):
        raise HTTPException(
            status_code=status.HTTP_400_BAD_REQUEST,
            detail="Post precisa estar publicado e ter cover_image HTTPS",
        )
    settings = get_settings()
    if not settings.ig_user_id or not settings.ig_access_token:
        return {"status": "skipped", "reason": "instagram_not_configured"}

    return _publish_post_to_ig(post, db)


@router.post("/relink", response_model=dict)
def relink_posts(
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Recalcula aponte para o blog relacionado em todos os posts já criados."""
    return {"related": crud.backfill_related_posts(db)}


@router.post("/cleanup", response_model=dict)
def cleanup_posts(
    days: int = Query(default=30, ge=1, le=365),
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Remove rascunhos obsoletos e redirecionamentos órfãos."""
    stale_drafts = crud.cleanup_stale_drafts(db, older_than_days=days)
    orphaned_redirects = crud.cleanup_orphaned_redirects(db)
    return {"stale_drafts": stale_drafts, "orphaned_redirects": orphaned_redirects}


@router.post("/self-audit", response_model=dict)
def self_audit_posts(
    fix: bool = False,
    check_media: bool = False,
    limit: int = Query(default=200, ge=1, le=500),
    max_fixes: int = Query(default=20, ge=1, le=100),
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Audita posts publicados/agendados e aplica autocorreções seguras quando fix=true."""
    return run_self_audit(
        db, fix=fix, check_media=check_media, limit=limit, max_fixes=max_fixes
    )


@router.get("/{slug_or_id}", response_model=schemas.PostRead)
def get_post(slug_or_id: str, response: Response, db: Session = Depends(get_db)):
    is_redirect = False
    if slug_or_id.isdigit():
        post = crud.get_post(db, int(slug_or_id))
    else:
        post, is_redirect = crud.get_post_by_slug_or_redirect(db, slug_or_id)
    if not post:
        raise HTTPException(status_code=status.HTTP_404_NOT_FOUND, detail="Post não encontrado")
    if is_redirect:
        response.headers["X-Canonical-Slug"] = post.slug
    return post


@router.post("", response_model=schemas.PostRead, status_code=status.HTTP_201_CREATED)
def create_post(
    data: schemas.PostCreate,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    return crud.create_post(db, data)


@router.patch("/{post_id}", response_model=schemas.PostRead)
def update_post(
    post_id: int,
    data: schemas.PostUpdate,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    post = crud.update_post(db, post_id, data)
    if not post:
        raise HTTPException(status_code=status.HTTP_404_NOT_FOUND, detail="Post não encontrado")
    return post


@router.post("/{post_id}/publish", response_model=schemas.PostRead)
def publish_post(
    post_id: int,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    post = crud.publish_post(db, post_id)
    if not post:
        raise HTTPException(status_code=status.HTTP_404_NOT_FOUND, detail="Post não encontrado")
    return post


@router.post("/refresh-all-images", response_model=dict)
def refresh_all_images(
    limit: int = 200,
    offset: int = 0,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Atualiza as imagens e atribuição com hiperlink de todos os posts publicados."""
    query = (
        select(models.Post)
        .where(models.Post.status == "published")
        .order_by(models.Post.id.asc())
        .offset(offset)
        .limit(limit)
    )
    posts = db.scalars(query).all()
    updated = 0
    for post in posts:
        try:
            topic = _image_keyword(post)
            urls = image_urls(topic, tags=post.tags or [])
            if urls:
                content = re.sub(r"!\[[^\]]*\]\((?:https?:\/\/[^)\s]+)\)", "", post.content or "")
                content = "\n".join(line for line in content.split("\n") if line.strip())
                content, _ = insert_images(content, urls)
                content = add_attribution(content, urls)
                post.content = content
                post.cover_image = urls[0]
                db.commit()
                updated += 1
        except Exception as exc:
            db.rollback()
            logger.warning(f"Erro ao atualizar imagens do post {post.id}: {exc}")
    return {"total": len(posts), "updated": updated, "offset": offset, "limit": limit}


@router.post("/{post_id}/refresh-images", response_model=schemas.PostRead)
def refresh_images(
    post_id: int,
    keyword: str | None = None,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Substitui as imagens do post por fotos válidas (Wikimedia Commons) e ajusta o crédito."""
    post = db.get(models.Post, post_id)
    if not post:
        raise HTTPException(status_code=status.HTTP_404_NOT_FOUND, detail="Post não encontrado")

    topic = keyword or _image_keyword(post)
    urls = image_urls(topic, tags=post.tags or [])
    content = re.sub(r"!\[[^\]]*\]\((?:https?:\/\/[^)\s]+)\)", "", post.content or "")
    content = "\n".join(line for line in content.split("\n") if line.strip())
    content, _ = insert_images(content, urls)
    content = add_attribution(content, urls)
    post.content = content
    post.cover_image = urls[0] if urls else post.cover_image
    db.commit()
    db.refresh(post)
    return post


@router.post("/{post_id}/kit", response_model=schemas.PostRead)
def regenerate_kit(
    post_id: int,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    """Gera um kit personalizado para um post existente (sem reescrever o conteúdo)."""
    post = db.get(models.Post, post_id)
    if not post:
        raise HTTPException(status_code=status.HTTP_404_NOT_FOUND, detail="Post não encontrado")
    kit = ai_service.generate_kit(post.title)
    return crud.update_post(db, post_id, schemas.PostUpdate(kit_recommendations=kit))


@router.delete("/{post_id}", status_code=status.HTTP_204_NO_CONTENT)
def delete_post(
    post_id: int,
    db: Session = Depends(get_db),
    _: None = Depends(require_admin),
):
    if not crud.delete_post(db, post_id):
        raise HTTPException(status_code=status.HTTP_404_NOT_FOUND, detail="Post não encontrado")
    return None