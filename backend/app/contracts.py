from typing import Annotated, Literal
from urllib.parse import urlsplit

from pydantic import BaseModel, Field, StringConstraints, field_validator, model_validator

Ident = Annotated[str, StringConstraints(min_length=1, max_length=90, pattern=r"^[a-zA-Z0-9_.:-]+$")]
Name = Annotated[str, StringConstraints(strip_whitespace=True, min_length=1, max_length=180)]


def https(value: str) -> str:
    if len(value) > 4096 or any(c.isspace() or ord(c) < 33 or ord(c) == 127 for c in value) or chr(92) in value:
        raise ValueError("invalid URL characters")
    parsed = urlsplit(value)
    port = parsed.port
    if (parsed.scheme != "https" or not parsed.hostname or parsed.username is not None
            or parsed.password is not None or parsed.fragment or port == 0):
        raise ValueError("expected HTTPS URL without credentials")
    return value


class Media(BaseModel, extra="forbid"):
    id: Ident
    studio_id: Ident
    studio: Name
    language: str = Field(default="ru", pattern=r"^[a-z]{2,3}$")
    version: Name = "Основная"
    quality: str = Field(default="", max_length=40)
    kind: Literal["file", "hls", "dash"] = "file"
    url: str = Field(max_length=4096)

    @field_validator("url")
    @classmethod
    def video_url(cls, value: str) -> str:
        if value != "engawa:reel":
            https(value)
        return value


class Episode(BaseModel, extra="forbid"):
    season: int = Field(ge=0, le=100)
    number: int = Field(ge=1, le=10000)
    title: str = Field(default="", max_length=180)
    media: list[Media] = Field(default_factory=list, max_length=40)

    @model_validator(mode="after")
    def unique_media(self):
        if len({m.id for m in self.media}) != len(self.media):
            raise ValueError("duplicate media ID inside episode")
        return self


class Entry(BaseModel, extra="forbid"):
    external_id: Ident
    ids: dict[Ident, Ident] = Field(default_factory=dict, max_length=12)
    title: Name
    original_title: str = Field(default="", max_length=180)
    aliases: list[Name] = Field(default_factory=list, max_length=24)
    description: str = Field(default="", max_length=5000)
    year: int = Field(default=0, ge=0, le=2200)
    kind: Name
    status: str = Field(default="", max_length=60)
    genres: list[Name] = Field(default_factory=list, max_length=20)
    poster: str = Field(default="", max_length=4096)
    banner: str = Field(default="", max_length=4096)
    episodes: list[Episode] = Field(default_factory=list, max_length=1200)

    @field_validator("poster", "banner")
    @classmethod
    def image_url(cls, value: str) -> str:
        return https(value) if value else value

    @model_validator(mode="after")
    def unique_episodes(self):
        if len({(e.season, e.number) for e in self.episodes}) != len(self.episodes):
            raise ValueError("duplicate season/episode pair")
        return self


class Manifest(BaseModel, extra="forbid"):
    version: Literal[1]
    items: list[Entry] = Field(max_length=5000)

    @model_validator(mode="after")
    def unique_external_ids(self):
        if len({e.external_id for e in self.items}) != len(self.items):
            raise ValueError("duplicate external IDs")
        seen = set()
        for item in self.items:
            keys = set(item.ids.items())
            if seen.intersection(keys):
                raise ValueError("duplicate canonical IDs")
            seen.update(keys)
        return self


class SourceConfig(BaseModel, extra="forbid"):
    id: Ident
    name: Name
    type: Literal["metadata", "video"]
    location: str = Field(min_length=1, max_length=4096)
    adapter: Literal["manifest","morevna"] = "manifest"
    enabled: bool = True
    priority: int = Field(default=0, ge=0, le=1000)
