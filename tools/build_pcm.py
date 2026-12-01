#!/usr/bin/env python3
"""Baut das Paket und das Repository für den Plugin-Manager (PCM) von KiCad.

Drei Schritte, jeder ein Unterbefehl:

``package``
    Packt das Plugin, den Routing-Kern aller Plattformen und ``metadata.json``
    in ein ZIP. Schreibt daneben ``pcm-version.json`` mit Download-Adresse,
    Größe und SHA-256 dieser Version.

``repository``
    Erzeugt aus den ``pcm-version.json`` aller Releases die Dateien
    ``repository.json``, ``packages.json`` und ``resources.zip``. Diese drei
    Dateien liegen auf GitHub Pages. Die Adresse von ``repository.json`` trägt
    der Nutzer im Plugin-Manager ein.

``validate``
    Prüft JSON-Dateien gegen das PCM-Schema von KiCad.

Das Format beschreibt https://dev-docs.kicad.org/en/addons/. Die Dateien
folgen dem Schema v1. KiCad 9 und KiCad 10 lesen es beide.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLUGIN_DIR = ROOT / "plugin"
METADATA_TEMPLATE = ROOT / "pcm" / "metadata.json"
ICON = ROOT / "pcm" / "resources" / "icon.png"

#: Plattformen des Routing-Kerns und ihr Name im Plugin-Manager.
CORE_PLATFORMS = {
    "linux-x86_64": "linux",
    "linux-aarch64": "linux",
    "windows-x86_64": "windows",
    "macos-universal": "macos",
}

#: Älteste KiCad-Version, die das Paket anbietet (ARCH-007).
KICAD_VERSION_MIN = "9.0"

#: Der Plugin-Manager lässt nur Zahlen zu: major[.minor[.patch]].
VERSION_PATTERN = re.compile(r"^\d{1,4}(\.\d{1,4}(\.\d{1,6})?)?$")

#: Fester Zeitstempel, damit dieselben Eingaben dasselbe ZIP ergeben.
ZIP_DATE = (2020, 1, 1, 0, 0, 0)

IGNORED_NAMES = {"__pycache__", ".DS_Store"}
IGNORED_SUFFIXES = {".pyc", ".pyo"}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def write_json(path: Path, data: object) -> None:
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def check_version(version: str) -> str:
    if not VERSION_PATTERN.match(version):
        raise SystemExit(
            f"Version {version!r} passt nicht zum PCM-Schema (major[.minor[.patch]], nur Ziffern)."
        )
    return version


def version_key(version: str) -> tuple[int, ...]:
    return tuple(int(part) for part in version.split("."))


def load_metadata() -> dict:
    return json.loads(METADATA_TEMPLATE.read_text(encoding="utf-8"))


# --- package -----------------------------------------------------------------


def plugin_files() -> list[tuple[str, Path]]:
    """Dateien des Python-Plugins als (Pfad im Archiv, Quelldatei)."""
    files = []
    for path in sorted(PLUGIN_DIR.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(PLUGIN_DIR)
        if IGNORED_NAMES.intersection(relative.parts) or path.suffix in IGNORED_SUFFIXES:
            continue
        if relative.parts[0] == "bin":
            # Der Kern kommt aus --core-dir, nicht aus dem Arbeitsverzeichnis.
            continue
        files.append((f"plugins/{relative.as_posix()}", path))
    return files


def core_files(core_dir: Path, allow_missing: bool) -> tuple[list[tuple[str, Path]], list[str]]:
    """Programme des Routing-Kerns und die Plattformen, die sie abdecken."""
    files = []
    platforms = []
    missing = []
    for tag, pcm_platform in CORE_PLATFORMS.items():
        name = "digger-core.exe" if tag.startswith("windows") else "digger-core"
        path = core_dir / tag / name
        if not path.is_file():
            missing.append(tag)
            continue
        files.append((f"plugins/bin/{tag}/{name}", path))
        if pcm_platform not in platforms:
            platforms.append(pcm_platform)
    if missing and not allow_missing:
        raise SystemExit(
            "Der Routing-Kern fehlt für: "
            + ", ".join(missing)
            + f". Erwartet unter {core_dir}/<plattform>/digger-core[.exe]."
        )
    if not files:
        raise SystemExit(f"Kein Routing-Kern unter {core_dir} gefunden.")
    return files, platforms


def version_file_content(version: str) -> bytes:
    return (
        '"""Version des Plugins, beim Paketieren von tools/build_pcm.py geschrieben."""\n'
        "\n"
        f'__version__ = "{version}"\n'
    ).encode()


def add_to_zip(archive: zipfile.ZipFile, name: str, data: bytes, executable: bool = False) -> None:
    info = zipfile.ZipInfo(name, date_time=ZIP_DATE)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.create_system = 3  # Unix, damit die Dateirechte im Archiv stehen
    info.external_attr = (0o100755 if executable else 0o100644) << 16
    archive.writestr(info, data, compresslevel=9)


def build_package(args: argparse.Namespace) -> None:
    version = check_version(args.version)
    out_dir: Path = args.out
    out_dir.mkdir(parents=True, exist_ok=True)

    core, platforms = core_files(args.core_dir, args.allow_missing_platforms)

    version_entry = {
        "version": version,
        "status": args.status,
        "kicad_version": KICAD_VERSION_MIN,
        "platforms": platforms,
        "runtime": "ipc",
    }

    # Im Archiv steht nur die eigene Version, ohne download_*-Felder.
    metadata = load_metadata()
    metadata["versions"] = [version_entry]

    zip_path = out_dir / f"DiggerRouter-{version}-pcm.zip"
    install_size = 0
    with zipfile.ZipFile(zip_path, "w") as archive:
        entries: list[tuple[str, bytes, bool]] = []
        for name, path in plugin_files():
            data = path.read_bytes()
            if name == "plugins/diggerrouter/_version.py":
                data = version_file_content(version)
            entries.append((name, data, False))
        for name, path in core:
            entries.append((name, path.read_bytes(), True))
        entries.append(("resources/icon.png", ICON.read_bytes(), False))
        entries.append(
            ("metadata.json", (json.dumps(metadata, indent=2, ensure_ascii=False) + "\n").encode(), False)
        )
        for name, data, executable in sorted(entries):
            add_to_zip(archive, name, data, executable)
            install_size += len(data)

    archive_bytes = zip_path.read_bytes()
    fragment = dict(version_entry)
    fragment.update(
        {
            "download_sha256": sha256(archive_bytes),
            "download_size": len(archive_bytes),
            "download_url": args.download_url_template.format(version=version, file=zip_path.name),
            "install_size": install_size,
        }
    )
    write_json(out_dir / "pcm-version.json", fragment)
    print(f"{zip_path} ({len(archive_bytes)} Bytes, Plattformen: {', '.join(platforms)})")


# --- repository --------------------------------------------------------------


def load_fragments(directory: Path) -> list[dict]:
    """Liest alle pcm-version.json, neueste Version zuerst, jede Version einmal."""
    by_version: dict[str, dict] = {}
    for path in sorted(directory.rglob("*.json")):
        fragment = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(fragment, dict) or "version" not in fragment:
            raise SystemExit(f"{path} ist keine Versionsbeschreibung.")
        check_version(fragment["version"])
        by_version[fragment["version"]] = fragment
    return sorted(by_version.values(), key=lambda f: version_key(f["version"]), reverse=True)


def resource_entry(url: str, data: bytes, timestamp: int) -> dict:
    return {
        "url": url,
        "sha256": sha256(data),
        "update_timestamp": timestamp,
        "update_time_utc": time.strftime("%Y-%m-%d %H:%M:%S", time.gmtime(timestamp)),
    }


def build_repository(args: argparse.Namespace) -> None:
    out_dir: Path = args.out
    out_dir.mkdir(parents=True, exist_ok=True)
    base_url = args.base_url.rstrip("/")
    timestamp = args.timestamp if args.timestamp is not None else int(time.time())

    versions = load_fragments(args.fragments)
    if args.max_versions:
        versions = versions[: args.max_versions]
    if not versions:
        raise SystemExit(f"Keine pcm-version.json unter {args.fragments} gefunden.")

    metadata = load_metadata()
    metadata.pop("$schema", None)
    metadata["versions"] = versions

    packages_path = out_dir / "packages.json"
    write_json(packages_path, {"packages": [metadata]})

    # resources.zip: je Paket ein Verzeichnis mit dem Bezeichner, darin icon.png.
    resources_path = out_dir / "resources.zip"
    with zipfile.ZipFile(resources_path, "w") as archive:
        add_to_zip(archive, f"{metadata['identifier']}/icon.png", ICON.read_bytes())

    repository = {
        "$schema": "https://go.kicad.org/pcm/schemas/v1#/definitions/Repository",
        "name": args.name,
        "maintainer": metadata.get("maintainer", metadata["author"]),
        "packages": resource_entry(
            f"{base_url}/packages.json", packages_path.read_bytes(), timestamp
        ),
        "resources": resource_entry(
            f"{base_url}/resources.zip", resources_path.read_bytes(), timestamp
        ),
    }
    write_json(out_dir / "repository.json", repository)
    print(
        f"{out_dir}/repository.json mit {len(versions)} Version(en), "
        f"neueste: {versions[0]['version']}"
    )


# --- validate ----------------------------------------------------------------


def validate(args: argparse.Namespace) -> None:
    import jsonschema

    schema = json.loads(args.schema.read_text(encoding="utf-8"))
    failed = False
    for path in args.files:
        data = json.loads(path.read_text(encoding="utf-8"))
        if "packages" in data and isinstance(data["packages"], list):
            definition = "PackageArray"
        elif "packages" in data:
            definition = "Repository"
        else:
            definition = "Package"
        sub_schema = dict(schema)
        sub_schema["$ref"] = f"#/definitions/{definition}"
        validator = jsonschema.Draft7Validator(sub_schema)
        errors = sorted(validator.iter_errors(data), key=lambda e: list(e.absolute_path))
        if errors:
            failed = True
            for error in errors:
                location = "/".join(str(p) for p in error.absolute_path) or "(Wurzel)"
                print(f"{path}: {location}: {error.message}", file=sys.stderr)
        else:
            print(f"{path}: gültig ({definition})")
    if failed:
        raise SystemExit(1)


# --- Kommandozeile -----------------------------------------------------------


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)

    package = commands.add_parser("package", help="PCM-Paket (ZIP) bauen")
    package.add_argument("--version", required=True)
    package.add_argument(
        "--core-dir",
        type=Path,
        required=True,
        help="Verzeichnis mit <plattform>/digger-core[.exe]",
    )
    package.add_argument("--out", type=Path, default=ROOT / "dist")
    package.add_argument(
        "--status",
        default="development",
        choices=["stable", "testing", "development", "deprecated"],
    )
    package.add_argument(
        "--download-url-template",
        default="https://github.com/the78mole/DiggerRouter/releases/download/v{version}/{file}",
    )
    package.add_argument(
        "--allow-missing-platforms",
        action="store_true",
        help="Paket auch bauen, wenn der Kern für eine Plattform fehlt (nur lokal)",
    )
    package.set_defaults(func=build_package)

    repository = commands.add_parser("repository", help="repository.json und packages.json bauen")
    repository.add_argument(
        "--fragments", type=Path, required=True, help="Verzeichnis mit pcm-version.json der Releases"
    )
    repository.add_argument(
        "--base-url", default="https://the78mole.github.io/DiggerRouter/pcm"
    )
    repository.add_argument("--name", default="DiggerRouter KiCad repository")
    repository.add_argument("--out", type=Path, default=ROOT / "dist" / "pcm")
    repository.add_argument("--max-versions", type=int, default=20)
    repository.add_argument("--timestamp", type=int, default=None)
    repository.set_defaults(func=build_repository)

    check = commands.add_parser("validate", help="JSON gegen das PCM-Schema prüfen")
    check.add_argument("--schema", type=Path, required=True)
    check.add_argument("files", type=Path, nargs="+")
    check.set_defaults(func=validate)

    args = parser.parse_args(argv)
    args.func(args)


if __name__ == "__main__":
    main()
