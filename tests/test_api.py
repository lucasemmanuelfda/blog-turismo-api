import os
from types import SimpleNamespace

os.environ.setdefault("DATABASE_URL", "sqlite:///./test_blog.db")
os.environ.setdefault("ADMIN_KEY", "teste123")
os.environ["ADMIN_PASSWORD_HASH"] = ""  # testes de login usam ADMIN_KEY; hash real é testado à parte
os.environ.setdefault("MEMORY_FILE", "test_memory.json")
os.environ.setdefault("DAILY_TOPICS", "Destino A,Destino B")
os.environ.setdefault("VALIDATE_IMAGES", "false")

from fastapi.testclient import TestClient  # noqa: E402

from app.database import Base, engine  # noqa: E402
from app.main import app  # noqa: E402
from app.services.memory import memory  # noqa: E402

Base.metadata.drop_all(bind=engine)
Base.metadata.create_all(bind=engine)

if os.path.exists("test_memory.json"):
    os.remove("test_memory.json")
memory.data = {"topics": {}}

client = TestClient(app)


def _llm_response(llm_content: str):
    """Resposta fake no formato da API OpenAI (chat.completions)."""

    class FakeMessage:
        content = llm_content

    class FakeChoice:
        message = FakeMessage()

    class FakeResponse:
        choices = [FakeChoice()]

    return FakeResponse()


def test_health():
    r = client.get("/health")
    assert r.status_code == 200
    assert r.json() == {"status": "ok"}
    r_head = client.head("/health")
    assert r_head.status_code == 200
    r_root = client.head("/")
    assert r_root.status_code == 200


def test_health_ready():
    r = client.get("/health/ready")
    assert r.status_code == 200
    data = r.json()
    assert data["status"] == "ready"
    assert data["database"] == "connected"
    assert "latency_ms" in data
    assert "version" in data
    r_head = client.head("/health/ready")
    assert r_head.status_code == 200


def test_post_crud():
    r = client.post(
        "/categories",
        json={"name": "Roteiros", "description": "Roteiros de viagem"},
        headers={"Authorization": "Bearer teste123"},
    )
    assert r.status_code == 201, r.text
    cat = r.json()
    assert cat["slug"] == "roteiros"

    r = client.post(
        "/posts",
        json={
            "title": "Roteiro de 3 dias em Gramado",
            "summary": "O que fazer e onde comer",
            "content": "# Gramado\n\nDurante 3 dias você pode...",
            "status": "draft",
            "category_id": cat["id"],
            "keywords": ["gramado", "roteiro"],
            "tags": ["sul", "serra gaúcha"],
        },
        headers={"Authorization": "Bearer teste123"},
    )
    assert r.status_code == 201, r.text
    post = r.json()
    assert post["slug"] == "roteiro-de-3-dias-em-gramado"
    assert post["category_id"] == cat["id"]

    r = client.get("/posts/" + post["slug"])
    assert r.status_code == 200
    assert r.json()["id"] == post["id"]

    r = client.patch(
        f"/posts/{post['id']}",
        json={"status": "scheduled", "scheduled_at": "2020-01-01T00:00:00"},
        headers={"Authorization": "Bearer teste123"},
    )
    assert r.status_code == 200

    r = client.post(
        f"/posts/{post['id']}/publish",
        headers={"Authorization": "Bearer teste123"},
    )
    assert r.status_code == 200
    assert r.json()["status"] == "published"
    assert r.json()["published_at"] is not None

    r = client.post("/posts", json={"title": "x", "content": "y"})
    assert r.status_code == 401

    r = client.delete(
        f"/posts/{post['id']}", headers={"Authorization": "Bearer teste123"}
    )
    assert r.status_code == 204


def test_related_post_links_by_theme_and_relink():
    cat = client.post(
        "/categories",
        json={"name": "Serra", "description": "s"},
        headers={"Authorization": "Bearer teste123"},
    ).json()

    p1 = client.post(
        "/posts",
        json={
            "title": "Gramado no inverno",
            "category_id": cat["id"],
            "keywords": ["gramado", "inverno"],
            "status": "draft",
        },
        headers={"Authorization": "Bearer teste123"},
    ).json()
    client.post(f"/posts/{p1['id']}/publish", headers={"Authorization": "Bearer teste123"})

    p2 = client.post(
        "/posts",
        json={
            "title": "O que fazer em Gramado",
            "category_id": cat["id"],
            "keywords": ["gramado", "roteiro"],
        },
        headers={"Authorization": "Bearer teste123"},
    ).json()
    assert p2["related_post"] is not None
    assert p2["related_post"]["id"] == p1["id"]
    assert p2["related_post"]["slug"] == "gramado-no-inverno"

    relink = client.post("/posts/relink", headers={"Authorization": "Bearer teste123"})
    assert relink.status_code == 200, relink.text
    assert isinstance(relink.json()["related"], int)

    relink_denied = client.post("/posts/relink")
    assert relink_denied.status_code == 401

    for pid in (p1["id"], p2["id"]):
        client.delete(f"/posts/{pid}", headers={"Authorization": "Bearer teste123"})


def test_kit_backfill(mocker):
    import app.services.ai as _ai_mod

    fake_kit = [
        {"name": "Sapatilha aquática", "note": "ideal para flutuação", "query": "sapatilha aquática"},
        {"name": "Mochila de trilha", "note": "leve para as trilhas", "query": "mochila de trilha"},
    ]
    mocker.patch.object(_ai_mod.ai_service, "generate_kit", return_value=fake_kit)

    r = client.post(
        "/posts",
        json={"title": "Guia de Gramado", "summary": "s", "content": "# T\n\n" + ("x" * 350)},
        headers={"Authorization": "Bearer teste123"},
    )
    post_id = r.json()["id"]

    r = client.post(f"/posts/{post_id}/kit", headers={"Authorization": "Bearer teste123"})
    assert r.status_code == 200, r.text
    kit = r.json()["kit_recommendations"]
    assert kit[0]["name"] == "Sapatilha aquática"
    assert kit[0]["query"] == "sapatilha aquática"

    r = client.post(f"/posts/{post_id}/kit")
    assert r.status_code == 401


def test_generate_uses_ai_service(mocker):
    from app.services import ai as ai_module

    fake = {
        "title": "Melhor época para ir a Paris",
        "meta_title": "Melhor época para ir a Paris",
        "meta_description": "Descubra a melhor época do ano.",
        "summary": "Resumo curto.",
        "content": "# Paris\n\n"
        + "\n\n".join(
            f"Parágrafo {i} com informações úteis e detalhadas sobre Paris." for i in range(15)
        ),
        "keywords": ["paris", "quando ir"],
        "tags": ["europa"],
        "image_prompt": "Paris in spring",
    }

    mocker.patch.object(
        ai_module.ai_service, "settings", SimpleNamespace(ai_api_key="k", ai_model="m")
    )
    mocker.patch.object(ai_module.ai_service, "generate_travel_post", return_value=fake)

    r = client.post(
        "/generate/post",
        json={"topic": "Paris"},
        headers={"Authorization": "Bearer teste123"},
    )
    assert r.status_code == 201, r.text
    body = r.json()
    assert body["post"]["is_ai_generated"] is True
    assert body["post"]["slug"] == "melhor-epoca-para-ir-a-paris"


def test_generate_requires_config(mocker):
    from app.services import ai as ai_module

    mocker.patch.object(
        ai_module.ai_service, "settings", SimpleNamespace(ai_api_key="", ai_model="")
    )
    r = client.post(
        "/generate/post",
        json={"topic": "Paris"},
        headers={"Authorization": "Bearer teste123"},
    )
    assert r.status_code == 503, r.text


def test_fallback_uses_groq_when_primary_fails(mocker):
    from types import SimpleNamespace as _SN

    from app.services import ai as ai_module

    _json_content = '{"title":"T","meta_title":"T","meta_description":"d","summary":"s","content":"' + ("x" * 400) + '","keywords":["a"],"tags":["b"]}'

    def boom(**kw):
        raise RuntimeError("primario fora")

    fake_primary = _SN(chat=_SN(completions=_SN(create=mocker.Mock(side_effect=boom))))
    fake_fallback = _SN(
        chat=_SN(completions=_SN(create=mocker.Mock(return_value=_llm_response(_json_content))))
    )

    fake_settings = _SN(
        ai_model="g", ai_fallback_model="f", ai_api_key="k", ai_base_url="u",
        ai_fallback_api_key="x", ai_fallback_base_url="y", ai_language="pt-BR",
    )
    mocker.patch.object(ai_module, "time", mocker.Mock(sleep=mocker.Mock()))
    orig = (ai_module.ai_service.client, ai_module.ai_service.fallback_client, ai_module.ai_service.settings)
    ai_module.ai_service.client = fake_primary
    ai_module.ai_service.fallback_client = fake_fallback
    ai_module.ai_service.settings = fake_settings
    try:
        out = ai_module.ai_service.generate_travel_post("topico")
    finally:
        (ai_module.ai_service.client, ai_module.ai_service.fallback_client,
         ai_module.ai_service.settings) = orig
    assert out["title"] == "T"
    assert fake_fallback.chat.completions.create.called


def test_generate_forces_fallback_provider(mocker):
    from types import SimpleNamespace as _SN

    from app.services import ai as ai_module

    _json_content = '{"title":"Groq","meta_title":"Groq","meta_description":"d","summary":"s","content":"' + ("g" * 400) + '","keywords":["a"],"tags":["b"]}'

    fake_primary = _SN(chat=_SN(completions=_SN(create=mocker.Mock())))
    fake_fallback = _SN(
        chat=_SN(completions=_SN(create=mocker.Mock(return_value=_llm_response(_json_content))))
    )
    fake_settings = _SN(
        ai_model="g", ai_fallback_model="f", ai_api_key="k", ai_base_url="u",
        ai_fallback_api_key="x", ai_fallback_base_url="y", ai_language="pt-BR",
    )
    orig = (ai_module.ai_service.client, ai_module.ai_service.fallback_client, ai_module.ai_service.settings)
    ai_module.ai_service.client = fake_primary
    ai_module.ai_service.fallback_client = fake_fallback
    ai_module.ai_service.settings = fake_settings
    try:
        out = ai_module.ai_service.generate_travel_post("topico", provider="fallback")
    finally:
        (ai_module.ai_service.client, ai_module.ai_service.fallback_client,
         ai_module.ai_service.settings) = orig
    assert out["title"] == "Groq"
    assert not fake_primary.chat.completions.create.called
    assert fake_fallback.chat.completions.create.called


def test_generate_daily_uses_memory(mocker):
    from app.services import ai as ai_module

    fake = {
        "title": "Guia",
        "meta_title": "Guia",
        "meta_description": "desc",
        "summary": "resumo",
        "content": "# T\n\n" + "\n\n".join(f"Parágrafo {j} útil sobre o destino." for j in range(12)),
        "keywords": ["k1"],
        "tags": ["t1"],
        "image_prompt": "img",
        "facts": {"melhor_epoca": "epoca", "custo_medio": "baixo"},
    }

    mocker.patch.object(
        ai_module.ai_service, "settings", SimpleNamespace(ai_api_key="k", ai_model="m")
    )

    import app.services.ai as _ai_mod

    first = True

    def fake_gen(topic, category=None, language=None, target_audience=None, provider="auto"):
        nonlocal first
        i = 1 if first else 2
        first = False
        fake["title"] = f"Guia de {topic}"
        fake["facts"] = {"melhor_epoca": f"epoca-{i}", "custo_medio": "baixo"}
        return dict(fake)

    mocker.patch.object(_ai_mod.ai_service, "generate_travel_post", side_effect=fake_gen)

    r = client.post("/generate/daily?publish=true", headers={"Authorization": "Bearer teste123"})
    assert r.status_code == 200, r.text
    posts = r.json()
    assert len(posts) == 2
    assert all(p["status"] == "scheduled" for p in posts)
    assert any(p["is_ai_generated"] for p in posts)


def test_daily_falls_back_to_trends_evergreen(mocker):
    import app.services.ai as _ai_mod
    import app.services.trends as _tr_mod

    from app.config import get_settings

    settings = get_settings()
    mocker.patch.object(settings, "daily_topics", "")
    mocker.patch.object(settings, "max_posts_per_day", 2)

    mocker.patch.object(
        _tr_mod.trends, "daily_candidates", return_value=["praia trend", "serra trend"]
    )
    evergreen = mocker.patch.object(
        _ai_mod.ai_service, "to_evergreen_topics",
        return_value=["Destino Trend A", "Destino Trend B"],
    )

    fake = {
        "title": "Guia",
        "meta_title": "Guia",
        "meta_description": "desc",
        "summary": "resumo",
        "content": "# T\n\n" + "\n\n".join(f"Parágrafo {j} útil." for j in range(12)),
        "keywords": ["k1"],
        "tags": ["t1"],
        "image_prompt": "img",
        "facts": {},
    }

    def fake_gen(topic, category=None, language=None, target_audience=None, provider="auto"):
        base = dict(fake)
        base["title"] = f"Guia de {topic}"
        return base

    mocker.patch.object(_ai_mod.ai_service, "settings", SimpleNamespace(ai_api_key="k", ai_model="m"))
    mocker.patch.object(_ai_mod.ai_service, "generate_travel_post", side_effect=fake_gen)

    r = client.post("/generate/daily", headers={"Authorization": "Bearer teste123"})
    assert r.status_code == 200, r.text
    posts = r.json()
    assert evergreen.called
    assert len(posts) == 2
    assert {p["title"] for p in posts} == {
        "Guia de Destino Trend A",
        "Guia de Destino Trend B",
    }


def test_trends_falls_back_to_seed(mocker, tmp_path):
    import app.services.trends as _tr_mod

    svc = _tr_mod.trends
    orig_path = svc.path
    orig_data = svc.data
    svc.path = str(tmp_path / "cache.json")
    svc.data = {}
    mocker.patch.object(svc, "_google_trends", return_value=[])
    mocker.patch.object(svc, "_news", return_value=[])
    try:
        candidates = svc.daily_candidates()
    finally:
        svc.path = orig_path
        svc.data = orig_data
    assert candidates
    assert any("lençóis" in c.lower() for c in candidates)


def test_images_never_use_lorem_placeholder(mocker):
    from app.config import get_settings
    from app.services.images import image_urls

    mocker.patch.object(get_settings(), "validate_images", True)

    mocker.patch("app.services.images._wikimedia_search", return_value=[])
    urls = image_urls("gramado", n=3)
    assert len(urls) == 3
    assert all("picsum.photos" in u for u in urls)

    mocker.patch(
        "app.services.images._wikimedia_search",
        return_value=[f"https://thumb.wikimedia.org/t{i}.jpg" for i in range(1, 4)],
    )
    urls_ok = image_urls("gramado", n=3)
    assert len(urls_ok) == 3
    assert all("wikimedia.org" in u for u in urls_ok)


def test_refresh_images_and_attribution(mocker):
    from app.config import get_settings
    from app.services.images import add_attribution

    mocker.patch.object(get_settings(), "validate_images", True)
    content = "texto\n\n![antiga](https://loremflickr.com/1200/600/x?lock=1)\n\nmais texto"
    mocker.patch(
        "app.services.images._wikimedia_search",
        return_value=[f"https://thumb.wikimedia.org/f{i}.jpg" for i in range(1, 4)],
    )
    r = client.post(
        "/posts",
        json={"title": "Post para imagens", "summary": "s", "content": content},
        headers={"Authorization": "Bearer teste123"},
    )
    assert r.status_code == 201, r.text
    pid = r.json()["id"]

    r = client.post(f"/posts/{pid}/refresh-images",
                    headers={"Authorization": "Bearer teste123"})
    assert r.status_code == 200, r.text
    body = r.json()
    assert "loremflickr" not in body["content"]
    assert "Fotos: [Wikimedia Commons](https://commons.wikimedia.org)" in body["content"]
    assert "wikimedia.org" in (body["cover_image"] or "")

    assert "Wikimedia Commons" not in add_attribution("x", ["https://picsum.photos/a.jpg"])


def test_refresh_all_images(mocker):
    mocker.patch(
        "app.services.images._wikimedia_search",
        return_value=["https://thumb.wikimedia.org/foto1.jpg"],
    )
    r = client.post("/posts/refresh-all-images", headers={"Authorization": "Bearer teste123"})
    assert r.status_code == 200, r.text
    assert "updated" in r.json()


def test_slugify_boundaries():
    from app.services import slugify, unique_slug

    assert slugify("Serra Gaúcha") == "serra-gaucha"
    assert slugify("Roteiro -- de 3 dias") == "roteiro-de-3-dias"
    assert slugify("  Espaços  e  hífens  ") == "espacos-e-hifens"
    assert len(slugify("a" * 300)) == 200
    assert unique_slug("praia", []) == "praia"
    assert unique_slug("praia", ["praia"]) == "praia-2"
    assert unique_slug("praia", ["praia", "praia-2"]) == "praia-3"


# ---------------------------------------------------------------------------
# Pesquisa leve (NewsAPI) antes da geração
# ---------------------------------------------------------------------------

def test_research_returns_empty_when_no_key(mocker):
    from app.config import get_settings
    from app.services.research import research

    mocker.patch.object(get_settings(), "news_api_key", "")
    mocker.patch("app.services.research.research_wikipedia_pt", return_value=[])
    mocker.patch("app.services.research.research_pubmed", return_value=[])
    assert research("bonito") == ""


def test_research_returns_snippets(mocker):
    from app.config import get_settings
    from app.services import research as mod

    mocker.patch.object(get_settings(), "news_api_key", "chave-fake")
    mocker.patch(
        "app.services.research.http_get_json",
        return_value={
            "articles": [
                {"title": "Guia Bonito MS", "description": "Dicas de flutuação."},
                {"title": "Guia Bonito MS", "description": "Dicas de flutuação."},
                {"title": "Búzios na páscoa", "description": "Festa"},
            ]
        },
    )
    out = mod.research("bonito ms")
    assert "Guia Bonito MS. Dicas de flutuação." in out
    assert out.count("Bonito") == 1  # deduplicado
    assert "Búzios" in out


def test_research_handles_http_error(mocker):
    from app.config import get_settings
    from app.services.research import research

    mocker.patch.object(get_settings(), "news_api_key", "k")
    mocker.patch(
        "app.services.research.http_get_json",
        side_effect=RuntimeError("timeout"),
    )
    assert research("gramado") == ""


def test_research_injects_into_generate_prompt(mocker):
    from types import SimpleNamespace as _SN

    from app.config import get_settings
    from app.services import ai as ai_module

    mocker.patch.object(get_settings(), "news_api_key", "k")
    captured: dict = {}

    def fake_research(topic, limit=6, timeout=12.0):
        captured["topic"] = topic
        return "- fato real de pesquisa"

    mocker.patch.object(ai_module, "research", side_effect=fake_research)

    fake_content = (
        '{"title":"Guia de Bonito","meta_title":"Guia de Bonito",'
        '"meta_description":"desc","summary":"resumo","content":"'
        + ("T" * 400)
        + '","keywords":["bonito"],"tags":["ms"]}'
    )
    fake_client = _SN(
        chat=_SN(completions=_SN(create=mocker.Mock(return_value=_llm_response(fake_content))))
    )
    fake_settings = _SN(
        ai_model="m", ai_api_key="k", ai_base_url="u",
        ai_fallback_api_key="", ai_fallback_base_url="", ai_fallback_model="",
        ai_language="pt-BR",
    )
    orig = (ai_module.ai_service.client, ai_module.ai_service.settings)
    ai_module.ai_service.client = fake_client
    ai_module.ai_service.settings = fake_settings
    try:
        out = ai_module.ai_service.generate_travel_post("Bonito MS")
    finally:
        (ai_module.ai_service.client, ai_module.ai_service.settings) = orig

    assert out["title"] == "Guia de Bonito"
    assert captured.get("topic") == "Bonito MS"
    messages = fake_client.chat.completions.create.call_args.kwargs["messages"]
    assert any("fato real de pesquisa" in m["content"] for m in messages)


# ---------------------------------------------------------------------------
# Login do painel admin (tokens de sessão)
# ---------------------------------------------------------------------------

def test_admin_login_success():
    from app.config import get_settings

    r = client.post("/auth/login", json={"password": get_settings().admin_key})
    assert r.status_code == 200, r.text
    body = r.json()
    assert body["admin"] is True
    assert body["token"]
    assert body["expires_in"] > 0


def test_admin_login_wrong_password():
    r = client.post("/auth/login", json={"password": "senha-errada"})
    assert r.status_code == 401


def test_admin_token_grants_write_access():
    from app.config import get_settings

    r = client.post("/auth/login", json={"password": get_settings().admin_key})
    token = r.json()["token"]

    r = client.post(
        "/posts",
        json={"title": "Post via token", "summary": "s", "content": "# T\n\n" + ("y" * 350)},
        headers={"Authorization": f"Bearer {token}"},
    )
    assert r.status_code == 201, r.text
    assert r.json()["is_ai_generated"] is False
    client.delete(f"/posts/{r.json()['id']}", headers={"Authorization": "Bearer teste123"})


def test_forged_admin_token_rejected():
    r = client.post(
        "/posts",
        json={"title": "x", "content": "y"},
        headers={"Authorization": "Bearer 9999999999.4d616c6963696f7573"},
    )
    assert r.status_code == 401


def test_expired_admin_token_rejected():
    from app.config import get_settings
    from app.routers.deps import make_admin_token

    expired = make_admin_token(get_settings().admin_key, ttl_seconds=-1)
    r = client.post(
        "/posts",
        json={"title": "x", "content": "y"},
        headers={"Authorization": f"Bearer {expired}"},
    )
    assert r.status_code == 401


def test_admin_login_without_key():
    from app.config import get_settings

    orig = get_settings().admin_key
    get_settings().admin_key = ""
    try:
        r = client.post("/auth/login", json={"password": "qualquer"})
    finally:
        get_settings().admin_key = orig
    assert r.status_code == 401


def test_admin_login_with_password_hash():
    import bcrypt

    from app.config import get_settings

    settings = get_settings()
    saved = (settings.admin_key, settings.admin_password_hash)
    settings.admin_key = ""
    settings.admin_password_hash = bcrypt.hashpw(b"senha-do-painel", bcrypt.gensalt()).decode()
    try:
        r = client.post("/auth/login", json={"password": "senha-do-painel"})
        assert r.status_code == 200, r.text
        assert r.json()["token"]
        token = r.json()["token"]

        r = client.post(
            "/posts",
            json={"title": "Post via hash", "summary": "s", "content": "# T\n\n" + ("q" * 350)},
            headers={"Authorization": f"Bearer {token}"},
        )
        assert r.status_code == 201, r.text
        client.delete(f"/posts/{r.json()['id']}", headers={"Authorization": f"Bearer {token}"})

        r = client.post("/auth/login", json={"password": "senha-errada"})
        assert r.status_code == 401
    finally:
        settings.admin_key, settings.admin_password_hash = saved


def test_admin_login_rejects_broken_hash():
    import bcrypt  # noqa: F401  (garante que bcrypt está instalado)

    from app.config import get_settings

    settings = get_settings()
    saved = (settings.admin_key, settings.admin_password_hash)
    settings.admin_key = ""
    settings.admin_password_hash = "hash-bcrypt-invalido"
    try:
        r = client.post("/auth/login", json={"password": "qualquer"})
        assert r.status_code == 401
    finally:
        settings.admin_key, settings.admin_password_hash = saved


def test_admin_login_rejects_wrong_username():
    from app.config import get_settings

    r = client.post(
        "/auth/login",
        json={"username": "outro", "password": get_settings().admin_key},
    )
    assert r.status_code == 401


def test_admin_login_rejects_non_ascii_username():
    from app.config import get_settings

    r = client.post(
        "/auth/login",
        json={"username": "usuário", "password": get_settings().admin_key},
    )
    assert r.status_code == 401


def _clear_stored_password():
    from app.database import SessionLocal
    from app.models import AppSetting
    from app.routers.auth import ADMIN_PASSWORD_KEY

    db = SessionLocal()
    try:
        row = db.get(AppSetting, ADMIN_PASSWORD_KEY)
        if row:
            db.delete(row)
            db.commit()
    finally:
        db.close()


def test_seed_admin_password_creates_default():
    import bcrypt

    from app.database import SessionLocal
    from app.models import AppSetting
    from app.routers.auth import (
        ADMIN_PASSWORD_KEY,
        DEFAULT_ADMIN_PASSWORD,
        seed_admin_password,
    )

    _clear_stored_password()
    seed_admin_password()
    db = SessionLocal()
    try:
        row = db.get(AppSetting, ADMIN_PASSWORD_KEY)
        assert row is not None
        assert bcrypt.checkpw(DEFAULT_ADMIN_PASSWORD.encode(), row.value.encode())
    finally:
        db.close()
        _clear_stored_password()


def test_change_password_and_login_with_new_password():
    from app.database import SessionLocal
    from app.models import AppSetting
    from app.routers.auth import ADMIN_PASSWORD_KEY

    r = client.post(
        "/auth/change-password",
        json={"current_password": "teste123", "new_password": "nova-senha-123"},
        headers={"Authorization": "Bearer teste123"},
    )
    assert r.status_code == 204, r.text
    try:
        r = client.post(
            "/auth/login", json={"username": "admin", "password": "nova-senha-123"}
        )
        assert r.status_code == 200, r.text
        assert r.json()["token"]

        r = client.post(
            "/auth/login", json={"username": "admin", "password": "teste123"}
        )
        assert r.status_code == 401
    finally:
        db = SessionLocal()
        row = db.get(AppSetting, ADMIN_PASSWORD_KEY)
        if row:
            db.delete(row)
            db.commit()
        db.close()


def test_change_password_requires_current_and_auth():
    r = client.post(
        "/auth/change-password",
        json={"current_password": "errada", "new_password": "x12345"},
        headers={"Authorization": "Bearer teste123"},
    )
    assert r.status_code == 401

    r = client.post(
        "/auth/change-password",
        json={"current_password": "teste123", "new_password": "x12345"},
    )
    assert r.status_code == 401


def test_image_validation_rejects_tiff_and_non_jpeg():
    from app.services.images import _is_valid_travel_photo

    # TIFF e lossy-page (mesmo terminando em .tif.jpg) devem ser rejeitados
    assert not _is_valid_travel_photo(
        "File:Cachoeira Loquinhas Bakurikukua(02).tif",
        "image/tiff",
        "https://thumb.wikimedia.org/wikipedia/commons/thumb/d/d4/Cachoeira.tif/lossy-page1-960px-Cachoeira.tif.jpg",
    )
    assert not _is_valid_travel_photo(
        "File:Cerberodon_viridis.tif",
        "image/tiff",
        "https://thumb.wikimedia.org/wikipedia/commons/thumb/8/89/Cerberodon_viridis.tif/lossy-page1-1280px-Cerberodon_viridis.tif.jpg",
    )
    # SVG, GIF, PNG
    assert not _is_valid_travel_photo("File:Map.svg", "image/svg+xml", "https://upload.wikimedia.org/map.svg.png")
    assert not _is_valid_travel_photo("File:Banner.png", "image/png", "https://upload.wikimedia.org/banner.png")

    # JPEG autêntico de viagem deve ser aceito
    assert _is_valid_travel_photo(
        "File:PARNA da Chapada dos Veadeiros.jpg",
        "image/jpeg",
        "https://thumb.wikimedia.org/wikipedia/commons/thumb/6/62/PARNA.jpg/1280px-PARNA.jpg",
    )


def test_is_image_url_live():
    from app.services.images import is_image_url_live

    # URL vazia ou inválida deve falhar de imediato
    assert not is_image_url_live("")
    assert not is_image_url_live("not-a-url")
    assert not is_image_url_live("ftp://invalid.com/img.jpg")


def test_quality_gate_detection_and_augmentation():
    from app.services.ai import check_quality_gate, ensure_quality_gate

    incomplete_text = "# Destino Exemplo\n\nTexto informativo geral sem tabelas nem faq."
    gate = check_quality_gate(incomplete_text)
    assert gate["valid"] is False
    assert gate["has_itinerary"] is False
    assert gate["has_budget"] is False
    assert gate["has_faq"] is False

    fixed_text = ensure_quality_gate(incomplete_text, title="Destino Exemplo")
    fixed_gate = check_quality_gate(fixed_text)
    assert fixed_gate["valid"] is True
    assert fixed_gate["has_itinerary"] is True
    assert fixed_gate["has_budget"] is True
    assert fixed_gate["has_faq"] is True
    assert fixed_gate["faq_count"] >= 3


def test_contextual_trip_kits():
    from app.services.ai import get_contextual_kit

    beach_kit = get_contextual_kit("Praia de Jericoacoara", ["litoral", "nordeste"])
    assert len(beach_kit) == 3
    assert any("neoprene" in k["query"].lower() or "aquatica" in k["query"].lower() for k in beach_kit)

    trail_kit = get_contextual_kit("Trilha na Chapada Diamantina", ["ecoturismo", "montanha"])
    assert len(trail_kit) == 3
    assert any("mochila" in k["query"].lower() or "bastao" in k["query"].lower() for k in trail_kit)

    cold_kit = get_contextual_kit("Inverno em Gramado e Canela", ["frio", "sul"])
    assert len(cold_kit) == 3
    assert any("termica" in k["query"].lower() or "gorro" in k["query"].lower() for k in cold_kit)

    urban_kit = get_contextual_kit("Centro Histórico de São Paulo", ["cultura", "gastronomia"])
    assert len(urban_kit) == 3
    assert any("power bank" in k["query"].lower() or "mochila" in k["query"].lower() for k in urban_kit)


def test_keyword_cannibalization_prevention(mocker):
    from app.database import SessionLocal
    from app.models import Post
    from app.routers.generate import find_cannibalizing_post
    from app.services import ai as ai_module

    db = SessionLocal()
    try:
        existing = Post(
            title="Roteiro Completo de 3 Dias em Fernando de Noronha",
            slug="roteiro-completo-3-dias-fernando-de-noronha",
            content="# Noronha\n\n" + ("x" * 400),
            summary="Resumo",
            status="published",
        )
        db.add(existing)
        db.commit()

        # Tema com sobreposição excessiva de palavras-chave
        cannibal = find_cannibalizing_post(db, "Roteiro em Fernando de Noronha Dicas")
        assert cannibal is not None
        assert cannibal.id == existing.id

        # Tema com palavras distintas não deve canibalizar
        different = find_cannibalizing_post(db, "Mergulho e Vida Marinha em Alagoas")
        assert different is None

        # Testa endpoint HTTP /generate/post rejeitando com 409
        mocker.patch.object(
            ai_module.ai_service, "settings", SimpleNamespace(ai_api_key="k", ai_model="m")
        )
        r = client.post(
            "/generate/post",
            json={"topic": "Roteiro em Fernando de Noronha Dicas"},
            headers={"Authorization": "Bearer teste123"},
        )
        assert r.status_code == 409
        assert "canibalização" in r.json()["detail"].lower()

        # Com force=True, deve permitir a geração
        fake_post = {
            "title": "Novo Post de Noronha",
            "meta_title": "Noronha",
            "meta_description": "desc",
            "summary": "resumo",
            "content": "# Noronha\n\n" + ("y" * 400),
            "keywords": ["noronha"],
            "tags": ["praia"],
            "image_prompt": "noronha",
        }
        mocker.patch.object(ai_module.ai_service, "generate_travel_post", return_value=fake_post)
        r_forced = client.post(
            "/generate/post?force=true",
            json={"topic": "Roteiro em Fernando de Noronha Dicas"},
            headers={"Authorization": "Bearer teste123"},
        )
        assert r_forced.status_code == 201

    finally:
        db.rollback()
        db.query(Post).filter(Post.slug.like("%noronha%")).delete()
        db.commit()
        db.close()


def test_seasonal_travel_topics():
    from app.services.trends import get_seasonal_topics

    summer = get_seasonal_topics(1)
    assert any("praias" in t or "maragogi" in t or "verao" in t for t in summer)

    autumn = get_seasonal_topics(5)
    assert any("historicas" in t or "vinhedos" in t or "bonito" in t for t in autumn)

    winter = get_seasonal_topics(7)
    assert any("gramado" in t or "campos do jordao" in t or "inverno" in t for t in winter)

    spring = get_seasonal_topics(10)
    assert any("veadeiros" in t or "iguacu" in t or "jalapao" in t for t in spring)


def test_biome_contextualized_pubmed(mocker):
    from app.services import research as research_module

    captured_urls = []

    def fake_http_get_json(url, timeout=4.0):
        captured_urls.append(url)
        return {"esearchresult": {"idlist": []}}

    mocker.patch.object(research_module, "http_get_json", side_effect=fake_http_get_json)

    # Trilha/montanha deve focar em altitude e hipotermia
    research_module.research_pubmed("Serra da Mantiqueira", ["montanha", "trilha"])
    assert len(captured_urls) == 1
    assert "altitude" in captured_urls[0].lower() or "hypothermia" in captured_urls[0].lower()

    # Praia/mergulho deve focar em mar e descompressao/afogamento
    research_module.research_pubmed("Fernando de Noronha", ["praia", "mergulho"])
    assert len(captured_urls) == 2
    assert "marine" in captured_urls[1].lower() or "decompression" in captured_urls[1].lower()


def test_memory_topics_purge(tmp_path):
    from app.services.memory import MemoryManager, MAX_TOPICS_KEPT

    mem = MemoryManager(path=str(tmp_path / "memory.json"))
    mem.data = {"topics": {}}
    # Cria 35 tópicos artificiais com datas sequenciais
    for i in range(35):
        key = f"topico {i}"
        mem.data["topics"][key] = {
            "titles": [{"title": f"Titulo {i}", "slug": f"slug-{i}", "when": f"2026-01-{i+1:02d}T10:00:00"}],
            "facts": [],
            "category": None,
        }

    assert len(mem.data["topics"]) == 35
    mem._purge_old_topics()
    assert len(mem.data["topics"]) == MAX_TOPICS_KEPT
    # Os tópicos mais recentes (índices 10 a 34) devem ser preservados
    assert "topico 34" in mem.data["topics"]
    assert "topico 0" not in mem.data["topics"]

