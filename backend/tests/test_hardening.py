import ipaddress
import json

import pytest
from fastapi.testclient import TestClient

from app.adapters import read_sources
from app.contracts import https
from app.main import app, matches_etag
from app.remote import _public


def test_backend_public_destination_policy():
    assert _public(ipaddress.ip_address("8.8.8.8"))
    for address in ("127.0.0.1", "10.0.0.1", "169.254.1.1", "224.0.0.1", "::1", "fd00::1", "fe80::1", "::ffff:8.8.8.8"):
        assert not _public(ipaddress.ip_address(address))
    assert https("https://media.example.org/list.json") == "https://media.example.org/list.json"
    for url in ("http://example.org", "https://@example.org", "https://example.org:0",
                "https://example.org/#fragment", "https://example.org/a b"):
        with pytest.raises(ValueError):
            https(url)


def test_manifest_locations_confined(tmp_path):
    root = tmp_path / "feeds"
    root.mkdir()
    config = root / "sources.json"
    source = {"id":"one","name":"One","type":"metadata","location":"manifest.json"}
    config.write_text(json.dumps([source]), encoding="utf8")
    assert read_sources(config)[0].location == str(root / "manifest.json")
    for name in ("../manifest.json", str(tmp_path / "manifest.json"), "manifest.txt"):
        config.write_text(json.dumps([source | {"location":name}]), encoding="utf8")
        with pytest.raises(ValueError):
            read_sources(config)


def test_etag_comparison():
    assert matches_etag('W/"fixture"', '"fixture"')
    assert matches_etag('"another,tag", "fixture"', '"fixture"')
    assert matches_etag('*', '"fixture"')
    assert not matches_etag('"other"', '"fixture"')
    assert not matches_etag('W/"fixture", malformed', '"fixture"')
    assert not matches_etag('*, "other"', '"fixture"')


def test_api_missing_and_unreachable_database(monkeypatch):
    client = TestClient(app)
    monkeypatch.delenv("DATABASE_URL", raising=False)
    assert [client.get(route).status_code for route in ("/healthz", "/v1/catalog")] == [503,503]
    monkeypatch.setenv("DATABASE_URL", "postgresql://test@127.0.0.1:1/engawa")
    for route in ("/healthz", "/v1/catalog"):
        result = client.get(route)
        assert result.status_code == 503
        assert "127.0.0.1" not in result.text
