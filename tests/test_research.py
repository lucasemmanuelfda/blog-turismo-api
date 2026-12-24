"""Testes para o serviço de pesquisa complementar (PubMed e NewsAPI)."""
from unittest.mock import patch

from app.services import research


def test_research_wikidata_and_nominatim_grounding(mocker):
    from app.services import research as res_mod

    mocker.patch.object(
        res_mod,
        "http_get_json",
        side_effect=[
            {"search": [{"id": "Q597", "label": "Lisboa", "description": "capital de Portugal"}]},
            [{"lat": "38.7223", "lon": "-9.1393", "display_name": "Lisboa, Portugal"}],
        ],
    )
    wd_line, wd_url = res_mod.research_wikidata("Lisboa")
    assert "Q597" in wd_line
    assert wd_url == "https://www.wikidata.org/wiki/Q597"

    osm_line, osm_url, coords = res_mod.research_nominatim("Lisboa")
    assert "38.7223,-9.1393" == coords
    assert "OpenStreetMap" in osm_line
    assert osm_url.startswith("https://www.openstreetmap.org/")


def test_research_pubmed_empty_topic():
    assert research.research_pubmed("") == []
    assert research.research_pubmed("   ") == []


def test_research_pubmed_success():
    fake_esearch = {
        "esearchresult": {"idlist": ["12345"]}
    }
    fake_esummary = {
        "result": {
            "12345": {"title": "Altitude sickness prevention in Andes."}
        }
    }

    with patch("app.services.research.http_get_json", side_effect=[fake_esearch, fake_esummary]):
        res = research.research_pubmed("machu picchu")
        assert len(res) == 1
        assert "[Evidência PubMed] Altitude sickness prevention in Andes" in res[0]


def test_research_pubmed_handles_network_failure():
    with patch("app.services.research.http_get_json", side_effect=TimeoutError("Connection timed out")):
        res = research.research_pubmed("machu picchu")
        assert res == []
