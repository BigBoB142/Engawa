import json
from pathlib import Path
import tomllib

from app.main import app


def test_release_versions_match():
    desktop = Path(__file__).resolve().parents[2] / "desktop"
    tauri = desktop / "src-tauri"

    def read(path, decode):
        return decode(path.read_text(encoding="utf-8"))

    expected = read(desktop / "package.json", json.loads)["version"]
    npm_lock = read(desktop / "package-lock.json", json.loads)
    rust_lock = read(tauri / "Cargo.lock", tomllib.loads)
    versions = {
        "npm lockfile": npm_lock["version"],
        "npm lockfile root": npm_lock["packages"][""]["version"],
        "Cargo manifest": read(tauri / "Cargo.toml", tomllib.loads)["package"]["version"],
        "Cargo lockfile": next(p["version"] for p in rust_lock["package"] if p["name"] == "engawa"),
        "Tauri": read(tauri / "tauri.conf.json", json.loads)["version"],
        "OpenAPI": app.openapi()["info"]["version"],
    }
    mismatches = {source: version for source, version in versions.items() if version != expected}
    assert not mismatches, f"desktop/package.json version is {expected}; mismatches: {mismatches}"
