from hashlib import sha256
import re
from typing import Annotated
import json
import os

from fastapi import FastAPI, Header, HTTPException, Response
from psycopg import Error

from . import __version__
from .repository import connect, snapshot

app = FastAPI(title="Engawa Catalog", version=__version__)

_ENTITY_TAGS = re.compile(r'(?:W/)?"[!\x23-\x7e\x80-\xff]*"')

def matches_etag(header: str, current: str) -> bool:
    header = header.strip()
    if header == "*":
        return True
    match = False
    while header:
        token = _ENTITY_TAGS.match(header)
        if not token:
            return False
        match |= token.group(0).removeprefix("W/") == current
        header = header[token.end():].lstrip()
        if not header:
            return match
        if not header.startswith(","):
            return False
        header = header[1:].lstrip()
    return False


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
    if if_none_match and matches_etag(if_none_match, tag):
        return Response(status_code=304,headers=headers)
    return Response(body,media_type="application/json",headers=headers)
