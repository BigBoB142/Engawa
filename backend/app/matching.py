from collections.abc import Iterable

from .adapters import normalize
from .contracts import Entry


def names(entry: Entry) -> set[str]:
    return {normalize(x) for x in (entry.title, entry.original_title, *entry.aliases)} - {""}


def match(entry: Entry, candidates: Iterable[tuple[str, Entry]]) -> str | None:
    # Shared IDs are authoritative. Names alone require a unique candidate, year and matching type.
    exact, alias, conflicts = set(), set(), set()
    keys = set(entry.ids.items())
    aliases = names(entry)
    for canonical, other in candidates:
        common = set(entry.ids).intersection(other.ids)
        if any(entry.ids[key] != other.ids[key] for key in common):
            conflicts.add(canonical)
            continue
        if keys.intersection(other.ids.items()):
            exact.add(canonical)
        elif entry.year and entry.year == other.year and normalize(entry.kind) == normalize(other.kind) and aliases.intersection(names(other)):
            alias.add(canonical)
    if len(exact) > 1 or exact.intersection(conflicts):
        raise ValueError("canonical identifiers disagree")
    if exact:
        return next(iter(exact))
    alias.difference_update(conflicts)
    return next(iter(alias)) if len(alias) == 1 else None
