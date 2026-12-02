CREATE TABLE history(
  key TEXT PRIMARY KEY NOT NULL, title TEXT NOT NULL, media TEXT NOT NULL,
  position REAL NOT NULL CHECK(position >= 0), duration REAL NOT NULL CHECK(duration >= 0),
  completed INTEGER NOT NULL CHECK(completed IN (0,1)), updated_at INTEGER NOT NULL
);
CREATE INDEX history_recent_idx ON history(updated_at DESC);
CREATE TABLE library(
  id TEXT PRIMARY KEY NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('watching','completed','planned','favorite')),
  added_at INTEGER NOT NULL DEFAULT(unixepoch())
);
CREATE TABLE settings(key TEXT PRIMARY KEY NOT NULL,value TEXT NOT NULL);
CREATE TABLE catalog_cache(server TEXT PRIMARY KEY NOT NULL,etag TEXT NOT NULL,body TEXT NOT NULL);
PRAGMA user_version=1;
