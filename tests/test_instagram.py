import os
from datetime import timedelta
from types import SimpleNamespace
from unittest.mock import MagicMock, patch

os.environ.setdefault("DATABASE_URL", "sqlite:///./test_blog.db")
os.environ.setdefault("ADMIN_KEY", "teste123")
os.environ["ADMIN_PASSWORD_HASH"] = ""

from fastapi.testclient import TestClient  # noqa: E402

from app.config import get_settings  # noqa: E402
from app.database import Base, SessionLocal, engine  # noqa: E402
from app.main import app  # noqa: E402
from app.models import Post  # noqa: E402
from app.timeutil import utcnow  # noqa: E402

client = TestClient(app)


def setup_function():
    Base.metadata.drop_all(bind=engine)
    Base.metadata.create_all(bind=engine)
    get_settings.cache_clear()


def teardown_function():
    get_settings.cache_clear()


def _admin_headers() -> dict[str, str]:
    settings = get_settings()
    return {"Authorization": f"Bearer {settings.admin_key}"}


def test_publish_instagram_requires_auth():
    res = client.post("/posts/publish-instagram")
    assert res.status_code == 401


def test_publish_instagram_skipped_when_unconfigured(monkeypatch):
    monkeypatch.setenv("IG_USER_ID", "")
    monkeypatch.setenv("IG_ACCESS_TOKEN", "")
    get_settings.cache_clear()

    res = client.post("/posts/publish-instagram", headers=_admin_headers())
    assert res.status_code == 200
    assert res.json() == {"status": "skipped", "reason": "instagram_not_configured"}


def test_publish_instagram_skips_non_https_and_picks_eligible(monkeypatch):
    monkeypatch.setenv("IG_USER_ID", "123456")
    monkeypatch.setenv("IG_ACCESS_TOKEN", "fake-token")
    get_settings.cache_clear()

    now = utcnow()
    db = SessionLocal()
    post_bad_img = Post(
        title="Post Sem Imagem HTTPS",
        slug="post-sem-https",
        summary="Resumo",
        content="Conteúdo",
        cover_image="",
        status="published",
        published_at=now,
    )
    post_ok = Post(
        title="Guia de Bonito MS",
        slug="guia-bonito-ms-ig-test",
        summary="Roteiro completo em Bonito.",
        content="Conteúdo detalhado sobre flutuação e cachoeiras.",
        cover_image="https://example.com/bonito.jpg",
        status="published",
        published_at=now - timedelta(hours=1),
    )
    db.add_all([post_bad_img, post_ok])
    db.commit()
    db.refresh(post_ok)
    post_ok_id = post_ok.id
    db.close()

    mock_media = MagicMock(is_success=True)
    mock_media.json.return_value = {"id": "container_1"}
    mock_pub = MagicMock(is_success=True)
    mock_pub.json.return_value = {"id": "ig_post_999"}

    fake_ai = SimpleNamespace(available=False)
    with patch("app.services.instagram.ai_service", fake_ai), patch(
        "app.services.instagram.httpx.Client"
    ) as mock_client_cls:
        mock_client = mock_client_cls.return_value.__enter__.return_value
        mock_client.post.side_effect = [mock_media, mock_pub]

        res = client.post("/posts/publish-instagram", headers=_admin_headers())
        assert res.status_code == 200
        data = res.json()
        assert data == {"status": "published", "post_id": post_ok_id, "ig_post_id": "ig_post_999"}

    res2 = client.post("/posts/publish-instagram", headers=_admin_headers())
    assert res2.status_code == 200
    assert res2.json() == {"status": "skipped", "reason": "no_eligible_post"}


def test_publish_instagram_graph_api_error_returns_502(monkeypatch):
    monkeypatch.setenv("IG_USER_ID", "123456")
    monkeypatch.setenv("IG_ACCESS_TOKEN", "fake-token")
    get_settings.cache_clear()

    db = SessionLocal()
    db.add(
        Post(
            title="Guia de Alter do Chão",
            slug="guia-alter-do-chao",
            summary="Dicas de Alter",
            content="Conteúdo",
            cover_image="https://example.com/alter.jpg",
            status="published",
            published_at=utcnow(),
        )
    )
    db.commit()
    db.close()

    mock_fail = MagicMock(is_success=False, status_code=504, text="Gateway Timeout")
    fake_ai = SimpleNamespace(available=False)
    with patch("app.services.instagram.ai_service", fake_ai), patch(
        "app.services.instagram.httpx.Client"
    ) as mock_client_cls:
        mock_client_cls.return_value.__enter__.return_value.post.return_value = mock_fail

        res = client.post("/posts/publish-instagram", headers=_admin_headers())
        assert res.status_code == 502


def test_generate_ig_caption_includes_post_link(monkeypatch):
    from app.services.instagram import generate_ig_caption

    monkeypatch.setenv("SITE_URL", "https://example-blog.workers.dev/")
    get_settings.cache_clear()

    post = SimpleNamespace(
        title="Chapada dos Veadeiros",
        slug="chapada-dos-veadeiros",
        summary="Roteiro de cachoeiras e trilhas.",
        content="Conteúdo sobre cachoeiras.",
        tags="chapada, natureza",
    )
    expected_url = "https://example-blog.workers.dev/post/chapada-dos-veadeiros/"

    with patch("app.services.instagram.ai_service", SimpleNamespace(available=False)):
        caption = generate_ig_caption(post)
        assert expected_url in caption

    ai_mock = MagicMock(available=True)
    ai_mock._create.return_value.choices = [
        SimpleNamespace(message=SimpleNamespace(content="Legenda gerada pela IA sem link."))
    ]
    with patch("app.services.instagram.ai_service", ai_mock):
        caption = generate_ig_caption(post)
        assert expected_url in caption
        assert "Legenda gerada pela IA" in caption


def test_publish_specific_post_instagram_and_post_read_fields(monkeypatch):
    monkeypatch.setenv("IG_USER_ID", "123456")
    monkeypatch.setenv("IG_ACCESS_TOKEN", "fake-token")
    get_settings.cache_clear()

    db = SessionLocal()
    draft = Post(
        title="Rascunho",
        slug="rascunho-ig",
        summary="Resumo",
        content="Conteúdo",
        cover_image="https://example.com/draft.jpg",
        status="draft",
    )
    no_https = Post(
        title="Sem HTTPS",
        slug="sem-https-ig",
        summary="Resumo",
        content="Conteúdo",
        cover_image="http://example.com/img.jpg",
        status="published",
        published_at=utcnow(),
    )
    eligible = Post(
        title="Fernando de Noronha",
        slug="fernando-de-noronha",
        summary="Praias e mergulho.",
        content="Conteúdo",
        cover_image="https://example.com/noronha.jpg",
        status="published",
        published_at=utcnow(),
    )
    db.add_all([draft, no_https, eligible])
    db.commit()
    db.refresh(draft)
    db.refresh(no_https)
    db.refresh(eligible)
    draft_id, no_https_id, eligible_id = draft.id, no_https.id, eligible.id
    db.close()

    assert client.post(f"/posts/{99999}/publish-instagram", headers=_admin_headers()).status_code == 404
    assert client.post(f"/posts/{draft_id}/publish-instagram", headers=_admin_headers()).status_code == 400
    assert client.post(f"/posts/{no_https_id}/publish-instagram", headers=_admin_headers()).status_code == 400

    mock_media = MagicMock(is_success=True)
    mock_media.json.return_value = {"id": "container_specific"}
    mock_pub = MagicMock(is_success=True)
    mock_pub.json.return_value = {"id": "ig_specific_123"}

    with patch("app.services.instagram.ai_service", SimpleNamespace(available=False)), patch(
        "app.services.instagram.httpx.Client"
    ) as mock_client_cls:
        mock_client = mock_client_cls.return_value.__enter__.return_value
        mock_client.post.side_effect = [mock_media, mock_pub]

        res = client.post(f"/posts/{eligible_id}/publish-instagram", headers=_admin_headers())
        assert res.status_code == 200
        assert res.json() == {
            "status": "published",
            "post_id": eligible_id,
            "ig_post_id": "ig_specific_123",
        }

    post_res = client.get(f"/posts/{eligible_id}")
    assert post_res.status_code == 200
    post_data = post_res.json()
    assert post_data["ig_post_id"] == "ig_specific_123"
    assert post_data["ig_published_at"] is not None
