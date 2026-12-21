"""Tests for ``tools/build_site.py`` (overview page for GitHub Pages)."""

from __future__ import annotations

import json
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

import build_site  # noqa: E402

# Put together so that StrictDoc does not take this file for a reference.
MARKER = "@" + "relation"

SDOC = """[DOCUMENT]
TITLE: Test

[REQUIREMENT]
UID: T-001
STATUS: Verified
MILESTONE: Base
TITLE: Eins
STATEMENT: >>>
STATUS: Agreed steht nur im Text.
<<<

[REQUIREMENT]
UID: T-002
STATUS: Implemented
MILESTONE: Base
TITLE: Zwei

[REQUIREMENT]
UID: T-003
STATUS: Agreed
MILESTONE: Base
TITLE: Drei

[REQUIREMENT]
UID: T-004
STATUS: Agreed
MILESTONE: Later
TITLE: Vier
"""

JUNIT = """<?xml version="1.0"?>
<testsuites><testsuite name="x">
<testcase classname="a" name="gut" time="0.5"/>
<testcase classname="a" name="schlecht" time="0.1"><failure message="1 != 2">Spur &lt;hier&gt;</failure></testcase>
<testcase classname="b" name="aus" time="0"><skipped message="kein wx"/></testcase>
</testsuite></testsuites>
"""


@pytest.fixture
def repo(tmp_path: Path) -> Path:
    """A small repository with requirements, code and export."""
    (tmp_path / "req" / "sdoc").mkdir(parents=True)
    (tmp_path / "req" / "sdoc" / "01.sdoc").write_text(SDOC, encoding="utf-8")
    (tmp_path / "core" / "src").mkdir(parents=True)
    (tmp_path / "core" / "src" / "lib.rs").write_text(
        f"//! {MARKER}(T-001, T-003, scope=file)\n", encoding="utf-8"
    )
    (tmp_path / "docs").mkdir()
    (tmp_path / "docs" / "x.py").write_text(f"# {MARKER}(T-002, scope=file)\n", encoding="utf-8")
    export = tmp_path / "export"
    (export / "_static").mkdir(parents=True)
    for name in ("index.html", "choice_statistics.html", "_static/base.css"):
        (export / name).write_text(name, encoding="utf-8")
    return tmp_path


def build(repo: Path, *extra: str) -> Path:
    out = repo / "site"
    build_site.main(
        ["--root", str(repo), "--strictdoc", str(repo / "export"), "--out", str(out),
         "--version", "1.2.3", "--commit", "abcdef0123", "--date", "heute", *extra]
    )
    return out


def test_anforderungen_werden_nach_status_und_ausbaustufe_gezaehlt(repo: Path) -> None:
    """@relation(BER-021, scope=function)"""
    metrics = json.loads((build(repo) / "metrics.json").read_text(encoding="utf-8"))
    req = metrics["requirements"]
    assert req["all"]["total"] == 4
    assert req["all"]["by_status"] == {"Verified": 1, "Implemented": 1, "Agreed": 2, "Proposed": 0}
    assert req["basis"]["total"] == 3
    assert req["basis"]["done"] == 2


def test_verweise_zaehlen_nur_aus_den_quellpfaden(repo: Path) -> None:
    """@relation(BER-021, scope=function)"""
    # T-002 is only in docs/, which StrictDoc does not search.
    links = json.loads((build(repo) / "metrics.json").read_text(encoding="utf-8"))["requirements"]["links"]
    assert links == {"done": 2, "done_linked": 1, "total": 4, "total_linked": 2}


def test_export_zieht_um_und_alte_adressen_leiten_weiter(repo: Path) -> None:
    """@relation(BER-020, BER-024, scope=function)"""
    out = build(repo)
    assert (out / "anforderungen" / "choice_statistics.html").read_text(encoding="utf-8") == "choice_statistics.html"
    assert (out / "anforderungen" / "_static" / "base.css").is_file()
    redirect = (out / "choice_statistics.html").read_text(encoding="utf-8")
    assert 'url=anforderungen/choice_statistics.html' in redirect
    assert "anforderungen/" in (out / "404.html").read_text(encoding="utf-8")
    # The start page is the overview, not the export.
    assert "Stand der Umsetzung" in (out / "index.html").read_text(encoding="utf-8")


def test_testbericht_zeigt_fehlschlaege_und_fehlende_laeufe(repo: Path) -> None:
    """@relation(BER-022, BER-023, scope=function)"""
    junit = repo / "junit.xml"
    junit.write_text(JUNIT, encoding="utf-8")
    out = build(repo, "--junit", f"Lauf A={junit}", "--junit", f"Lauf B={repo / 'fehlt.xml'}")
    tests = json.loads((out / "metrics.json").read_text(encoding="utf-8"))["tests"]
    assert (tests["total"], tests["passed"], tests["failed"], tests["skipped"]) == (3, 1, 1, 1)
    assert tests["missing"] == ["Lauf B"]
    report = (out / "tests" / "index.html").read_text(encoding="utf-8")
    assert "1 != 2" in report and "Spur &lt;hier&gt;" in report
    assert "Kein Bericht in diesem Lauf." in report
    index = (out / "index.html").read_text(encoding="utf-8")
    assert "1 fehlgeschlagen" in index
    assert 'href="tests/"' in index


def test_abgeschnittene_junit_datei_gilt_als_fehlend(repo: Path) -> None:
    """@relation(BER-023, scope=function)"""
    junit = repo / "junit.xml"
    junit.write_text(JUNIT[:120], encoding="utf-8")
    out = build(repo, "--junit", f"Lauf A={junit}")
    tests = json.loads((out / "metrics.json").read_text(encoding="utf-8"))["tests"]
    assert tests["missing"] == ["Lauf A"]


def test_gescheiterter_bau_laesst_die_alte_seite_stehen(repo: Path) -> None:
    """@relation(BER-023, scope=function)"""
    out = build(repo)
    (repo / "export" / "index.html").unlink()
    with pytest.raises(SystemExit):
        build(repo)
    assert (out / "index.html").is_file()


def test_kachel_ohne_coverage_verlinkt_nicht(repo: Path) -> None:
    """@relation(BER-023, scope=function)"""
    index = (build(repo) / "index.html").read_text(encoding="utf-8")
    assert "Keine Coverage in diesem Lauf." in index
    assert 'href="coverage/' not in index
    assert "Kein Testbericht in diesem Lauf." in index


def test_coverage_kacheln_zeigen_anteil_und_verlinken(repo: Path) -> None:
    """@relation(BER-020, scope=function)"""
    rust_json = repo / "rust.json"
    rust_json.write_text(
        json.dumps({"data": [{"totals": {"lines": {"count": 200, "covered": 150, "percent": 75.0}}}]}),
        encoding="utf-8",
    )
    py_json = repo / "py.json"
    py_json.write_text(
        json.dumps({"totals": {"covered_lines": 1, "num_statements": 8, "percent_covered": 12.5}}),
        encoding="utf-8",
    )
    for name in ("rust-html", "py-html"):
        (repo / name).mkdir()
        (repo / name / "index.html").write_text(name, encoding="utf-8")
    out = build(
        repo,
        "--rust-coverage-json", str(rust_json), "--rust-coverage-html", str(repo / "rust-html"),
        "--python-coverage-json", str(py_json), "--python-coverage-html", str(repo / "py-html"),
    )
    index = (out / "index.html").read_text(encoding="utf-8")
    assert "75,0 %" in index and "12,5 %" in index
    assert 'href="coverage/rust/"' in index and 'href="coverage/python/"' in index
    assert (out / "coverage" / "rust" / "index.html").read_text(encoding="utf-8") == "rust-html"


def test_api_docs_of_the_board_library_are_copied_and_linked(repo: Path) -> None:
    """@relation(ARCH-024, scope=function)"""
    docs = repo / "doc"
    (docs / "digger_board").mkdir(parents=True)
    (docs / "digger_board" / "index.html").write_text("rustdoc", encoding="utf-8")
    out = build(repo, "--api-docs", str(docs))
    index = (out / "index.html").read_text(encoding="utf-8")
    assert 'href="api/digger_board/index.html"' in index
    assert (out / "api" / "digger_board" / "index.html").read_text(encoding="utf-8") == "rustdoc"


def test_without_api_docs_the_page_names_none(repo: Path) -> None:
    """@relation(ARCH-024, BER-023, scope=function)"""
    # A folder without the start page of the library counts as missing.
    (repo / "doc").mkdir()
    out = build(repo, "--api-docs", str(repo / "doc"))
    assert 'href="api/' not in (out / "index.html").read_text(encoding="utf-8")
    assert not (out / "api").exists()


def test_fehlender_export_bricht_ab(repo: Path) -> None:
    """@relation(BER-023, scope=function)"""
    (repo / "export" / "index.html").unlink()
    with pytest.raises(SystemExit):
        build(repo)


def test_logo_erscheint_auf_der_uebersichtsseite(repo: Path) -> None:
    assert 'src="logo.png"' not in (build(repo) / "index.html").read_text(encoding="utf-8")
    (repo / "docs" / "logo.png").write_bytes(b"png")
    out = build(repo)
    index = (out / "index.html").read_text(encoding="utf-8")
    header = index[index.index("<header>") : index.index("</header>")]
    assert '<img class="logo" src="logo.png" alt="Logo von DiggerRouter">' in header
    assert (out / "logo.png").read_bytes() == b"png"
