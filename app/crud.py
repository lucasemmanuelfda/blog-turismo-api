import json
import re
import unicodedata
from datetime import datetime, timedelta
from typing import Sequence

from sqlalchemy import delete, or_, select, update
from sqlalchemy.orm import Session, load_only, selectinload
from sqlalchemy.orm.attributes import set_committed_value

from app import models, schemas
from app.services import serialize_list, unique_slug
from app.timeutil import utcnow


# ---------- Categorias ----------

def get_or_create_category(db: Session, name: str, description: str | None = None) -> models.Category:
    cat = db.scalar(select(models.Category).where(models.Category.name == name))
    if cat:
        return cat
    slug = unique_slug(name, _all_category_slugs(db))
    cat = models.Category(name=name, slug=slug, description=description)
    db.add(cat)
    db.commit()
    db.refresh(cat)
    return cat


def _all_category_slugs(db: Session) -> list[str]:
    return list(db.scalars(select(models.Category.slug)).all())


def list_categories(db: Session) -> Sequence[models.Category]:
    return db.scalars(select(models.Category).order_by(models.Category.name)).all()


# ---------- Posts ----------
def _dedupe_tags(tags: list[str]) -> list[str]:
    seen = set()
    out = []
    for t in tags:
        clean = (t or "").strip()
        if not clean:
            continue
        lower = clean.lower()
        if lower not in seen:
            seen.add(lower)
            out.append(clean)
    return out


def _all_post_slugs(db: Session) -> list[str]:
    return list(db.scalars(select(models.Post.slug)).all())


def _parse_json_str_list(raw: str | None) -> list[str]:
    if not raw:
        return []
    try:
        parsed = json.loads(raw)
        if isinstance(parsed, list):
            return [str(x).strip() for x in parsed if str(x).strip()]
    except (ValueError, TypeError):
        pass
    return [t.strip() for t in str(raw).split(",") if t.strip()]


def _post_state(post: models.Post) -> str:
    raw = getattr(post, "structured_meta", None)
    if not raw:
        return ""
    try:
        data = json.loads(raw) if isinstance(raw, str) else raw
        return str((data or {}).get("state") or "").strip().lower()
    except (ValueError, TypeError, AttributeError):
        return ""


def _post_words(post: models.Post) -> set[str]:
    source = " ".join([
        post.title or "",
        *_parse_json_str_list(post.keywords),
        *_parse_json_str_list(post.tags),
        _post_state(post),
    ])
    return {w for w in re.findall(r"[a-z0-9\u00e0-\u00ff]+", source.lower()) if len(w) > 2}


def _related_score(a: models.Post, b: models.Post) -> int:
    """Quão correlacionados dois posts são: categoria + mesmo estado/país (silo) + palavras."""
    score = 10 if (a.category_id and a.category_id == b.category_id) else 0
    sa, sb = _post_state(a), _post_state(b)
    if sa and sb and sa == sb:
        score += 8
    score += len(_post_words(a) & _post_words(b))
    return score


def find_related_post(
    db: Session, post: models.Post, candidates: Sequence[models.Post] | None = None
) -> models.Post | None:
    """Melhor post de tema correlacionado (publicado > rascunho, sem espelho)."""
    if candidates is None:
        candidates = list(
            db.scalars(
                select(models.Post)
                .where(models.Post.id != post.id)
                .order_by(models.Post.id.desc())
                .limit(50)
            )
        )
    else:
        candidates = [c for c in candidates if c.id != post.id]
    if not candidates:
        return None
    post_words = _post_words(post)

    def key(c: models.Post):
        score = _related_score(post, c)
        mirror = 1 if c.related_post_id == post.id else 0
        unpublished = 0 if c.status == "published" else 1
        return (-score, unpublished, mirror, c.id)

    for c in sorted(candidates, key=key):
        if _related_score(post, c) > 0:
            return c
    return None


def backfill_related_posts(db: Session) -> int:
    """Aponta posts já criados e novos para o blog correlacionado em 1 query (O(n) em SQL)."""
    posts = list(
        db.scalars(
            select(models.Post)
            .options(
                load_only(
                    models.Post.id,
                    models.Post.title,
                    models.Post.keywords,
                    models.Post.tags,
                    models.Post.structured_meta,
                    models.Post.category_id,
                    models.Post.status,
                    models.Post.related_post_id,
                )
            )
            .order_by(models.Post.id)
        ).all()
    )
    if len(posts) < 2:
        return 0
    recent_pool = list(reversed(posts))
    words_map = {p.id: _post_words(p) for p in posts}
    states_map = {p.id: _post_state(p) for p in posts}
    changed = 0
    for post in posts:
        p_words = words_map[post.id]
        p_state = states_map[post.id]
        best: models.Post | None = None
        best_key = None
        for c in recent_pool:
            if c.id == post.id:
                continue
            score = (
                (10 if (post.category_id and post.category_id == c.category_id) else 0)
                + (8 if (p_state and p_state == states_map[c.id]) else 0)
                + len(p_words & words_map[c.id])
            )
            if score <= 0:
                continue
            k = (-score, 0 if c.status == "published" else 1, 1 if c.related_post_id == post.id else 0, c.id)
            if best_key is None or k < best_key:
                best_key = k
                best = c
        if best and post.related_post_id != best.id:
            post.related_post_id = best.id
            changed += 1
    db.commit()
    return changed


def create_post(db: Session, data: schemas.PostCreate) -> models.Post:
    target_slug = unique_slug(data.title, _all_post_slugs(db))
    db.execute(delete(models.PostRedirect).where(models.PostRedirect.old_slug == target_slug))
    post = models.Post(
        title=data.title,
        slug=target_slug,
        summary=data.summary,
        content=data.content,
        cover_image=data.cover_image,
        status=data.status,
        scheduled_at=data.scheduled_at,
        keywords=serialize_list(data.keywords),
        tags=serialize_list(_dedupe_tags(data.tags)),
        kit_recommendations=serialize_list([k.model_dump() for k in data.kit_recommendations]),
        travel_meta=json.dumps(data.travel_meta.model_dump(), ensure_ascii=False),
        structured_meta=json.dumps(data.structured_meta.model_dump(), ensure_ascii=False),
        meta_title=data.meta_title or data.title,
        meta_description=data.meta_description,
        category_id=data.category_id,
        related_post_id=data.related_post_id,
    )
    if not post.related_post_id:
        target = find_related_post(db, post)
        if target and target.id != post.id:
            post.related_post_id = target.id
    elif post.related_post_id == post.id:
        post.related_post_id = None
    if data.status == "published" and not post.published_at:
        post.published_at = utcnow()
    db.add(post)
    db.commit()
    db.refresh(post)
    return post


def _norm_tag(tag: str) -> str:
    cleaned = unicodedata.normalize("NFKD", tag or "").encode("ascii", "ignore").decode("ascii")
    cleaned = re.sub(r"[-_]+", " ", cleaned.lower())
    return re.sub(r"\s+", " ", cleaned).strip()


def _post_has_tag(post: models.Post, target_norm: str) -> bool:
    if not target_norm or not post.tags:
        return False
    try:
        parsed = json.loads(post.tags)
        tags = parsed if isinstance(parsed, list) else []
    except (ValueError, TypeError):
        tags = [t.strip() for t in str(post.tags).split(",")]
    return any(_norm_tag(str(t)) == target_norm for t in tags)


def list_posts(
    db: Session,
    status: str | None = None,
    category: str | None = None,
    tag: str | None = None,
    q: str | None = None,
    compact: bool = False,
    limit: int = 20,
    offset: int = 0,
) -> Sequence[models.Post]:
    if status is not None and status not in ("draft", "scheduled", "published"):
        return []
    stmt = select(models.Post).options(
        selectinload(models.Post.category),
        selectinload(models.Post.related_post).load_only(
            models.Post.id,
            models.Post.title,
            models.Post.slug,
            models.Post.summary,
            models.Post.cover_image,
        ),
    )
    if compact:
        stmt = stmt.options(
            load_only(
                models.Post.id,
                models.Post.title,
                models.Post.slug,
                models.Post.summary,
                models.Post.cover_image,
                models.Post.image_prompt,
                models.Post.status,
                models.Post.scheduled_at,
                models.Post.published_at,
                models.Post.keywords,
                models.Post.tags,
                models.Post.kit_recommendations,
                models.Post.travel_meta,
                models.Post.structured_meta,
                models.Post.meta_title,
                models.Post.meta_description,
                models.Post.is_ai_generated,
                models.Post.created_at,
                models.Post.updated_at,
                models.Post.category_id,
                models.Post.related_post_id,
            )
        )
    if status:
        stmt = stmt.where(models.Post.status == status)
    if category:
        stmt = stmt.where(models.Post.category.has(models.Category.slug == category))
    if q and q.strip():
        term = f"%{q.strip()}%"
        stmt = stmt.where(
            or_(
                models.Post.title.ilike(term),
                models.Post.summary.ilike(term),
                models.Post.tags.ilike(term),
                models.Post.keywords.ilike(term),
            )
        )
    if status == "published":
        order = models.Post.published_at.desc().nulls_last()
    elif status == "scheduled":
        order = models.Post.scheduled_at.asc().nulls_last()
    else:
        order = models.Post.created_at.desc()
    ordered_stmt = stmt.order_by(order, models.Post.id.desc())
    if tag:
        target_norm = _norm_tag(tag)
        all_rows = db.scalars(ordered_stmt).all()
        rows = [p for p in all_rows if _post_has_tag(p, target_norm)][offset : offset + limit]
    else:
        rows = list(db.scalars(ordered_stmt.limit(limit).offset(offset)).all())
    if compact:
        for p in rows:
            set_committed_value(p, "content", "")
    return rows


def get_post(db: Session, post_id: int) -> models.Post | None:
    stmt = (
        select(models.Post)
        .options(selectinload(models.Post.category), selectinload(models.Post.related_post))
        .where(models.Post.id == post_id)
    )
    return db.scalar(stmt)


def get_post_by_slug(db: Session, slug: str) -> models.Post | None:
    stmt = (
        select(models.Post)
        .options(selectinload(models.Post.category), selectinload(models.Post.related_post))
        .where(models.Post.slug == slug)
    )
    return db.scalar(stmt)


def get_post_by_slug_or_redirect(db: Session, slug: str) -> tuple[models.Post | None, bool]:
    post = get_post_by_slug(db, slug)
    if post:
        return post, False
    redirect_stmt = select(models.PostRedirect).where(models.PostRedirect.old_slug == slug)
    redir = db.scalar(redirect_stmt)
    if redir:
        post = get_post(db, redir.post_id)
        if post:
            return post, True
    return None, False


def publish_post(db: Session, post_id: int) -> models.Post | None:
    post = db.get(models.Post, post_id)
    if post:
        post.status = "published"
        if not post.published_at:
            post.published_at = utcnow()
        db.commit()
        db.refresh(post)
    return post


def publish_due_posts(db: Session, now: datetime | None = None) -> int:
    """Publica todos os posts agendados cuja data já passou."""
    now = now or utcnow()
    result = db.execute(
        update(models.Post)
        .where(
            models.Post.status == "scheduled",
            models.Post.scheduled_at <= now,
        )
        .values(status="published", published_at=now)
    )
    db.commit()
    return result.rowcount or 0


def update_post(db: Session, post_id: int, data: schemas.PostUpdate) -> models.Post | None:
    post = db.get(models.Post, post_id)
    if not post:
        return None

    old_slug = post.slug
    new_slug = getattr(data, "slug", None)
    if new_slug and new_slug != old_slug and post.published_at is not None:
        # Remova qualquer redirect antigo que aponte para new_slug para evitar loop / auto-redirect
        db.execute(delete(models.PostRedirect).where(models.PostRedirect.old_slug == new_slug))
        existing_redir = db.scalar(select(models.PostRedirect).where(models.PostRedirect.old_slug == old_slug))
        if existing_redir:
            existing_redir.post_id = post.id
        else:
            db.add(models.PostRedirect(old_slug=old_slug, post_id=post.id))

    for field, value in data.model_dump(exclude_unset=True).items():
        if not hasattr(post, field):
            continue
        if field == "tags":
            value = serialize_list(_dedupe_tags(value or []))
        elif field in ("keywords", "kit_recommendations"):
            value = serialize_list(value or [])
        elif field in ("travel_meta", "structured_meta"):
            payload = value.model_dump() if hasattr(value, "model_dump") else (value or {})
            value = json.dumps(payload, ensure_ascii=False)
        elif field == "related_post_id" and value == post.id:
            value = None
        setattr(post, field, value)

    if post.status == "published" and not post.published_at:
        post.published_at = utcnow()
    db.commit()
    db.refresh(post)
    return post


def delete_post(db: Session, post_id: int) -> bool:
    post = db.get(models.Post, post_id)
    if post:
        # Desvincula posts que tinham este como post relacionado para evitar violação de FK
        db.execute(
            update(models.Post)
            .where(models.Post.related_post_id == post_id)
            .values(related_post_id=None)
        )
        db.execute(delete(models.PostRedirect).where(models.PostRedirect.post_id == post_id))
        db.delete(post)
        db.commit()
        return True
    return False


def generate_slug(db: Session, title: str) -> str:
    return unique_slug(title, _all_post_slugs(db))


def cleanup_stale_drafts(db: Session, older_than_days: int = 30) -> int:
    """Remove rascunhos com data de criação anterior ao período estipulado."""
    cutoff = utcnow() - timedelta(days=older_than_days)
    query = (
        select(models.Post)
        .where(models.Post.status == "draft")
        .where(models.Post.created_at < cutoff)
    )
    drafts = list(db.scalars(query).all())
    count = 0
    for draft in drafts:
        if delete_post(db, draft.id):
            count += 1
    return count


def cleanup_orphaned_redirects(db: Session) -> int:
    """Remove redirecionamentos cujo post de destino não existe mais."""
    subq = select(models.Post.id)
    stmt = delete(models.PostRedirect).where(~models.PostRedirect.post_id.in_(subq))
    result = db.execute(stmt)
    db.commit()
    return result.rowcount or 0


def subscribe_newsletter(db: Session, email: str, source_slug: str = "") -> models.NewsletterSubscriber:
    """Registra ou mantém inscrito na newsletter com consentimento LGPD."""
    clean_email = (email or "").strip().lower()
    existing = db.scalar(
        select(models.NewsletterSubscriber).where(models.NewsletterSubscriber.email == clean_email)
    )
    if existing:
        if source_slug and not existing.source_slug:
            existing.source_slug = source_slug[:240]
            db.commit()
            db.refresh(existing)
        return existing
    sub = models.NewsletterSubscriber(
        email=clean_email,
        consent_lgpd=True,
        source_slug=(source_slug or "")[:240],
    )
    db.add(sub)
    db.commit()
    db.refresh(sub)
    return sub