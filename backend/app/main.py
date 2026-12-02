from hashlib import sha256
from typing import Annotated
import json
import os

from fastapi import FastAPI, Header, HTTPException, Response
from psycopg import Error

from .repository import connect, snapshot

app = FastAPI(title="Engawa Catalog",version="0.1.0")


def database_url():
    dsn = os.getenv("DATABASE_URL")
    if not dsn:
        raise HTTPException(503,"Database is not configured")
    return dsn


@app.get("/healthz")
def health():
    try:
        with connect(database_url()) as db:
            db.execute("SELECT 1 FROM schema_migrations LIMIT 1")
    except Error:
        raise HTTPException(503,"Database is unavailable") from None
    return {"status":"ok"}


@app.get("/v1/catalog")
def catalog(if_none_match: Annotated[str | None, Header()] = None):
    try:
        with connect(database_url()) as db:
            data = snapshot(db)
    except Error:
        raise HTTPException(503,"Catalog is unavailable") from None
    body = json.dumps(data,ensure_ascii=False,separators=(",",":"),sort_keys=True).encode()
    tag = '"'+sha256(body).hexdigest()+'"'
    headers = {"ETag":tag,"Cache-Control":"no-cache"}
    if if_none_match and ("*" in if_none_match.split(",") or tag in [v.strip().removeprefix("W/") for v in if_none_match.split(",")]):
        return Response(status_code=304,headers=headers)
    return Response(body,media_type="application/json",headers=headers)
