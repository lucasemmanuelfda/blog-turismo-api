"""Testes da Fase 3: structured_meta, busca q, newsletter LGPD, Wikipedia RAG e Multi-IA."""
import os
from types import SimpleNamespace
from unittest.mock import patch

os.environ.setdefault("DATABASE_URL", "sqlite:///./test_blog.db")
os.environ.setdefault("ADMIN_KEY", "teste123")

from fastapi.testclient import TestClient  # noqa: E402
from sqlalchemy import event  # noqa: E402

from app import crud, schemas  # noqa: E402
from app.database import Base, SessionLocal, engine  # noqa: E402
from app.main import app  # noqa: E402
from app.services import research as research_mod  # noqa: E402
from app.services.ai import (  # noqa: E402
    AIService,
    get_reflexion_rules,
    is_fallback_content,
    record_reflexion_feedback,
)
from app.services.validator import missing_structured_fields, validate_post  # noqa: E402

client = TestClient(app)


def setup_function():
    Base.metadata.drop_all(bind=engine)
    Base.metadata.create_all(bind=engine)


def test_structured_meta_and_todos():
    partial = schemas.StructuredMeta(destination="Bonito", state="MS", budget_estimate="R$ 400/dia")
    with SessionLocal() as db:
        post = crud.create_post(
            db,
            schemas.PostCreate(
                title="Roteiro de Ecoturismo em Bonito",
                summary="Resumo",
                content="Conteúdo prático sobre Bonito.",
                status="published",
                cover_image="https://thumb.wikimedia.org/bonito.jpg",
                category_id=1,
                structured_meta=partial,
            ),
        )
        queries = []

        def count_sql(conn, cursor, statement, parameters, context, executemany):
            queries.append(statement)

        event.listen(engine, "before_cursor_execute", count_sql)
        try:
            rows = crud.list_posts(db, status="published", compact=True, limit=10)
            read = schemas.PostRead.model_validate(rows[0])
            assert read.structured_meta.destination == "Bonito"
            assert read.structured_meta.state == "MS"
            assert len(queries) <= 3
        finally:
            event.remove(engine, "before_cursor_execute", count_sql)

        val = validate_post(post)
        assert "missing_structured_todos" in val["issues"]
        todos = val["issues"]["missing_structured_todos"]
        assert "best_season" in todos
        assert "duration" in todos
        assert "budget_collected_at" in todos
        assert "author_name" not in todos
        assert missing_structured_fields({"destination": "A", "state": "B", "best_season": "C", "duration": "D", "budget_estimate": "E", "budget_collected_at": "2026-12-12", "author_name": "Lucas"}) == []


def test_search_filter_q_and_newsletter_lgpd():
    with SessionLocal() as db:
        crud.create_post(
            db,
            schemas.PostCreate(title="Praias de Ubatuba", summary="Guia litoral norte", content="Texto", status="published"),
        )
        crud.create_post(
            db,
            schemas.PostCreate(title="Inverno em Gramado", summary="Serra Gaúcha", content="Texto", status="published"),
        )

    res_q = client.get("/posts?status=published&q=ubatuba&compact=true")
    assert res_q.status_code == 200
    items = res_q.json()
    assert len(items) == 1
    assert items[0]["slug"] == "praias-de-ubatuba"

    bad = client.post("/newsletter/subscribe", json={"email": "a@b.com", "consent_lgpd": False})
    assert bad.status_code == 400

    ok1 = client.post("/newsletter/subscribe", json={"email": "Viajante@Exemplo.com", "consent_lgpd": True, "source_slug": "praias-de-ubatuba"})
    assert ok1.status_code == 201
    assert ok1.json()["email"] == "viajante@exemplo.com"

    ok2 = client.post("/newsletter/subscribe", json={"email": "viajante@exemplo.com", "consent_lgpd": True})
    assert ok2.status_code == 201


def test_research_wikipedia_and_urban_pubmed_skip():
    assert research_mod.research_pubmed("Roteiro urbano em Lisboa", tags=["cidade", "museus"]) == []

    fake_open = ["Lisboa", ["Lisboa"], [""], ["https://pt.wikipedia.org/wiki/Lisboa"]]
    fake_sum = {
        "extract": "Lisboa é a capital de Portugal e fica às margens do rio Tejo.",
        "content_urls": {"desktop": {"page": "https://pt.wikipedia.org/wiki/Lisboa"}},
    }
    with patch("app.services.research.http_get_json", side_effect=[fake_open, fake_sum]):
        out = research_mod.research("Lisboa", tags=["europa"])
        assert "[Wikipedia PT] Lisboa:" in out
        assert "[Evidência PubMed]" not in out


def test_ai_review_fallback_and_reflexion():
    assert is_fallback_content("Texto gerado automaticamente sobre o local.") is True
    assert is_fallback_content("Texto prático e detalhado sobre roteiro. " * 20) is False

    svc = AIService()
    svc.settings = SimpleNamespace(
        ai_api_key="",
        ai_model="",
        ai_fallback_api_key="",
        ai_fallback_model="",
        ai_secondary_api_key="",
        ai_secondary_model="",
        github_models_token="",
        cf_ai_account_id="",
        cf_ai_api_token="",
    )
    svc.fallback_client = None
    svc.secondary_client = None

    good_md = ("Palavra " * 550) + (
        "\n\n## Roteiro\n| Dia | Turno | Atração |\n| :--- | :--- | :--- |\n| Dia 1 | Manhã | Centro |\n\n"
        "## Orçamento\n| Perfil | Diária |\n| :--- | :--- |\n| Econômico | R$ 200 |\n\n"
        "## Perguntas Frequentes (FAQ)\n### Pergunta 1?\nResposta 1.\n### Pergunta 2?\nResposta 2.\n### Pergunta 3?\nResposta 3.\n"
    )
    rev = svc.review_post_quality("Roteiro Teste", good_md)
    assert rev["score"] >= 80
    assert rev["approved"] is True

    with SessionLocal() as db:
        record_reflexion_feedback(db, ["Evitar clichês", "Incluir aeroporto mais próximo"])
        rules = get_reflexion_rules(db)
        assert "Evitar clichês" in rules
