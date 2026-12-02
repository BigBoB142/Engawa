from abc import ABC, abstractmethod
from dataclasses import dataclass
from hashlib import sha256
from pathlib import Path
import unicodedata

from pydantic import TypeAdapter

from .contracts import Entry, Episode, Manifest, Media, SourceConfig, https

from .remote import get_json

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
            response = get_json(location, MAX_BYTES, marker)
            if response.unchanged:
                return None
            data, marker = response.data, response.etag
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
    path = path.resolve(strict=True)
    with path.open("rb") as file:
        data = file.read(1024 * 1024 + 1)
    if len(data) > 1024 * 1024:
        raise ValueError("source config is too large")
    sources = TypeAdapter(list[SourceConfig]).validate_json(data)
    if len({s.id for s in sources}) != len(sources):
        raise ValueError("source IDs must be unique")
    for source in sources:
        if not source.enabled or source.adapter != "manifest":
            continue
        if "://" in source.location:
            https(source.location)
            continue
        relative = Path(source.location)
        candidate = (path.parent / relative).resolve()
        if relative.anchor or not candidate.is_relative_to(path.parent) or candidate.suffix.lower() != ".json":
            raise ValueError("local manifest must be a JSON file inside the config directory")
        source.location = str(candidate)
    return sources
