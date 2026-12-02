from abc import ABC, abstractmethod
from dataclasses import dataclass
from hashlib import sha256
from pathlib import Path
import unicodedata

import httpx
from pydantic import TypeAdapter

from .contracts import Entry, Episode, Manifest, Media, SourceConfig, https

MAX_BYTES = 12 * 1024 * 1024


def normalize(text: str) -> str:
    chars = (c if c.isalnum() else " " for c in unicodedata.normalize("NFKC", text).casefold().replace("ё", "е"))
    return " ".join("".join(chars).split())


@dataclass(frozen=True)
class Batch:
    marker: str
    digest: str
    entries: list[Entry]


class SourceAdapter(ABC):
    @abstractmethod
    def get_catalog(self, marker: str = "") -> Batch | None:
        """Return a validated complete snapshot, or None when unmodified."""

    def search_anime(self, batch: Batch, query: str) -> list[Entry]:
        terms = normalize(query).split()
        return [v for v in batch.entries if all(t in normalize(" ".join([v.title, v.original_title, *v.aliases])) for t in terms)]

    def get_anime_details(self, batch: Batch, key: str) -> Entry | None:
        return next((item for item in batch.entries if item.external_id == key), None)

    def get_seasons(self, entry: Entry) -> list[int]:
        return sorted({ep.season for ep in entry.episodes})

    def get_episodes(self, entry: Entry, season: int) -> list[Episode]:
        return sorted((ep for ep in entry.episodes if ep.season == season), key=lambda ep: ep.number)

    def get_audio_versions(self, episode: Episode) -> list[tuple[str, str, str]]:
        return sorted({(m.studio_id, m.language, m.version) for m in episode.media})

    def get_playback_options(self, episode: Episode) -> list[Media]:
        return list(episode.media)

    def check_availability(self) -> bool:
        """Check whether a valid index is reachable, not whether every video plays."""
        return self.get_catalog() is not None


class ManifestAdapter(SourceAdapter):
    def __init__(self, config: SourceConfig):
        self.config = config

    def get_catalog(self, marker="") -> Batch | None:
        location = self.config.location
        if "://" in location:
            https(location)
            headers = {"Accept": "application/json", "User-Agent": "Engawa-Catalog/0.1"}
            if marker:
                headers["If-None-Match"] = marker
            with httpx.stream("GET", location, headers=headers, follow_redirects=False, timeout=12) as response:
                if response.status_code == 304:
                    return None
                response.raise_for_status()
                buffer = bytearray()
                for chunk in response.iter_bytes(65536):
                    buffer.extend(chunk)
                    if len(buffer) > MAX_BYTES:
                        raise ValueError("manifest is too large")
                data = bytes(buffer)
                marker = response.headers.get("etag", "")[:512]
        else:
            with Path(location).open("rb") as file:
                data = file.read(MAX_BYTES + 1)
            if len(data) > MAX_BYTES:
                raise ValueError("manifest is too large")
            marker = ""
        digest = sha256(data).hexdigest()
        entries = Manifest.model_validate_json(data).items
        if self.config.type == "metadata" and any(e.media for t in entries for e in t.episodes):
            raise ValueError("metadata adapters cannot supply episode media")
        if self.config.id != "engawa-reel" and any(m.url == "engawa:reel" for t in entries for e in t.episodes for m in e.media):
            raise ValueError("the demo reference is reserved to the built-in source")
        return Batch(marker, digest, entries)


def read_sources(path: Path) -> list[SourceConfig]:
    sources = TypeAdapter(list[SourceConfig]).validate_json(path.read_bytes())
    if len({s.id for s in sources}) != len(sources):
        raise ValueError("source IDs must be unique")
    for source in sources:
        if "://" not in source.location:
            source.location = str(path.parent / source.location)
    return sources
