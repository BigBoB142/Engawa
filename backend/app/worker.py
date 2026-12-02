import argparse
import logging
import os
from pathlib import Path
import time

import httpx
from pydantic import ValidationError

from .adapters import ManifestAdapter, read_sources
from .morevna import MorevnaAdapter
from .repository import LOCK, apply_batch, connect, log_source, migrate, register_source, reproject_source

DEFAULT_SOURCES = Path(__file__).resolve().parents[1] / "feeds" / "sources.json"
logger = logging.getLogger("engawa.sync")


def sync(dsn: str, source_path: Path):
    configured = read_sources(source_path)
    with connect(dsn) as db:
        if not db.execute("SELECT pg_try_advisory_lock(%s) AS ok", (LOCK,)).fetchone()["ok"]:
            return False
        ids = [s.id for s in configured]
        with db.transaction():
            for row in db.execute("SELECT id FROM sources WHERE enabled AND NOT (id=ANY(%s::text[]))", (ids,)):
                db.execute("UPDATE sources SET enabled=false WHERE id=%s", (row["id"],))
                log_source(db,row["id"],"disabled")
                reproject_source(db,row["id"])
        for source in sorted(configured,key=lambda s:(s.type!="metadata",-s.priority,s.id)):
            try:
                with db.transaction():
                    before = db.execute("SELECT * FROM sources WHERE id=%s", (source.id,)).fetchone()
                    register_source(db,source)
                    if before and any(before[k]!=getattr(source,f) for k,f in (("enabled","enabled"),("name","name"),("priority","priority"),("source_type","type"))):
                        reproject_source(db, source.id)
                    if not source.enabled:
                        log_source(db,source.id,"disabled")
                if not source.enabled:
                    continue
                adapter = MorevnaAdapter() if source.adapter == "morevna" else ManifestAdapter(source)
                batch = adapter.get_catalog(before["marker"] if before else "")
                with db.transaction():
                    if batch and (not before or batch.digest!=before["digest"]):
                        apply_batch(db,source,batch)
                        log_source(db,source.id,"healthy")
                    elif not before or before["status"]!="healthy":
                        log_source(db,source.id,"healthy")
            except Exception as err:
                # Upstream exception text can contain credentials or a signed URL; don't expose it.
                detail = ("Некорректный каталог источника." if isinstance(err,(ValidationError,ValueError)) else
                          "Источник недоступен." if isinstance(err,(OSError,httpx.HTTPError)) else
                          "Ошибка импорта каталога.")
                logger.warning("source %s: %s",source.id,type(err).__name__)
                log_source(db,source.id,"error",detail)
        return True


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--once",action="store_true")
    parser.add_argument("--migrate",action="store_true")
    args = parser.parse_args()
    logging.basicConfig(level=logging.INFO,format="%(asctime)s %(levelname)s %(message)s")
    dsn = os.environ["DATABASE_URL"]
    path = Path(os.getenv("ENGAWA_SOURCES", str(DEFAULT_SOURCES)))
    interval = max(30,int(os.getenv("ENGAWA_SYNC_SECONDS","900")))
    with connect(dsn) as db:
        migrate(db)
    if args.migrate:
        return
    while True:
        try:
            sync(dsn,path)
        except Exception as err:
            if args.once:
                raise
            logger.error("sync cycle failed: %s", type(err).__name__)
        if args.once:
            break
        time.sleep(interval)


if __name__=="__main__":
    main()
