CREATE TABLE sources (
  id text PRIMARY KEY, name text NOT NULL, source_type text NOT NULL CHECK(source_type IN ('metadata','video')),
  enabled boolean NOT NULL, priority integer NOT NULL, status text NOT NULL DEFAULT 'pending',
  last_sync timestamptz, last_error text, marker text NOT NULL DEFAULT '', digest text NOT NULL DEFAULT ''
);
CREATE TABLE anime (
  id text PRIMARY KEY, body jsonb NOT NULL DEFAULT '{}', created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE source_entries (
  source_id text REFERENCES sources(id) ON DELETE CASCADE, external_id text NOT NULL,
  anime_id text NOT NULL REFERENCES anime(id) ON DELETE CASCADE, body jsonb NOT NULL,
  PRIMARY KEY(source_id,external_id)
);
CREATE INDEX source_entries_anime ON source_entries(anime_id);
CREATE TABLE anime_titles (
  anime_id text REFERENCES anime(id) ON DELETE CASCADE, title text NOT NULL, PRIMARY KEY(anime_id,title)
);
CREATE TABLE studios (id text PRIMARY KEY, name text NOT NULL);
CREATE TABLE seasons (anime_id text REFERENCES anime(id) ON DELETE CASCADE, number integer CHECK(number >= 0), PRIMARY KEY(anime_id,number));
CREATE TABLE episodes (
  anime_id text, season integer, number integer CHECK(number > 0), title text NOT NULL,
  PRIMARY KEY(anime_id,season,number), FOREIGN KEY(anime_id,season) REFERENCES seasons(anime_id,number) ON DELETE CASCADE
);
CREATE TABLE audio_versions (
  id text PRIMARY KEY, anime_id text NOT NULL REFERENCES anime(id) ON DELETE CASCADE,
  studio_id text NOT NULL REFERENCES studios(id), source_id text NOT NULL REFERENCES sources(id),
  language text NOT NULL, version text NOT NULL, UNIQUE(id,anime_id,source_id),
  UNIQUE(anime_id,studio_id,source_id,language,version)
);
CREATE TABLE episode_media (
  anime_id text, season integer, number integer, source_id text REFERENCES sources(id), id text,
  audio_id text NOT NULL, url text NOT NULL, quality text NOT NULL, kind text NOT NULL CHECK(kind IN ('file','hls','dash')),
  PRIMARY KEY(anime_id,season,number,source_id,id),
  FOREIGN KEY(anime_id,season,number) REFERENCES episodes(anime_id,season,number) ON DELETE CASCADE,
  FOREIGN KEY(audio_id,anime_id,source_id) REFERENCES audio_versions(id,anime_id,source_id) ON DELETE CASCADE
);
CREATE INDEX episode_media_audio ON episode_media(audio_id);
CREATE TABLE sync_events(
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, source_id text NOT NULL REFERENCES sources(id),
  status text NOT NULL, message text NOT NULL DEFAULT '', created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX sync_events_created ON sync_events(created_at DESC);
