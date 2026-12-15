"""Tests for tools/build_pcm.py and the choice of the routing core."""

from __future__ import annotations

import hashlib
import json
import sys
import zipfile
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "plugin"))

import build_pcm  # noqa: E402
from diggerrouter import core_process  # noqa: E402


@pytest.fixture
def core_dir(tmp_path: Path) -> Path:
    directory = tmp_path / "core"
    for tag in build_pcm.CORE_PLATFORMS:
        name = "digger-core.exe" if tag.startswith("windows") else "digger-core"
        (directory / tag).mkdir(parents=True)
        (directory / tag / name).write_bytes(f"kern {tag}".encode())
    return directory


def build(tmp_path: Path, core_dir: Path, version: str) -> Path:
    out = tmp_path / f"dist-{version}"
    build_pcm.main(["package", "--version", version, "--core-dir", str(core_dir), "--out", str(out)])
    return out


def test_paket_hat_die_struktur_des_plugin_managers(tmp_path, core_dir):
    """@relation(BER-001, BER-002, BER-003, scope=function)"""
    out = build(tmp_path, core_dir, "1.2.3")
    with zipfile.ZipFile(out / "DiggerRouter-1.2.3-pcm.zip") as archive:
        names = set(archive.namelist())
        metadata = json.loads(archive.read("metadata.json"))
        version_py = archive.read("plugins/diggerrouter/_version.py").decode()
        mode = archive.getinfo("plugins/bin/linux-x86_64/digger-core").external_attr >> 16

    assert {"metadata.json", "resources/icon.png", "plugins/plugin.json"} <= names
    assert "plugins/requirements.txt" in names
    for tag in build_pcm.CORE_PLATFORMS:
        assert any(name.startswith(f"plugins/bin/{tag}/") for name in names)
    # Only plugins/, resources/ and metadata.json are allowed in the archive.
    assert {name.split("/")[0] for name in names} == {"plugins", "resources", "metadata.json"}
    assert not any("__pycache__" in name for name in names)

    assert '__version__ = "1.2.3"' in version_py
    assert mode & 0o111, "Der Kern muss im Archiv ausführbar sein"

    (entry,) = metadata["versions"]
    assert entry["version"] == "1.2.3"
    assert entry["runtime"] == "ipc"
    assert entry["platforms"] == ["linux", "windows", "macos"]
    # download_* do not belong in the metadata.json in the archive.
    assert not any(key.startswith("download_") for key in entry)


def test_versionsbeschreibung_passt_zum_archiv(tmp_path, core_dir):
    """@relation(BER-004, scope=function)"""
    out = build(tmp_path, core_dir, "1.2.3")
    archive = (out / "DiggerRouter-1.2.3-pcm.zip").read_bytes()
    fragment = json.loads((out / "pcm-version.json").read_text())

    assert fragment["download_sha256"] == hashlib.sha256(archive).hexdigest()
    assert fragment["download_size"] == len(archive)
    assert fragment["download_url"].endswith("/v1.2.3/DiggerRouter-1.2.3-pcm.zip")
    assert fragment["install_size"] > 0


def test_paket_ist_reproduzierbar(tmp_path, core_dir):
    """@relation(BER-005, scope=function)"""
    first = build(tmp_path, core_dir, "1.2.3")
    digest = hashlib.sha256((first / "DiggerRouter-1.2.3-pcm.zip").read_bytes()).hexdigest()
    second = build(tmp_path, core_dir, "1.2.3")
    assert hashlib.sha256((second / "DiggerRouter-1.2.3-pcm.zip").read_bytes()).hexdigest() == digest


def test_fehlende_plattform_bricht_ab(tmp_path, core_dir):
    """@relation(BER-002, scope=function)"""
    (core_dir / "macos-universal" / "digger-core").unlink()
    with pytest.raises(SystemExit, match="macos-universal"):
        build(tmp_path, core_dir, "1.2.3")


@pytest.mark.parametrize("version", ["1.2.3-rc1", "v1.2.3", "1.2.3.4", ""])
def test_version_muss_zum_pcm_schema_passen(tmp_path, core_dir, version):
    """@relation(BER-003, scope=function)"""
    with pytest.raises(SystemExit):
        build(tmp_path, core_dir, version)


def test_repository_listet_alle_versionen_neueste_zuerst(tmp_path, core_dir):
    """@relation(BER-010, scope=function)"""
    fragments = tmp_path / "fragments"
    for version in ["0.9.0", "0.10.0", "0.2.5"]:
        out = build(tmp_path, core_dir, version)
        (fragments / version).mkdir(parents=True)
        (fragments / version / "pcm-version.json").write_text((out / "pcm-version.json").read_text())

    out = tmp_path / "pcm"
    build_pcm.main(
        ["repository", "--fragments", str(fragments), "--out", str(out), "--timestamp", "1700000000"]
    )

    repository = json.loads((out / "repository.json").read_text())
    packages_bytes = (out / "packages.json").read_bytes()
    (package,) = json.loads(packages_bytes)["packages"]

    assert [v["version"] for v in package["versions"]] == ["0.10.0", "0.9.0", "0.2.5"]
    assert repository["packages"]["sha256"] == hashlib.sha256(packages_bytes).hexdigest()
    assert repository["packages"]["url"].endswith("/pcm/packages.json")
    assert repository["packages"]["update_time_utc"] == "2023-11-14 22:13:20"
    assert (
        repository["resources"]["sha256"]
        == hashlib.sha256((out / "resources.zip").read_bytes()).hexdigest()
    )
    with zipfile.ZipFile(out / "resources.zip") as archive:
        assert archive.namelist() == [f"{package['identifier']}/icon.png"]


def release_dir(tmp_path: Path, core_dir: Path, version: str, tag: str | None = None) -> Path:
    """A directory as the workflow downloads it per release."""
    out = build(tmp_path, core_dir, version)
    directory = tmp_path / "releases" / (tag or f"v{version}")
    directory.mkdir(parents=True)
    for name in ["pcm-version.json", f"DiggerRouter-{version}-pcm.zip"]:
        (directory / name).write_bytes((out / name).read_bytes())
    return directory


def build_repository(tmp_path: Path) -> None:
    build_pcm.main(
        [
            "repository",
            "--fragments",
            str(tmp_path / "releases"),
            "--out",
            str(tmp_path / "pcm"),
            "--require-archives",
        ]
    )


def change_fragment(directory: Path, **changes) -> None:
    path = directory / "pcm-version.json"
    fragment = json.loads(path.read_text())
    fragment.update(changes)
    path.write_text(json.dumps(fragment))


def test_repository_nimmt_geprueftes_release_an(tmp_path, core_dir):
    """@relation(BER-011, scope=function)"""
    release_dir(tmp_path, core_dir, "1.2.3")
    build_repository(tmp_path)
    (package,) = json.loads((tmp_path / "pcm" / "packages.json").read_text())["packages"]
    assert [v["version"] for v in package["versions"]] == ["1.2.3"]


@pytest.mark.parametrize(
    ("changes", "message"),
    [
        ({"download_url": "https://example.org/boese.zip"}, "download_url"),
        ({"download_sha256": "0" * 64}, "Hash"),
        ({"download_size": 1}, "Hash"),
        ({"extra": "feld"}, "unbekannte Felder"),
    ],
)
def test_repository_lehnt_veraenderte_versionsbeschreibung_ab(tmp_path, core_dir, changes, message):
    """@relation(BER-011, scope=function)"""
    change_fragment(release_dir(tmp_path, core_dir, "1.2.3"), **changes)
    with pytest.raises(SystemExit, match=message):
        build_repository(tmp_path)


def test_repository_lehnt_version_unter_fremdem_tag_ab(tmp_path, core_dir):
    """@relation(BER-011, scope=function)"""
    release_dir(tmp_path, core_dir, "1.2.3", tag="v9.9.9")
    with pytest.raises(SystemExit, match="does not match the tag"):
        build_repository(tmp_path)


def test_repository_verlangt_das_paket_neben_der_beschreibung(tmp_path, core_dir):
    """@relation(BER-011, scope=function)"""
    directory = release_dir(tmp_path, core_dir, "1.2.3")
    (directory / "DiggerRouter-1.2.3-pcm.zip").unlink()
    with pytest.raises(SystemExit, match="is missing"):
        build_repository(tmp_path)


def test_plugin_json_und_metadata_nennen_dasselbe_plugin():
    """@relation(BER-001, scope=function)"""
    plugin = json.loads((ROOT / "plugin" / "plugin.json").read_text())
    metadata = json.loads((ROOT / "pcm" / "metadata.json").read_text())
    assert plugin["identifier"] == metadata["identifier"]
    for action in plugin["actions"]:
        assert (ROOT / "plugin" / action["entrypoint"]).is_file()
        for icon in action.get("icons-light", []) + action.get("icons-dark", []):
            assert (ROOT / "plugin" / icon).is_file()


@pytest.mark.parametrize(
    ("system", "machine", "expected"),
    [
        ("linux", "x86_64", "linux-x86_64"),
        ("linux", "aarch64", "linux-aarch64"),
        ("win32", "AMD64", "windows-x86_64"),
        ("win32", "ARM64", "windows-x86_64"),
        ("darwin", "arm64", "macos-universal"),
        ("darwin", "x86_64", "macos-universal"),
    ],
)
def test_plattform_wird_auf_ein_paketverzeichnis_abgebildet(system, machine, expected):
    """@relation(ARCH-015, scope=function)"""
    tag = core_process.platform_tag(system, machine)
    assert tag == expected
    assert tag in build_pcm.CORE_PLATFORMS


def test_kern_wird_gefunden_und_ausfuehrbar_gemacht(tmp_path, monkeypatch):
    """@relation(ARCH-015, scope=function)"""
    monkeypatch.delenv(core_process.ENV_OVERRIDE, raising=False)
    path = tmp_path / core_process.platform_tag() / core_process.executable_name()
    path.parent.mkdir(parents=True)
    path.write_text("#!/bin/sh\n")
    path.chmod(0o644)

    assert core_process.find_core(tmp_path) == path
    if sys.platform != "win32":
        assert path.stat().st_mode & 0o111


def test_fehlender_kern_nennt_die_plattform(tmp_path, monkeypatch):
    """@relation(ARCH-015, scope=function)"""
    monkeypatch.delenv(core_process.ENV_OVERRIDE, raising=False)
    with pytest.raises(core_process.CoreNotFoundError, match=core_process.platform_tag()):
        core_process.find_core(tmp_path)
