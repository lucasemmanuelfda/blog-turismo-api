import json
from datetime import datetime
from typing import Literal

from pydantic import BaseModel, ConfigDict, Field, field_validator

PostStatus = Literal["draft", "scheduled", "published"]


class KitItem(BaseModel):
    name: str = Field(min_length=1, max_length=120)
    note: str = ""
    query: str = Field(min_length=1, max_length=120)


class TravelMeta(BaseModel):
    is_international: bool = False
    iata_code: str = ""
    verified_programs: list[str] = []
    verified_at: str | None = None
    offer_links: dict[str, str] = {}


class StructuredMeta(BaseModel):
    destination: str = ""
    state: str = ""
    coordinates: str = ""
    best_season: str = ""
    duration: str = ""
    budget_estimate: str = ""
    budget_collected_at: str = ""
    bases: list[str] = []
    needs_car: bool | None = None
    where_to_stay: list[str] = []
    where_to_eat: list[str] = []
    tours: list[str] = []
    transport: str = ""
    author_name: str = ""
    author_bio: str = ""
    reviewer_name: str = ""
    official_sources: list[str] = []


class NewsletterSubscribeRequest(BaseModel):
    email: str = Field(min_length=5, max_length=255)
    consent_lgpd: bool = False
    source_slug: str = Field(default="", max_length=240)


class NewsletterSubscribeResponse(BaseModel):
    status: str
    email: str


class CategoryCreate(BaseModel):
    name: str = Field(min_length=1, max_length=100)
    description: str | None = None


class CategoryRead(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: int
    name: str
    slug: str
    description: str | None = None
    created_at: datetime


class PostBase(BaseModel):
    title: str = Field(min_length=3, max_length=200)
    summary: str = ""
    content: str = ""
    cover_image: str | None = None
    status: PostStatus = "draft"
    scheduled_at: datetime | None = None
    keywords: list[str] = []
    tags: list[str] = []
    kit_recommendations: list[KitItem] = []
    travel_meta: TravelMeta = Field(default_factory=TravelMeta)
    structured_meta: StructuredMeta = Field(default_factory=StructuredMeta)
    meta_title: str = ""
    meta_description: str = ""
    category_id: int | None = None
    related_post_id: int | None = None


class PostCreate(PostBase):
    pass


class PostUpdate(BaseModel):
    title: str | None = None
    slug: str | None = None
    summary: str | None = None
    content: str | None = None
    cover_image: str | None = None
    status: PostStatus | None = None
    scheduled_at: datetime | None = None
    keywords: list[str] | None = None
    tags: list[str] | None = None
    kit_recommendations: list[KitItem] | None = None
    travel_meta: TravelMeta | None = None
    structured_meta: StructuredMeta | None = None
    meta_title: str | None = None
    meta_description: str | None = None
    category_id: int | None = None
    related_post_id: int | None = None


class RelatedPostRead(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: int
    title: str
    slug: str
    summary: str
    cover_image: str | None


class PostRead(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: int
    title: str
    slug: str
    summary: str
    content: str
    cover_image: str | None
    image_prompt: str | None
    status: PostStatus
    scheduled_at: datetime | None
    published_at: datetime | None
    keywords: list[str]
    tags: list[str]
    kit_recommendations: list[KitItem]
    travel_meta: TravelMeta = Field(default_factory=TravelMeta)
    structured_meta: StructuredMeta = Field(default_factory=StructuredMeta)
    meta_title: str
    meta_description: str
    is_ai_generated: bool
    created_at: datetime
    updated_at: datetime
    ig_post_id: str | None = None
    ig_published_at: datetime | None = None
    category_id: int | None
    related_post: RelatedPostRead | None = None

    @field_validator("keywords", "tags", "kit_recommendations", mode="before")
    @classmethod
    def parse_json_list(cls, value):
        if isinstance(value, str):
            try:
                parsed = json.loads(value)
                return parsed if isinstance(parsed, list) else []
            except (ValueError, json.JSONDecodeError):
                return []
        return value

    @field_validator("travel_meta", "structured_meta", mode="before")
    @classmethod
    def parse_json_dict(cls, value):
        if isinstance(value, str):
            if not value.strip():
                return {}
            try:
                parsed = json.loads(value)
                return parsed if isinstance(parsed, dict) else {}
            except (ValueError, json.JSONDecodeError):
                return {}
        return value or {}


class GenerateRequest(BaseModel):
    topic: str = Field(min_length=3, max_length=200)
    category_id: int | None = None
    scheduled_at: datetime | None = None
    language: str | None = None
    target_audience: str | None = None


class GenerateResponse(BaseModel):
    post: PostRead
    message: str