import json
import os
from pathlib import Path
from uuid import uuid4

from fastapi.testclient import TestClient
import pytest
from pydantic import ValidationError
from psycopg import sql

from app.adapters import ManifestAdapter
from app.contracts import Entry, SourceConfig
from app.main import app
from app.matching import match
from app.repository import connect, migrate, snapshot
from app.worker import sync

FEEDS = Path(__file__).resolve().parents[1] / "feeds"


def entry(ext="a", **changes):
    data = dict(external_id=ext,title="Кленовый лес",aliases=["Клёновый лес","Maple Forest"],year=2020,kind="Сериал")
    return Entry.model_validate(data | changes)


def test_id_alias_and_collision():
    base=entry(ids={"mal":"42"})
    other=entry("b",title="MAPLE FOREST",aliases=[])
    assert match(other,[("x",base)])=="x"
    assert match(other,[("x",base),("y",entry("c"))]) is None
    assert match(entry("b",ids={"mal":"90"}),[("x",base)]) is None
    assert match(entry("b",title="Другой тайтл",aliases=[],ids={"mal":"42"}),[("x",base)])=="x"
    assert match(entry("b",year=2021),[("x",base)]) is None


def test_manifest_contract(tmp_path):
    path = tmp_path/"data.json"
    config = SourceConfig(id="x", name="X", type="metadata", location=str(path))
    adapter = ManifestAdapter(config)
    path.write_text(json.dumps({"version":1,"items":[entry().model_dump()]}),encoding="utf8")
    batch=adapter.get_catalog()
    assert adapter.search_anime(batch,"клёновый maple")[0].external_id=="a"
    assert adapter.get_anime_details(batch,"none") is None
    assert adapter.get_seasons(batch.entries[0])==[]
    path.write_text(json.dumps({"version":1,"items":[entry().model_dump()]*2}),encoding="utf8")
    with pytest.raises(ValidationError):
        adapter.get_catalog()
    with pytest.raises(ValidationError):
        entry(episodes=[{"season":1,"number":1,"media":[{"id":"x","studio_id":"x","studio":"X","url":"file:///home/clip.mp4"}]}])


@pytest.fixture
def database(monkeypatch):
    root = os.getenv("ENGAWA_TEST_DATABASE_URL")
    if not root:
        pytest.skip("configure ENGAWA_TEST_DATABASE_URL for PostgreSQL integration")
    schema = "test_"+uuid4().hex
    with connect(root) as admin:
        admin.execute(sql.SQL("CREATE SCHEMA {}").format(sql.Identifier(schema)))
        dsn = root + ("&" if "?" in root else "?") + "options=-csearch_path%3D" + schema
        monkeypatch.setenv("DATABASE_URL",dsn)
        try:
            with connect(dsn) as db:
                migrate(db)
            yield dsn
        finally:
            admin.execute(sql.SQL("DROP SCHEMA {} CASCADE").format(sql.Identifier(schema)))


def test_project_sources_episodes_and_http_cache(database,tmp_path):
    (tmp_path/"metadata.json").write_bytes((FEEDS/"editorial.json").read_bytes())
    (tmp_path/"reel.json").write_bytes((FEEDS/"reel.json").read_bytes())
    sources=[s for s in json.loads((FEEDS/"sources.json").read_bytes()) if s.get("adapter","manifest")=="manifest"]
    sources[0]["location"]="metadata.json"
    manifest=tmp_path/"sources.json"
    # Accurately model two providers and multiple studios without making any test network requests.
    extra={"version":1,"items":[entry("feed",title="After Dusk",ids={"engawa":"reel"},episodes=[{"season":1,"number":1,"media":[
      {"id":"ru-720","studio_id":"voices-x","studio":"Тестовая команда","url":"https://videos.example.invalid/one.mp4","quality":"720p"}]},
      {"season":1,"number":3}]).model_dump()]}
    third=tmp_path/"third.json"
    third.write_text(json.dumps(extra),encoding="utf8")
    sources.append({"id":"third","name":"Test origin","type":"video","location":"third.json"})
    manifest.write_text(json.dumps(sources),encoding="utf8")
    assert sync(database,manifest)
    client=TestClient(app)
    assert client.get("/healthz").status_code==200
    response=client.get("/v1/catalog")
    assert response.status_code==200
    item=next(x for x in response.json()["items"] if x["id"]=="engawa-reel")
    ep=item["seasons"][0]["episodes"]
    assert [x["number"] for x in ep]==[1,3]
    assert [x["studio"] for x in ep[0]["media"]]==["Engawa","Тестовая команда"]
    assert ep[1]["media"]==[]
    tag=response.headers["etag"]
    assert sync(database,manifest)
    assert client.get("/v1/catalog",headers={"If-None-Match":tag}).status_code==304
    third.unlink()
    assert sync(database,manifest)
    updated=client.get("/v1/catalog",headers={"If-None-Match":tag})
    assert updated.status_code==200
    assert {s["id"]:s["status"] for s in updated.json()["sources"]}["third"]=="error"
    # Disabling an entry removes its media, and other sources continue to serve content.
    sources[-1]["enabled"]=False
    manifest.write_text(json.dumps(sources),encoding="utf8")
    assert sync(database,manifest)
    with connect(database) as db:
        assert db.execute("SELECT count(*) AS n FROM episode_media").fetchone()["n"]==1
        assert len(snapshot(db)["items"])==2
    third.write_text(json.dumps(extra),encoding="utf8")
    sources[-1]["enabled"]=True
    manifest.write_text(json.dumps(sources),encoding="utf8")
    assert sync(database,manifest)
    with connect(database) as db:
        assert db.execute("SELECT count(*) AS n FROM episode_media").fetchone()["n"]==2


def test_catalog_rejects_concurrent_import_and_survives_invalid_then_empty_manifest(database, tmp_path):
    from app.repository import LOCK

    config = tmp_path / "sources.json"
    data = tmp_path / "metadata.json"
    config.write_text(json.dumps([{"id":"one","name":"One","type":"metadata","location":"metadata.json"}]), encoding="utf8")
    data.write_text(json.dumps({"version":1,"items":[entry().model_dump()]}), encoding="utf8")
    with connect(database) as db:
        db.execute("SELECT pg_advisory_lock(%s)", (LOCK,))
        assert not sync(database, config)
        assert snapshot(db)["items"] == []
    assert sync(database, config)
    data.write_text("{invalid", encoding="utf8")
    assert sync(database, config)
    client = TestClient(app)
    failed = client.get("/v1/catalog").json()
    assert len(failed["items"]) == 1
    assert failed["sources"][0]["status"] == "error"
    data.write_text('{"version":1,"items":[]}', encoding="utf8")
    assert sync(database, config)
    recovered = client.get("/v1/catalog").json()
    assert recovered["items"] == []
    assert recovered["sources"][0]["status"] == "healthy"
