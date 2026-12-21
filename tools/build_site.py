#!/usr/bin/env python3
"""Builds the overview page for GitHub Pages.

@relation(BER-020, scope=file)

The page shows key figures on tiles. Every tile leads to a page with the
details:

=====================  ===========================================
Tile                   Target
=====================  ===========================================
State of the work      ``anforderungen/choice_statistics.html``
Links to code          ``anforderungen/traceability_matrix.html``
Tests                  ``tests/`` (report from the JUnit files)
Coverage Rust          ``coverage/rust/`` (cargo-llvm-cov)
Coverage Python        ``coverage/python/`` (coverage.py)
=====================  ===========================================

The export of StrictDoc is under ``anforderungen/``. It used to be in the root
directory. Old addresses like ``choice_statistics.html`` redirect: the pages
of the top level through a file of their own, all deeper ones through
``404.html``.

If an input is missing (for example the coverage, because the tests were
aborted), the tile shows that instead of aborting the build.

The key figures are also in ``metrics.json``.
"""

from __future__ import annotations

import argparse
import html
import json
import re
import shutil
import sys
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path

from defusedxml import ElementTree

ROOT = Path(__file__).resolve().parent.parent
REPO_URL = "https://github.com/the78mole/DiggerRouter"
PCM_URL = "https://the78mole.github.io/DiggerRouter/pcm/repository.json"
LOGO = Path("docs") / "logo.png"

#: Order of the statuses seen from the goal. It determines bar and legend.
STATUS_ORDER = ("Verified", "Implemented", "Agreed", "Proposed")
#: Statuses in which the requirement is fulfilled in the code.
DONE = ("Verified", "Implemented")
#: Labels of the statuses on the page. The requirements themselves are
#: English, the page is German.
STATUS_LABEL = {
    "Verified": "Verifiziert",
    "Implemented": "Umgesetzt",
    "Agreed": "Abgestimmt",
    "Proposed": "Vorschlag",
}
#: Value of the field MILESTONE for the first scope.
BASE = "Base"

#: Start page of the board library in the output of ``cargo doc``.
API_START = "digger_board/index.html"

#: Files in which references to requirements may appear. Corresponds to
#: ``include_source_paths`` in ``strictdoc_config.py``.
SOURCE_GLOBS = (
    "board/src/**/*.rs",
    "board/tests/**/*.rs",
    "core/src/**/*.rs",
    "core/tests/**/*.rs",
    "plugin/**/*.py",
    "tests/**/*.py",
    "tools/**/*.py",
)

# The name of the marker is put together so that StrictDoc does not take this
# file itself for a reference.
_MARKER = re.compile("@" + r"relation\(([^)]*)\)")
_UID = re.compile(r"^[A-Z]+-\d+$")


# ---------------------------------------------------------------------------
# Requirements


@dataclass(frozen=True)
class Requirement:
    uid: str
    status: str
    stage: str


def read_requirements(sdoc_dir: Path) -> list[Requirement]:
    """Reads UID, STATUS and MILESTONE of all requirements.

    @relation(BER-021, scope=function)
    """
    result = []
    for path in sorted(sdoc_dir.glob("*.sdoc")):
        blocks = re.split(r"^\[REQUIREMENT\]$", path.read_text(encoding="utf-8"), flags=re.M)
        for block in blocks[1:]:
            fields = {}
            for name in ("UID", "STATUS", "MILESTONE"):
                match = re.search(rf"^{name}: (.+)$", block, flags=re.M)
                fields[name] = match.group(1).strip() if match else ""
            if fields["UID"]:
                result.append(Requirement(fields["UID"], fields["STATUS"], fields["MILESTONE"]))
    return result


def read_linked_uids(root: Path) -> set[str]:
    """UIDs that code or tests refer to with a marker.

    @relation(BER-021, scope=function)
    """
    uids: set[str] = set()
    for pattern in SOURCE_GLOBS:
        for path in root.glob(pattern):
            if not path.is_file():
                continue
            for match in _MARKER.finditer(path.read_text(encoding="utf-8", errors="replace")):
                for token in match.group(1).split(","):
                    token = token.strip()
                    if _UID.match(token):
                        uids.add(token)
    return uids


def requirement_metrics(requirements: list[Requirement], linked: set[str]) -> dict:
    """Counts the requirements by status and reference in the code (BER-021).

    @relation(BER-021, scope=function)
    """
    def count(items: list[Requirement]) -> dict:
        by_status = {status: 0 for status in STATUS_ORDER}
        for item in items:
            by_status[item.status] = by_status.get(item.status, 0) + 1
        return {
            "total": len(items),
            "done": sum(by_status.get(status, 0) for status in DONE),
            "by_status": by_status,
        }

    done = [r for r in requirements if r.status in DONE]
    return {
        "all": count(requirements),
        "basis": count([r for r in requirements if r.stage == BASE]),
        "links": {
            "done": len(done),
            "done_linked": sum(1 for r in done if r.uid in linked),
            "total": len(requirements),
            "total_linked": sum(1 for r in requirements if r.uid in linked),
        },
    }


# ---------------------------------------------------------------------------
# Tests


@dataclass
class TestCase:
    group: str
    name: str
    outcome: str  # passed, failed, skipped
    seconds: float
    detail: str = ""


@dataclass
class TestSuite:
    title: str
    cases: list[TestCase] = field(default_factory=list)
    missing: bool = False

    def count(self, outcome: str) -> int:
        return sum(1 for case in self.cases if case.outcome == outcome)

    def summary(self) -> dict:
        return {
            "title": self.title,
            "missing": self.missing,
            "total": len(self.cases),
            "passed": self.count("passed"),
            "failed": self.count("failed"),
            "skipped": self.count("skipped"),
            "seconds": round(sum(case.seconds for case in self.cases), 3),
        }


def read_junit(title: str, path: Path) -> TestSuite:
    """Reads a JUnit file of pytest or cargo-nextest.

    @relation(BER-022, BER-023, scope=function)
    """
    if not path.is_file():
        return TestSuite(title, missing=True)
    try:
        root = ElementTree.parse(path).getroot()
    except (ElementTree.ParseError, ValueError):
        # Truncated file because the test run was aborted. The page then shows
        # the run as missing instead of not appearing at all.
        return TestSuite(title, missing=True)
    suite = TestSuite(title)
    for case in root.iter("testcase"):
        outcome, detail = "passed", ""
        for child in case:
            if child.tag in ("failure", "error"):
                outcome = "failed"
            elif child.tag == "skipped" and outcome != "failed":
                outcome = "skipped"
            else:
                continue
            detail = "\n".join(
                part for part in (child.get("message", ""), (child.text or "").strip()) if part
            )
            if outcome == "failed":
                break
        suite.cases.append(
            TestCase(
                group=case.get("classname", ""),
                name=case.get("name", ""),
                outcome=outcome,
                seconds=float(case.get("time") or 0),
                detail=detail,
            )
        )
    return suite


def test_metrics(suites: list[TestSuite]) -> dict:
    summaries = [suite.summary() for suite in suites]
    return {
        "suites": summaries,
        "missing": [s["title"] for s in summaries if s["missing"]],
        **{key: sum(s[key] for s in summaries) for key in ("total", "passed", "failed", "skipped")},
    }


# ---------------------------------------------------------------------------
# Coverage


def read_rust_coverage(path: Path | None) -> dict | None:
    """Lines from ``cargo llvm-cov report --json --summary-only``."""
    if not path or not path.is_file():
        return None
    lines = json.loads(path.read_text(encoding="utf-8"))["data"][0]["totals"]["lines"]
    return {"covered": lines["covered"], "total": lines["count"], "percent": lines["percent"]}


def read_python_coverage(path: Path | None) -> dict | None:
    """Lines from ``coverage json``."""
    if not path or not path.is_file():
        return None
    totals = json.loads(path.read_text(encoding="utf-8"))["totals"]
    return {
        "covered": totals["covered_lines"],
        "total": totals["num_statements"],
        "percent": totals["percent_covered"],
    }


# ---------------------------------------------------------------------------
# HTML

CSS = """
:root {
  color-scheme: light;
  --page: #f6f6f4;
  --surface-1: #ffffff;
  --text-primary: #191919;
  --text-secondary: #666666;
  --border: rgba(11, 11, 11, 0.10);
  --track: #cce3fd;
  --accent: #257de0;
  --step-1: #0f4a96;
  --step-2: #338ced;
  --step-3: #9dc8f7;
  --step-4: #c2c2c2;
  --good: #006c10;
  --critical: #c22a2c;
  --link: #1b64be;
}
@media (prefers-color-scheme: dark) {
  :root {
    color-scheme: dark;
    --page: #101010;
    --surface-1: #191919;
    --text-primary: #efefef;
    --text-secondary: #9c9c9c;
    --border: rgba(255, 255, 255, 0.10);
    --track: #0e3d7e;
    --accent: #519ced;
    --step-1: #9dc8f7;
    --step-2: #338ced;
    --step-3: #1757ac;
    --step-4: #474747;
    --good: #53c556;
    --critical: #f0696a;
    --link: #84b9f3;
  }
}
* { box-sizing: border-box; }
body {
  margin: 0;
  background: var(--page);
  color: var(--text-primary);
  font: 16px/1.5 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif;
}
main { max-width: 1120px; margin: 0 auto; padding: 40px 24px 56px; }
header h1 { margin: 0; font-size: 32px; line-height: 1.2; }
header { display: flow-root; }
header .logo { float: right; width: 160px; height: 160px; margin: 0 0 16px 24px; }
@media (max-width: 600px) { header .logo { float: none; display: block; margin: 0 0 16px; } }
header p { margin: 8px 0 0; color: var(--text-secondary); max-width: 70ch; }
a { color: var(--link); }
.tiles {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
  gap: 16px;
  margin: 32px 0;
  padding: 0;
  list-style: none;
}
.tile {
  display: flex;
  flex-direction: column;
  height: 100%;
  padding: 20px;
  background: var(--surface-1);
  border: 1px solid var(--border);
  border-radius: 12px;
  color: inherit;
  text-decoration: none;
  transition: border-color 0.15s, transform 0.15s;
}
.tile:hover, .tile:focus-visible { border-color: var(--accent); transform: translateY(-2px); }
.tile:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
@media (prefers-reduced-motion: reduce) { .tile { transition: none; transform: none !important; } }
.label { font-size: 14px; color: var(--text-secondary); }
.value { margin-top: 4px; font-size: 40px; font-weight: 600; line-height: 1.15; font-variant-numeric: tabular-nums; }
.value small { font-size: 18px; font-weight: 400; color: var(--text-secondary); }
.note { margin-top: 4px; font-size: 14px; color: var(--text-secondary); }
.state { font-weight: 600; }
.state.good { color: var(--good); }
.state.critical { color: var(--critical); }
.bar { display: flex; gap: 2px; height: 8px; margin-top: 16px; }
.bar span { border-radius: 4px; min-width: 4px; }
.meter { height: 8px; margin-top: 16px; border-radius: 4px; background: var(--track); overflow: hidden; }
.meter span { display: block; height: 100%; border-radius: 4px; background: var(--accent); }
.legend { display: flex; flex-wrap: wrap; gap: 4px 16px; margin: 12px 0 0; padding: 0; list-style: none; font-size: 14px; color: var(--text-secondary); }
.legend i { display: inline-block; width: 10px; height: 10px; margin-right: 6px; border-radius: 3px; }
.legend b { color: var(--text-primary); font-weight: 600; font-variant-numeric: tabular-nums; }
.s1 { background: var(--step-1); } .s2 { background: var(--step-2); }
.s3 { background: var(--step-3); } .s4 { background: var(--step-4); }
.more { margin-top: auto; padding-top: 16px; font-size: 14px; color: var(--link); }
h2 { margin: 40px 0 8px; font-size: 20px; }
.links { margin: 0; padding-left: 20px; }
.links li { margin: 4px 0; }
code { font: 14px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; overflow-wrap: anywhere; }
footer { margin-top: 40px; font-size: 14px; color: var(--text-secondary); }
table { width: 100%; border-collapse: collapse; margin: 16px 0; background: var(--surface-1); border: 1px solid var(--border); }
th, td { padding: 6px 12px; text-align: left; border-bottom: 1px solid var(--border); vertical-align: top; }
th { font-size: 14px; color: var(--text-secondary); font-weight: 600; }
td.num, th.num { text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }
td.name { overflow-wrap: anywhere; }
.state { white-space: nowrap; }
pre { margin: 8px 0 0; padding: 12px; overflow-x: auto; background: var(--page); border-radius: 6px; font-size: 13px; }
"""


def esc(value: object) -> str:
    return html.escape(str(value), quote=True)


def num(value: float, digits: int = 0) -> str:
    """Number in German notation."""
    text = f"{value:,.{digits}f}"
    return text.replace(",", " ").replace(".", ",")


def percent(part: int, total: int) -> float:
    return 100.0 * part / total if total else 0.0


def page(title: str, body: str) -> str:
    return (
        '<!DOCTYPE html>\n<html lang="de">\n<head>\n<meta charset="utf-8">\n'
        '<meta name="viewport" content="width=device-width, initial-scale=1">\n'
        f"<title>{esc(title)}</title>\n<style>{CSS}</style>\n</head>\n<body>\n<main>\n"
        f"{body}\n</main>\n</body>\n</html>\n"
    )


def tile(href: str | None, label: str, body: str, more: str) -> str:
    inner = f'<div class="label">{esc(label)}</div>{body}'
    if href is None:
        return f'<li><div class="tile">{inner}</div></li>'
    return f'<li><a class="tile" href="{esc(href)}">{inner}<div class="more">{esc(more)} →</div></a></li>'


def status_tile(req: dict) -> str:
    basis, everything = req["basis"], req["all"]
    segments, legend = [], []
    for index, status in enumerate(STATUS_ORDER, start=1):
        amount = basis["by_status"].get(status, 0)
        if not amount:
            continue
        segments.append(f'<span class="s{index}" style="flex:{amount}"></span>')
        legend.append(f'<li><i class="s{index}"></i>{esc(STATUS_LABEL[status])} <b>{amount}</b></li>')
    summary = ", ".join(
        f"{basis['by_status'].get(s, 0)} {STATUS_LABEL[s]}" for s in STATUS_ORDER if basis["by_status"].get(s, 0)
    )
    body = (
        f'<div class="value">{num(percent(basis["done"], basis["total"]))} % '
        f'<small>{basis["done"]} von {basis["total"]}</small></div>'
        '<div class="note">Anforderungen der Ausbaustufe Basis sind umgesetzt oder verifiziert</div>'
        f'<div class="bar" role="img" aria-label="{esc(summary)}">{"".join(segments)}</div>'
        f'<ul class="legend">{"".join(legend)}</ul>'
        f'<div class="note">Alle Ausbaustufen: {everything["done"]} von {everything["total"]}</div>'
    )
    return tile("anforderungen/choice_statistics.html", "Stand der Umsetzung", body, "Statistik der Anforderungen")


def meter(value: float) -> str:
    return (
        f'<div class="meter" role="img" aria-label="{num(value, 1)} Prozent">'
        f'<span style="width:{value:.2f}%"></span></div>'
    )


def links_tile(req: dict) -> str:
    links = req["links"]
    value = percent(links["done_linked"], links["done"])
    body = (
        f'<div class="value">{num(value)} % '
        f'<small>{links["done_linked"]} von {links["done"]}</small></div>'
        '<div class="note">umgesetzte Anforderungen, auf die Code oder Tests verweisen</div>'
        f"{meter(value)}"
        f'<div class="note">Über alle Anforderungen: {links["total_linked"]} von {links["total"]}</div>'
    )
    return tile("anforderungen/traceability_matrix.html", "Verknüpfung mit dem Code", body, "Matrix der Verknüpfungen")


def tests_tile(tests: dict) -> str:
    """Tile with the result of the tests (BER-022).

    @relation(BER-022, BER-023, scope=function)
    """
    if not tests["total"]:
        body = '<div class="value">–</div><div class="note">Kein Testbericht in diesem Lauf.</div>'
        return tile(None, "Tests", body, "")
    if tests["failed"]:
        state = f'<span class="state critical">✗ {tests["failed"]} fehlgeschlagen</span>'
    elif tests["missing"]:
        state = '<span class="state critical">✗ Bericht unvollständig</span>'
    else:
        state = '<span class="state good">✓ alle bestanden</span>'
    rows = "".join(
        f"<li>{esc(suite['title'])} "
        + ("<b>fehlt</b>" if suite["missing"] else f"<b>{suite['passed']}</b> von {suite['total']}")
        + "</li>"
        for suite in tests["suites"]
    )
    body = (
        f'<div class="value">{num(tests["passed"])} <small>von {num(tests["total"])} bestanden</small></div>'
        f'<div class="note">{state} · {tests["skipped"]} übersprungen</div>'
        f'<ul class="legend">{rows}</ul>'
    )
    return tile("tests/", "Tests", body, "Testbericht")


def coverage_tile(label: str, coverage: dict | None, href: str, what: str) -> str:
    """Tile with the coverage, even if there is none (BER-023).

    @relation(BER-023, scope=function)
    """
    if coverage is None:
        body = '<div class="value">–</div><div class="note">Keine Coverage in diesem Lauf.</div>'
        return tile(None, label, body, "")
    body = (
        f'<div class="value">{num(coverage["percent"], 1)} %</div>'
        f'<div class="note">{num(coverage["covered"])} von {num(coverage["total"])} Zeilen, {esc(what)}</div>'
        f"{meter(coverage['percent'])}"
    )
    return tile(href, label, body, "Coverage-Bericht")


def stamp(version: str, commit: str, built: str) -> str:
    parts = []
    if version:
        parts.append(f"Version {esc(version)}")
    if commit:
        parts.append(f'Commit <a href="{REPO_URL}/commit/{esc(commit)}"><code>{esc(commit[:7])}</code></a>')
    parts.append(f"erzeugt am {esc(built)}")
    return " · ".join(parts)


def landing_page(metrics: dict, has: dict) -> str:
    tiles = [
        status_tile(metrics["requirements"]),
        links_tile(metrics["requirements"]),
        tests_tile(metrics["tests"]),
        coverage_tile(
            "Test-Coverage Rust",
            metrics["coverage"]["rust"] if has["rust_html"] else None,
            "coverage/rust/",
            "Routing-Kern",
        ),
        coverage_tile(
            "Test-Coverage Python",
            metrics["coverage"]["python"] if has["python_html"] else None,
            "coverage/python/",
            "Plugin und Werkzeuge",
        ),
    ]
    logo = '<img class="logo" src="logo.png" alt="Logo von DiggerRouter">\n' if has.get("logo") else ""
    api = (
        f'<li><a href="api/{API_START}">Schnittstelle des Platinenmodells</a> '
        "(Bibliothek <code>digger-board</code>, Doku von rustdoc)</li>\n"
        if has.get("api")
        else ""
    )
    body = f"""<header>
{logo}<h1>DiggerRouter</h1>
<p>Plugin für KiCad, das Leiterbahnen direkt im PCB-Editor routet. Diese Seite zeigt
den Stand von <code>main</code>. Jede Kachel führt zu den Einzelheiten.</p>
</header>
<ul class="tiles">
{chr(10).join(tiles)}
</ul>
<h2>Weitere Seiten</h2>
<ul class="links">
<li><a href="anforderungen/">Anforderungen</a> (Export von StrictDoc, mit
<a href="anforderungen/source_coverage.html">Quelltext-Abdeckung</a> und
<a href="anforderungen/tree_map.html">Tree Map</a>)</li>
{api}<li>Plugin-Manager von KiCad: <code>{PCM_URL}</code></li>
<li><a href="{REPO_URL}">Quelltext auf GitHub</a>, <a href="{REPO_URL}/releases">Releases</a></li>
<li><a href="metrics.json">Kennzahlen als JSON</a></li>
</ul>
<footer>{stamp(metrics["version"], metrics["commit"], metrics["built"])}</footer>"""
    return page("DiggerRouter", body)


OUTCOME = {"passed": "✓ bestanden", "failed": "✗ fehlgeschlagen", "skipped": "– übersprungen"}
OUTCOME_CLASS = {"passed": "good", "failed": "critical", "skipped": ""}


def tests_page(suites: list[TestSuite], metrics: dict) -> str:
    """Page with the test report (BER-022).

    @relation(BER-022, scope=function)
    """
    rows = "".join(
        f"<tr><td><a href=\"#suite-{index}\">{esc(s['title'])}</a></td>"
        + (
            '<td colspan="5">Kein Bericht in diesem Lauf.</td>'
            if s["missing"]
            else f"<td class=\"num\">{s['total']}</td><td class=\"num\">{s['passed']}</td>"
            f"<td class=\"num\">{s['failed']}</td><td class=\"num\">{s['skipped']}</td>"
            f"<td class=\"num\">{num(s['seconds'], 1)} s</td>"
        )
        + "</tr>"
        for index, s in enumerate(metrics["tests"]["suites"])
    )
    parts = [
        '<header><h1>Testbericht</h1><p><a href="../">Zur Übersicht</a></p></header>',
        '<table><thead><tr><th>Testlauf</th><th class="num">Tests</th><th class="num">bestanden</th>'
        '<th class="num">fehlgeschlagen</th><th class="num">übersprungen</th><th class="num">Dauer</th>'
        f"</tr></thead><tbody>{rows}</tbody></table>",
    ]
    order = {"failed": 0, "skipped": 1, "passed": 2}
    for index, suite in enumerate(suites):
        parts.append(f'<h2 id="suite-{index}">{esc(suite.title)}</h2>')
        if suite.missing:
            parts.append("<p>Kein Bericht in diesem Lauf.</p>")
            continue
        body = []
        cases = sorted(suite.cases, key=lambda c: (order[c.outcome], c.group, c.name))
        for case in cases:
            detail = f"<pre>{esc(case.detail)}</pre>" if case.detail else ""
            body.append(
                f'<tr><td class="name">{esc(case.group)}</td><td class="name">{esc(case.name)}{detail}</td>'
                f'<td><span class="state {OUTCOME_CLASS[case.outcome]}">{OUTCOME[case.outcome]}</span></td>'
                f'<td class="num">{num(case.seconds, 3)} s</td></tr>'
            )
        parts.append(
            '<table><thead><tr><th>Gruppe</th><th>Test</th><th>Ergebnis</th><th class="num">Dauer</th></tr>'
            f"</thead><tbody>{''.join(body)}</tbody></table>"
        )
    parts.append(f"<footer>{stamp(metrics['version'], metrics['commit'], metrics['built'])}</footer>")
    return page("DiggerRouter: Testbericht", "\n".join(parts))


def redirect_page(target: str) -> str:
    """Page that redirects to the new address (BER-024).

    @relation(BER-024, scope=function)
    """
    return (
        '<!DOCTYPE html>\n<html lang="de">\n<head>\n<meta charset="utf-8">\n'
        f'<meta http-equiv="refresh" content="0; url={esc(target)}">\n'
        f'<link rel="canonical" href="{esc(target)}">\n<title>Weiterleitung</title>\n'
        # The anchor of the old address is kept.
        f"<script>location.replace({json.dumps(target)} + location.search + location.hash);</script>\n"
        f'</head>\n<body>\n<p>Diese Seite liegt jetzt unter <a href="{esc(target)}">{esc(target)}</a>.</p>\n'
        "</body>\n</html>\n"
    )


#: Redirects old addresses of the export (before the move to
#: ``anforderungen/``). GitHub Pages serves this file for every address that
#: does not exist.
NOT_FOUND_PAGE = """<!DOCTYPE html>
<html lang="de">
<head>
<meta charset="utf-8">
<title>Seite nicht gefunden</title>
<script>
(function () {
  var parts = location.pathname.split("/");
  var base = location.hostname.endsWith(".github.io") ? "/" + parts[1] + "/" : "/";
  var rest = location.pathname.slice(base.length);
  var old = ["DiggerRouter/", "_source_files/", "_static/", "_assets/"];
  if (old.some(function (prefix) { return rest.indexOf(prefix) === 0; })) {
    location.replace(base + "anforderungen/" + rest + location.search + location.hash);
  }
})();
</script>
</head>
<body>
<h1>Seite nicht gefunden</h1>
<p><a href="/DiggerRouter/">Zur Übersicht von DiggerRouter</a></p>
</body>
</html>
"""


# ---------------------------------------------------------------------------
# Assembly


def copy_tree(source: Path | None, target: Path) -> bool:
    if not source or not (source / "index.html").is_file():
        return False
    shutil.copytree(source, target)
    return True


def copy_api_docs(source: Path | None, target: Path) -> bool:
    """Copies the documentation of the board library as rustdoc wrote it
    (ARCH-024). rustdoc puts the start page into a folder per crate.

    @relation(ARCH-024, scope=function)
    """
    if not source or not (source / API_START).is_file():
        return False
    shutil.copytree(source, target)
    return True


def build(args: argparse.Namespace) -> dict:
    """Builds the page next to the target and replaces it only at the end
    (BER-023).

    @relation(BER-023, BER-024, scope=function)
    """
    if not (args.strictdoc / "index.html").is_file():
        raise SystemExit(f"No export of StrictDoc in {args.strictdoc}")
    # First build into a neighbouring directory. If the build fails, an
    # existing page stays in place.
    target: Path = args.out
    out = target.with_name(target.name + ".tmp")
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)

    shutil.copytree(args.strictdoc, out / "anforderungen")
    for old in sorted(args.strictdoc.glob("*.html")):
        if old.name != "index.html":
            (out / old.name).write_text(redirect_page(f"anforderungen/{old.name}"), encoding="utf-8")
    (out / "404.html").write_text(NOT_FOUND_PAGE, encoding="utf-8")

    suites = []
    for item in args.junit:
        title, _, path = item.partition("=")
        if not path:
            raise SystemExit(f"--junit expects NAME=FILE, not {item!r}")
        suites.append(read_junit(title, Path(path)))

    has = {
        "rust_html": copy_tree(args.rust_coverage_html, out / "coverage" / "rust"),
        "python_html": copy_tree(args.python_coverage_html, out / "coverage" / "python"),
        "api": copy_api_docs(args.api_docs, out / "api"),
        "logo": (args.root / LOGO).is_file(),
    }
    if has["logo"]:
        shutil.copyfile(args.root / LOGO, out / "logo.png")
    metrics = {
        "version": args.version,
        "commit": args.commit,
        "built": args.date or datetime.now(timezone.utc).strftime("%d.%m.%Y %H:%M UTC"),
        "requirements": requirement_metrics(
            read_requirements(args.root / "req" / "sdoc"), read_linked_uids(args.root)
        ),
        "tests": test_metrics(suites),
        "coverage": {
            "rust": read_rust_coverage(args.rust_coverage_json),
            "python": read_python_coverage(args.python_coverage_json),
        },
    }

    (out / "index.html").write_text(landing_page(metrics, has), encoding="utf-8")
    (out / "tests").mkdir()
    (out / "tests" / "index.html").write_text(tests_page(suites, metrics), encoding="utf-8")
    (out / "metrics.json").write_text(
        json.dumps(metrics, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    if target.exists():
        shutil.rmtree(target)
    out.rename(target)
    return metrics


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--root", type=Path, default=ROOT, help="root of the repository")
    parser.add_argument("--strictdoc", type=Path, required=True, help="HTML export of StrictDoc")
    parser.add_argument(
        "--junit", action="append", default=[], metavar="NAME=FILE",
        help="JUnit file of a test run, may be given several times",
    )
    parser.add_argument("--rust-coverage-json", type=Path)
    parser.add_argument("--rust-coverage-html", type=Path)
    parser.add_argument("--api-docs", type=Path, help="output of cargo doc for the board library")
    parser.add_argument("--python-coverage-json", type=Path)
    parser.add_argument("--python-coverage-html", type=Path)
    parser.add_argument("--version", default="")
    parser.add_argument("--commit", default="")
    parser.add_argument("--date", default="", help="timestamp on the page (default: now)")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)
    metrics = build(args)
    tests = metrics["tests"]
    print(
        f"Seite in {args.out}: {metrics['requirements']['all']['total']} Anforderungen, "
        f"{tests['passed']} von {tests['total']} Tests bestanden"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
