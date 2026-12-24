"""Testes do validador editorial, autocorreção idempotente, compact/tag e travas da Fase 1."""
import os
from types import SimpleNamespace
from unittest.mock import patch

os.environ.setdefault("DATABASE_URL", "sqlite:///./test_blog.db")
os.environ.setdefault("ADMIN_KEY", "teste123")

from fastapi.testclient import TestClient  # noqa: E402
from sqlalchemy import event  # noqa: E402

from app import crud, models, schemas  # noqa: E402
from app.database import Base, SessionLocal, engine  # noqa: E402
from app.main import app  # noqa: E402
from app.services.images import insert_images  # noqa: E402
from app.services.validator import (  # noqa: E402
    BLOCKED_AFFILIATE_DOMAINS,
    autofix_content,
    classify_category_name,
    validate_post,
)

client = TestClient(app)


def setup_function():
    Base.metadata.drop_all(bind=engine)
    Base.metadata.create_all(bind=engine)


def test_validate_post_detects_all_rules():
    post = SimpleNamespace(
        id=1,
        slug="ubatuba-teste",
        category_id=None,
        cover_image="https://picsum.photos/seed/ubatuba/1200/600",
        content=(
            "# Titulo duplicado\n\n"
            "---\n\n"
            "Texto com **negrito aberto\n\n"
            "| Dia | Atividade |\n"
            "| :--- | :--- |\n"
            "| Dia 1 | Praia |\n"
            "![1280px-ubatuba.jpg](https://thumb.wikimedia.org/wikipedia/commons/thumb/a/a1/U.jpg/1280px-U.jpg)\n"
            "| Dia 2 | Trilha |\n\n"
            "Veja [hotel](https://www.booking.com/hotel/br/test.html) e "
            "[busca](https://www.google.com/search?q=ubatuba).\n"
            "Texto gerado automaticamente.\n"
        ),
    )
    res = validate_post(post)
    assert res["valid"] is False
    issues = res["issues"]
    assert "broken_table" in issues
    assert "raw_markdown" in issues
    assert "multiple_h1" in issues
    assert "image_issues" in issues
    assert "blocked_affiliate" in issues
    assert "generic_search_link" in issues
    assert "fallback_content" in issues
    assert "missing_category" in issues


def test_blocked_affiliate_domains_coverage():
    assert "booking.com" in BLOCKED_AFFILIATE_DOMAINS
    assert "trip.com" in BLOCKED_AFFILIATE_DOMAINS
    assert "musement.com" in BLOCKED_AFFILIATE_DOMAINS
    assert "ekta.io" in BLOCKED_AFFILIATE_DOMAINS
    assert "economybookings.com" not in BLOCKED_AFFILIATE_DOMAINS
    assert "autoeurope.com" not in BLOCKED_AFFILIATE_DOMAINS

    for domain in BLOCKED_AFFILIATE_DOMAINS:
        post = SimpleNamespace(
            id=1,
            slug="s",
            category_id=1,
            cover_image="https://thumb.wikimedia.org/a.jpg",
            content=f"Confira em [parceiro](https://www.{domain}/oferta).",
        )
        res = validate_post(post)
        assert "blocked_affiliate" in res["issues"], domain

    for allowed in ("economybookings.com", "autoeurope.com", "aviasales.com", "klook.com"):
        post = SimpleNamespace(
            id=2,
            slug="ok",
            category_id=1,
            cover_image="https://thumb.wikimedia.org/a.jpg",
            content=f"Oferta em [parceiro](https://www.{allowed}/oferta).",
        )
        res = validate_post(post)
        assert "blocked_affiliate" not in res["issues"], allowed


def test_autofix_content_and_idempotency():
    raw = (
        "# Roteiro em Ubatuba\n\n"
        "---\n\n"
        "## Roteiro\n\n"
        "| Dia | Passeio |\n"
        "| :--- | :--- |\n"
        "| Dia 1 | Praia do Felix |\n"
        "![1280px-felix.jpg](https://thumb.wikimedia.org/wikipedia/commons/thumb/a/a1/Felix.jpg/1280px-Felix.jpg)\n"
        "| Dia 2 | Ilha Anchieta |\n\n"
        "Reserve em [Booking](https://www.booking.com/city/br/ubatuba.html).\n"
    )
    fixed_once, actions = autofix_content(raw, title="Roteiro em Ubatuba")
    assert actions
    assert "# Roteiro em Ubatuba" not in fixed_once
    assert "booking.com" not in fixed_once
    assert "![Foto ilustrativa de Roteiro em Ubatuba]" in fixed_once
    assert "commons.wikimedia.org" in fixed_once
    # Tabela reconstruída com linhas adjacentes antes da imagem
    assert "| Dia 1 | Praia do Felix |\n| Dia 2 | Ilha Anchieta |" in fixed_once

    # Idempotência estrita: fix(fix(x)) == fix(x)
    fixed_twice, actions2 = autofix_content(fixed_once, title="Roteiro em Ubatuba")
    assert fixed_twice == fixed_once
    assert actions2 == []


def test_autofix_truncation_guard():
    long_body = ("Conteúdo válido sobre o destino. " * 20) + "https://www.booking.com/" + ("x" * 200)
    fixed, actions = autofix_content(long_body, title="Destino")
    assert fixed == long_body
    assert actions == []


def test_insert_images_never_breaks_tables():
    md = (
        "Introdução sobre o destino com bastante contexto prático.\n\n"
        "| Dia | Turno | Atração |\n"
        "| :--- | :--- | :--- |\n"
        "| Dia 1 | Manhã | Praia |\n"
        "| Dia 1 | Tarde | Trilha |\n"
        "| Dia 2 | Manhã | Passeio |\n"
        "| Dia 2 | Tarde | Centro |\n\n"
        "Conclusão com dicas finais de logística."
    )
    urls = ["https://thumb.wikimedia.org/wikipedia/commons/thumb/1/1a/Praia.jpg/1200px-Praia.jpg"]
    out, cover = insert_images(md, urls, title="Paraty RJ")
    assert cover == urls[0]
    assert "![Foto ilustrativa de Paraty RJ]" in out
    assert "| Dia 1 | Manhã | Praia |\n| Dia 1 | Tarde | Trilha |\n| Dia 2 | Manhã | Passeio |\n| Dia 2 | Tarde | Centro |" in out


def test_compact_tag_and_no_n_plus_one():
    with SessionLocal() as db:
        cat = crud.get_or_create_category(db, "Praias")
        for i in range(5):
            crud.create_post(
                db,
                schemas.PostCreate(
                    title=f"Post Praia {i}",
                    summary="Resumo",
                    content="Conteúdo pesado " * 100,
                    status="published",
                    tags=["Serra Gaúcha"] if i % 2 == 0 else ["Ubatuba"],
                    category_id=cat.id,
                ),
            )

        queries = []

        def count_sql(conn, cursor, statement, parameters, context, executemany):
            queries.append(statement)

        event.listen(engine, "before_cursor_execute", count_sql)
        try:
            rows = crud.list_posts(db, status="published", compact=True, limit=20)
            assert len(rows) == 5
            assert all(r.content == "" for r in rows)
            assert len(queries) <= 3
        finally:
            event.remove(engine, "before_cursor_execute", count_sql)

    r_tag = client.get("/posts?status=published&tag=serra-gaucha&compact=true")
    assert r_tag.status_code == 200
    data = r_tag.json()
    assert len(data) == 3
    assert all(p["content"] == "" for p in data)


def test_self_audit_endpoint_fixes_post():
    with SessionLocal() as db:
        p = crud.create_post(
            db,
            schemas.PostCreate(
                title="Roteiro de Praias em Maceió",
                summary="Resumo",
                content="# Roteiro de Praias em Maceió\n\n---\n\nTexto útil sobre praias.",
                status="published",
                cover_image="https://thumb.wikimedia.org/maceio.jpg",
                tags=["Maceió", "Praias"],
            ),
        )
        post_id = p.id

    r = client.post("/posts/self-audit?fix=true", headers={"Authorization": "Bearer teste123"})
    assert r.status_code == 200, r.text
    report = r.json()
    assert report["total_checked"] == 1
    assert report["fixed_categories"] == 1
    assert report["fixed_content"] == 1

    with SessionLocal() as db:
        updated = db.get(models.Post, post_id)
        assert updated.category_id is not None
        assert updated.slug == "roteiro-de-praias-em-maceio"
        assert "# Roteiro de Praias em Maceió" not in updated.content


def test_deterministic_travel_meta_validator():
    from app.services.validator import validate_travel_meta_deterministic

    assert "iata_br_em_post_internacional:GRU" in validate_travel_meta_deterministic(
        {"is_international": True, "iata_code": "GRU"}, {}
    )
    assert "iata_estrangeiro_em_post_nacional:LIS" in validate_travel_meta_deterministic(
        {"is_international": False, "iata_code": "LIS"}, {}
    )
    assert "official_source_nao_https" in validate_travel_meta_deterministic(
        {}, {"official_sources": ["http://inseguro.example"]}
    )
    assert validate_travel_meta_deterministic(
        {"is_international": True, "iata_code": "LIS"},
        {"official_sources": ["https://www.wikidata.org/wiki/Q597"]},
    ) == []


def test_classify_category_name():
    assert classify_category_name("Melhores praias de Ubatuba", ["litoral"]) == "Praias"
    assert classify_category_name("Trilhas na Chapada dos Veadeiros", []) == "Ecoturismo"
    assert classify_category_name("Onde comer em Gramado", ["gastronomia"]) == "Gastronomia"
    assert classify_category_name("Guia CityPass Chicago", ["economizar"]) == "Dicas Praticas"
    assert classify_category_name("3 dias em Ouro Preto", []) == "Roteiros"


def test_travel_meta_create_update_and_compact():
    meta = schemas.TravelMeta(
        is_international=False,
        iata_code="MCZ",
        verified_programs=["aviasales", "klook"],
        verified_at="2026-12-12",
        offer_links={"aviasales": "https://aviasales.com/test"},
    )
    with SessionLocal() as db:
        post = crud.create_post(
            db,
            schemas.PostCreate(
                title="Roteiro Maceió com TravelMeta",
                summary="Resumo",
                content="Conteúdo prático.",
                status="published",
                travel_meta=meta,
            ),
        )
        post_id = post.id

        queries = []

        def count_sql(conn, cursor, statement, parameters, context, executemany):
            queries.append(statement)

        event.listen(engine, "before_cursor_execute", count_sql)
        try:
            rows = crud.list_posts(db, status="published", compact=True, limit=10)
            read = schemas.PostRead.model_validate(rows[0])
            assert read.travel_meta.iata_code == "MCZ"
            assert read.travel_meta.verified_programs == ["aviasales", "klook"]
            assert len(queries) <= 3
        finally:
            event.remove(engine, "before_cursor_execute", count_sql)

        updated = crud.update_post(
            db,
            post_id,
            schemas.PostUpdate(
                travel_meta=schemas.TravelMeta(
                    is_international=True,
                    iata_code="LIS",
                    verified_programs=["airalo", "compensair"],
                    verified_at="2026-12-12",
                    offer_links={},
                )
            ),
        )
        read_updated = schemas.PostRead.model_validate(updated)
        assert read_updated.travel_meta.is_international is True
        assert read_updated.travel_meta.iata_code == "LIS"
