from collections import defaultdict
from pathlib import Path
from uuid import NAMESPACE_URL, uuid5

import psycopg
from psycopg.rows import dict_row
from psycopg.types.json import Jsonb

from .contracts import Entry, SourceConfig
from .matching import match

LOCK = 12601201


def connect(dsn: str):
    return psycopg.connect(dsn, row_factory=dict_row, autocommit=True, connect_timeout=5)


def migrate(db):
    with db.transaction():
        db.execute("SELECT pg_advisory_xact_lock(%s)", (LOCK,))
        db.execute("CREATE TABLE IF NOT EXISTS schema_migrations (name text PRIMARY KEY, applied_at timestamptz NOT NULL DEFAULT now())")
        applied = {r["name"] for r in db.execute("SELECT name FROM schema_migrations")}
        for path in sorted((Path(__file__).resolve().parents[1] / "migrations").glob("*.sql")):
            if path.name not in applied:
                db.execute(path.read_text(encoding="utf-8"))
                db.execute("INSERT INTO schema_migrations(name) VALUES(%s)", (path.name,))


def register_source(db, s: SourceConfig) -> dict:
    return db.execute("""
        INSERT INTO sources(id,name,source_type,enabled,priority) VALUES(%s,%s,%s,%s,%s)
        ON CONFLICT(id) DO UPDATE SET name=excluded.name, source_type=excluded.source_type,
             enabled=excluded.enabled, priority=excluded.priority RETURNING *
    """, (s.id, s.name, s.type, s.enabled, s.priority)).fetchone()


def log_source(db, source: str, status: str, message: str = ""):
    prior = db.execute("SELECT status,last_error FROM sources WHERE id=%s", (source,)).fetchone()
    db.execute("UPDATE sources SET status=%s,last_error=%s,last_sync=CASE WHEN %s='healthy' THEN now() ELSE last_sync END WHERE id=%s",
               (status, message or None, status, source))
    if prior["status"] != status or (prior["last_error"] or "") != message:
        db.execute("INSERT INTO sync_events(source_id,status,message) VALUES(%s,%s,%s)", (source,status,message))


def project(db, key: str):
    records = db.execute("""
        SELECT se.body, s.id, s.name FROM source_entries se JOIN sources s ON s.id=se.source_id
        WHERE se.anime_id=%s AND s.enabled
        ORDER BY s.source_type='metadata' DESC, s.priority DESC, s.id, se.external_id
    """, (key,)).fetchall()
    db.execute("DELETE FROM anime_titles WHERE anime_id=%s", (key,))
    db.execute("DELETE FROM seasons WHERE anime_id=%s", (key,))
    db.execute("DELETE FROM audio_versions WHERE anime_id=%s", (key,))
    if not records:
        # Retain identity and source markers where a feed is temporarily disabled.
        db.execute("UPDATE anime SET body='{}',updated_at=now() WHERE id=%s", (key,))
        return
    entries = [(r, Entry.model_validate(r["body"])) for r in records]
    head = entries[0][1]
    fields = ("original_title","description","year","status","poster","banner")
    best = {k: next((getattr(e,k) for _,e in entries if getattr(e,k)), getattr(head,k)) for k in fields}
    aliases = list(dict.fromkeys(v for _,e in entries for v in (e.title,e.original_title,*e.aliases) if v))
    genres = list(dict.fromkeys(v for _,e in entries for v in e.genres))
    for title in aliases:
        db.execute("INSERT INTO anime_titles VALUES(%s,%s)", (key,title))
    groups = defaultdict(list)
    for source, entry in entries:
        for ep in entry.episodes:
            groups[(ep.season,ep.number)].append((source, ep))
    seasons = {}
    for (season,no), attested in sorted(groups.items()):
        if season not in seasons:
            seasons[season]=[]
            db.execute("INSERT INTO seasons VALUES(%s,%s)", (key,season))
        title = next((ep.title for _,ep in attested if ep.title), "")
        db.execute("INSERT INTO episodes VALUES(%s,%s,%s,%s)", (key,season,no,title))
        media = []
        for source, ep in attested:
            for item in ep.media:
                stable = [key,item.studio_id,source["id"],item.language,item.version]
                audio = str(uuid5(NAMESPACE_URL, repr(stable)))
                db.execute("INSERT INTO studios VALUES(%s,%s) ON CONFLICT(id) DO NOTHING", (item.studio_id,item.studio))
                db.execute("INSERT INTO audio_versions VALUES(%s,%s,%s,%s,%s,%s) ON CONFLICT(id) DO NOTHING",
                           (audio,*stable))
                db.execute("INSERT INTO episode_media VALUES(%s,%s,%s,%s,%s,%s,%s,%s,%s)",
                           (key,season,no,source["id"],item.id,audio,item.url,item.quality,item.kind))
                media.append(dict(id=source["id"]+":"+item.id, studio=item.studio, source=source["name"],
                                  version=item.version, url=item.url, quality=item.quality, language=item.language))
        ep_id = "reel" if key == "engawa-reel" and (season,no) == (1,1) else f"s{season}e{no}"
        seasons[season].append(dict(id=ep_id,number=no,title=title,media=media))
    body = dict(id=key,title=head.title,originalTitle=best["original_title"],description=best["description"], year=best["year"],
                type=head.kind,status=best["status"],poster=best["poster"],banner=best["banner"],genres=genres,
                aliases=aliases,seasons=[dict(number=n, episodes=eps) for n,eps in seasons.items()])
    db.execute("UPDATE anime SET body=%s,updated_at=now() WHERE id=%s", (Jsonb(body),key))


def apply_batch(db, source: SourceConfig, batch):
    prior = {r["external_id"]: r for r in db.execute(
        "SELECT external_id,anime_id,body FROM source_entries WHERE source_id=%s", (source.id,))}
    others = [(r["anime_id"],Entry.model_validate(r["body"])) for r in db.execute(
        "SELECT anime_id,body FROM source_entries WHERE source_id<>%s", (source.id,))]
    affected = set()
    assigned = set()
    for v in batch.entries:
        body = v.model_dump(mode="json")
        saved = prior.pop(v.external_id,None)
        preferred = ("engawa-reel" if v.ids.get("engawa") == "reel" and source.id in {"engawa-editorial","engawa-reel"} else
                     "mal:"+v.ids["mal"] if "mal" in v.ids else None)
        canonical = match(v, others)
        if saved and canonical and saved["anime_id"] != canonical:
            raise ValueError("existing source identity conflicts with another canonical title")
        found = saved["anime_id"] if saved else canonical
        if not found:
            found = preferred or "engawa:"+uuid5(NAMESPACE_URL, source.id+":"+v.external_id).hex
            if db.execute("SELECT 1 FROM source_entries WHERE anime_id=%s", (found,)).fetchone():
                raise ValueError("duplicate canonical title inside source")
        if found in assigned:
            raise ValueError("multiple entries from the same source match the same anime")
        assigned.add(found)
        if not saved or saved["body"] != body:
            db.execute("INSERT INTO anime(id) VALUES(%s) ON CONFLICT DO NOTHING", (found,))
            db.execute("""
                INSERT INTO source_entries(source_id,external_id,anime_id,body) VALUES(%s,%s,%s,%s)
                ON CONFLICT(source_id,external_id) DO UPDATE SET anime_id=excluded.anime_id,body=excluded.body
            """, (source.id,v.external_id,found,Jsonb(body)))
            affected.add(found)
    for external_id, value in prior.items():
        db.execute("DELETE FROM source_entries WHERE source_id=%s AND external_id=%s", (source.id,external_id))
        affected.add(value["anime_id"])
    reproject_source(db, source.id, affected, include_all=False)
    db.execute("UPDATE sources SET marker=%s,digest=%s WHERE id=%s", (batch.marker,batch.digest,source.id))


def reproject_source(db, source_id: str, extra=(), include_all=True):
    affected = set(extra)
    if include_all:
        affected.update(r["anime_id"] for r in db.execute("SELECT DISTINCT anime_id FROM source_entries WHERE source_id=%s", (source_id,)))
    for key in sorted(affected):
        project(db,key)


def snapshot(db):
    with db.transaction():
        db.execute("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        items = [r["body"] for r in db.execute("SELECT body FROM anime WHERE body <> '{}' ORDER BY body->>'title',id")]
        sources = [dict(id=r["id"],name=r["name"],type=r["source_type"],status=r["status"],error=r["last_error"],
                        updatedAt=r["last_sync"].isoformat() if r["last_sync"] else None)
                   for r in db.execute("SELECT * FROM sources ORDER BY priority DESC,id")]
    return dict(items=items,sources=sources)
