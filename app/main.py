import logging
import time
from contextlib import asynccontextmanager

from fastapi import FastAPI, HTTPException, status
from fastapi.middleware.cors import CORSMiddleware

from app import models
from app.config import get_settings
from app.database import Base, SessionLocal, engine, migrate, get_db
from sqlalchemy import func, select, text
from app.routers import categories, generate, posts
from app import scheduler as scheduler_module

logging.basicConfig(level=logging.INFO)

settings = get_settings()

_scheduler = None


@asynccontextmanager
async def lifespan(app: FastAPI):
    global _scheduler
    Base.metadata.create_all(bind=engine)
    migrate()
    if settings.environment == "production":
        _scheduler = scheduler_module.start()
    try:
        yield
    finally:
        if _scheduler:
            scheduler_module.stop(_scheduler)
        engine.dispose()


app = FastAPI(
    title="Blog Turismo",
    description="Backend do blog de turismo com geração automática de conteúdo.",
    version="0.1.0",
    lifespan=lifespan,
)

app.add_middleware(
    CORSMiddleware,
    allow_origins=[o.strip() for o in settings.cors_origins.split(",") if o.strip()],
    allow_credentials=True,
    allow_methods=["*"],
    allow_headers=["*"],
)

app.include_router(posts.router)
app.include_router(categories.router)
app.include_router(generate.router)


@app.api_route("/", methods=["GET", "HEAD"])
def root():
    return {
        "app": "Blog Turismo",
        "docs": "/docs",
        "health": "/health",
        "environment": settings.environment,
    }


@app.api_route("/health", methods=["GET", "HEAD"])
def health():
    return {"status": "ok"}


@app.api_route("/health/ready", methods=["GET", "HEAD"])
def health_ready():
    start = time.perf_counter()
    try:
        with engine.connect() as conn:
            conn.execute(text("SELECT 1"))
        latency_ms = round((time.perf_counter() - start) * 1000, 2)
        return {
            "status": "ready",
            "database": "connected",
            "latency_ms": latency_ms,
            "version": app.version,
        }
    except Exception as exc:
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail=f"Database unreachable: {exc}",
        )

@app.get("/health/blog")
def health_blog():
    """Diagnóstico público e simples do blog: uma URL para ver o que está errado.

    Sem segredos: só contagens, último post, fila de temas e o resultado da
    última tentativa de geração. `problemas` vem em português direto.
    """
    from app.services.ai import ai_service

    problemas: list[str] = []
    with SessionLocal() as db:
        posts = dict(
            db.execute(
                select(models.Post.status, func.count()).group_by(models.Post.status)
            ).all()
        )
        fila = dict(
            db.execute(
                select(models.TopicQueue.status, func.count()).group_by(
                    models.TopicQueue.status
                )
            ).all()
        )
        ultimo = db.scalars(
            select(models.Post)
            .where(models.Post.status == "published")
            .order_by(models.Post.published_at.desc())
            .limit(1)
        ).first()
        registro = db.get(models.AppSetting, "last_generation")
        ultima_geracao = registro.value if registro else None

    if not ai_service.available:
        problemas.append("IA principal não configurada (AI_API_KEY/AI_MODEL)")
    if fila.get("pending", 0) == 0:
        problemas.append("Fila de temas sem nenhum tema pendente")
    if posts.get("draft", 0) > 3:
        problemas.append(f"{posts['draft']} rascunhos acumulados sem publicar")
    if ultimo and ultimo.published_at:
        from datetime import timedelta

        from app.timeutil import utcnow

        if utcnow() - ultimo.published_at > timedelta(hours=30):
            problemas.append(
                f"Sem post novo há mais de 30h (último: {ultimo.published_at.isoformat()})"
            )
    if ultima_geracao and '"ok": false' in ultima_geracao:
        problemas.append(f"Última geração falhou: {ultima_geracao}")

    return {
        "status": "problema" if problemas else "ok",
        "problemas": problemas,
        "posts": posts,
        "fila_temas": fila,
        "ultimo_post": (
            {"slug": ultimo.slug, "published_at": ultimo.published_at.isoformat()}
            if ultimo and ultimo.published_at
            else None
        ),
        "ultima_geracao": ultima_geracao,
        "ia_configurada": bool(ai_service.available),
        "ia_reserva_configurada": bool(ai_service.fallback_available),
    }
