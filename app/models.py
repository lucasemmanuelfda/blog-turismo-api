from datetime import datetime

from sqlalchemy import Boolean, DateTime, ForeignKey, Integer, String, Text
from sqlalchemy.orm import Mapped, mapped_column, relationship

from app.database import Base
from app.timeutil import utcnow


class AppSetting(Base):
    """Configurações persistidas em runtime (ex.: hash da senha do admin)."""

    __tablename__ = "app_settings"

    key: Mapped[str] = mapped_column(String(64), primary_key=True)
    value: Mapped[str] = mapped_column(Text, default="")


class Category(Base):
    __tablename__ = "categories"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    name: Mapped[str] = mapped_column(String(100), unique=True, index=True)
    slug: Mapped[str] = mapped_column(String(120), unique=True, index=True)
    description: Mapped[str | None] = mapped_column(Text, nullable=True)
    created_at: Mapped[datetime] = mapped_column(DateTime, default=utcnow)

    posts: Mapped[list["Post"]] = relationship(back_populates="category")


class Post(Base):
    __tablename__ = "posts"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    title: Mapped[str] = mapped_column(String(200))
    slug: Mapped[str] = mapped_column(String(240), unique=True, index=True)
    summary: Mapped[str] = mapped_column(Text, default="")
    content: Mapped[str] = mapped_column(Text, default="")
    cover_image: Mapped[str | None] = mapped_column(String(500), nullable=True)
    image_prompt: Mapped[str | None] = mapped_column(Text, nullable=True)

    # draft | scheduled | published
    status: Mapped[str] = mapped_column(String(20), default="draft", index=True)
    scheduled_at: Mapped[datetime | None] = mapped_column(DateTime, nullable=True, index=True)
    published_at: Mapped[datetime | None] = mapped_column(DateTime, nullable=True)

    keywords: Mapped[str] = mapped_column(Text, default="")  # JSON list
    tags: Mapped[str] = mapped_column(Text, default="")  # JSON list
    kit_recommendations: Mapped[str] = mapped_column(Text, default="[]")  # JSON list de {name, note, query}
    travel_meta: Mapped[str] = mapped_column(Text, default="{}")  # JSON TravelMeta (cobertura/IATA/afiliados)
    structured_meta: Mapped[str] = mapped_column(Text, default="{}")  # JSON StructuredMeta (destino/estado/roteiro)

    meta_title: Mapped[str] = mapped_column(String(200), default="")
    meta_description: Mapped[str] = mapped_column(Text, default="")

    is_ai_generated: Mapped[bool] = mapped_column(Boolean, default=False)
    created_at: Mapped[datetime] = mapped_column(DateTime, default=utcnow, index=True)
    updated_at: Mapped[datetime] = mapped_column(
        DateTime, default=utcnow, onupdate=utcnow
    )

    category_id: Mapped[int | None] = mapped_column(
        ForeignKey("categories.id"), nullable=True, index=True
    )
    category: Mapped[Category | None] = relationship(back_populates="posts")

    # Blog relacionado (tema correlacionado) — substitui as tags na interface.
    related_post_id: Mapped[int | None] = mapped_column(
        ForeignKey("posts.id"), nullable=True, index=True
    )
    related_post: Mapped["Post | None"] = relationship(
        remote_side="Post.id", foreign_keys=[related_post_id]
    )

class PostRedirect(Base):
    __tablename__ = "post_redirects"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    old_slug: Mapped[str] = mapped_column(String(255), unique=True, index=True, nullable=False)
    post_id: Mapped[int] = mapped_column(ForeignKey("posts.id", ondelete="CASCADE"), nullable=False)
    created_at: Mapped[datetime] = mapped_column(DateTime, default=utcnow, nullable=False)

    post: Mapped["Post"] = relationship("Post", backref="redirects", passive_deletes=True)


class NewsletterSubscriber(Base):
    __tablename__ = "newsletter_subscribers"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    email: Mapped[str] = mapped_column(String(255), unique=True, index=True, nullable=False)
    consent_lgpd: Mapped[bool] = mapped_column(Boolean, default=True, nullable=False)
    source_slug: Mapped[str] = mapped_column(String(240), default="", nullable=False)
    created_at: Mapped[datetime] = mapped_column(DateTime, default=utcnow, nullable=False)


class TopicQueue(Base):
    """Fila persistente de destinos globais com chave canônica única (anti-repetição)."""

    __tablename__ = "topic_queue"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    topic: Mapped[str] = mapped_column(String(200), nullable=False)
    canonical_key: Mapped[str] = mapped_column(String(200), unique=True, index=True, nullable=False)
    destination: Mapped[str] = mapped_column(String(120), nullable=False)
    country: Mapped[str] = mapped_column(String(80), nullable=False)
    region: Mapped[str] = mapped_column(String(40), index=True, nullable=False)
    is_international: Mapped[bool] = mapped_column(Boolean, default=True, nullable=False)
    iata_code: Mapped[str] = mapped_column(String(8), default="", nullable=False)
    # pending | generated | skipped | failed
    status: Mapped[str] = mapped_column(String(20), default="pending", index=True, nullable=False)
    post_id: Mapped[int | None] = mapped_column(ForeignKey("posts.id", ondelete="SET NULL"), nullable=True)
    created_at: Mapped[datetime] = mapped_column(DateTime, default=utcnow, nullable=False)
    used_at: Mapped[datetime | None] = mapped_column(DateTime, nullable=True)
