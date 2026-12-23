import re
import logging

from fastapi import APIRouter, Depends, HTTPException, Query, Response, status
from fastapi.security import HTTPAuthorizationCredentials
from sqlalchemy import select
from sqlalchemy.orm import Session

from app import crud, models, schemas
from app.config import get_settings
from app.database import get_db
from app.routers.deps import is_admin, require_admin, security
from app.services.ai import ai_service
from app.services.images import add_attribution, image_urls, insert_images
from app.services.validator import _parse_tags, run_self_audit

logger = logging.getLogger(__name__)

router = APIRouter(prefix="/posts", tags=["posts"])


def _image_keyword(post: models.Post) -> str:
    """Descobre o destino para busca de imagens priorizando tags e título."""
    from app.services.images import _extract_clean_keyword
    return _extract_clean_keyword(post.title or "", _parse_tags(post.tags))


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
    credentials: HTTPAuthorizationCredentials | None = Depends(security),
):
    if not is_admin(credentials):
        if status_f is not None and status_f != "published":
            raise HTTPException(
                status_code=status.HTTP_401_UNAUTHORIZED,
                detail="Autenticação necessária para listar posts não publicados",
            )
        status_f = "published"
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
def get_post(
    slug_or_id: str,
    response: Response,
    db: Session = Depends(get_db),
    credentials: HTTPAuthorizationCredentials | None = Depends(security),
):
    is_redirect = False
    if slug_or_id.isdigit():
        post = crud.get_post(db, int(slug_or_id))
    else:
        post, is_redirect = crud.get_post_by_slug_or_redirect(db, slug_or_id)
    if not post or (post.status != "published" and not is_admin(credentials)):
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
            urls = image_urls(topic, tags=_parse_tags(post.tags))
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
    urls = image_urls(topic, tags=_parse_tags(post.tags))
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