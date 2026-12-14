#!/usr/bin/env python3
"""Vergleicht zwei Fassungen des Routing-Kerns Byte für Byte.

Gedacht für Umbauten, die das Verhalten nicht ändern sollen: Beide Kerne
beantworten dieselben Anfragen, und jede Antwort samt den Meldungen zum Stand
und der Fehlerausgabe muss gleich sein. Der Kern rechnet ohne Zufall, gleiche Anfragen ergeben
gleiche Antworten.

    python tools/compare_cores.py --base origin/main

baut den Kern des Arbeitsverzeichnisses und den Kern von ``origin/main``
(in einem eigenen Arbeitsbaum unter ``target/compare``), zeichnet die Anfragen
der Tests des Kerns auf (``cargo test``, knapp 500 Stück) und vergleicht. Das
Skript endet mit 1, wenn sich eine Antwort unterscheidet, und nennt die
Anfragen dazu.

Statt ``--base`` geht ein fertiger Kern mit ``--old``, statt des
Arbeitsverzeichnisses einer mit ``--new``. ``--requests`` nennt weitere Ordner
mit Anfragen, zum Beispiel von Referenzplatinen:

    python tools/compare_cores.py --save-board anfragen/pic_programmer.json
    python tools/compare_cores.py --base origin/main --requests anfragen

``--save-board`` braucht eine laufende KiCad-Instanz (ab 10.0.1) mit
eingeschalteter API und offener Platine. Es liest die Platine wie das Plugin
und legt die Anfrage ab, alle Netze der leeren Platine zu routen. Die Platine
in KiCad ändert es nicht. Mit ``--options`` lässt sich der Lauf kürzen, zum
Beispiel ``--options '{"max_passes": 1, "fallback_runs": 0}'``.

Das Skript arbeitet unter ``target/compare``: nicht zweimal zugleich im
selben Arbeitsverzeichnis starten.

Anfragen mit einem Zeitlimit über 0 hängen von der Uhr ab und eignen sich
nicht zum Vergleich. ``--save-board`` setzt deshalb keines.

@relation(ARCH-014, scope=file)
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

#: Umgebungsvariable, mit der die Tests des Kerns ihre Anfragen ablegen
#: (``core/tests/shared/mod.rs``).
RECORD_ENV = "DIGGER_RECORD_REQUESTS"
WORK = ROOT / "target" / "compare"
COMMIT_ID = re.compile(r"[0-9a-f]{40}([0-9a-f]{24})?")


def executable_name() -> str:
    return "digger-core.exe" if os.name == "nt" else "digger-core"


#: Die einzigen Programme, die das Skript neben den Kernen startet.
PROGRAMS = ("cargo", "git")


def program(name: str) -> str:
    """Der volle Pfad eines der erlaubten Programme.

    Der Pfad wird einmal aus ``PATH`` aufgelöst und danach fest verwendet.
    """
    if name not in PROGRAMS:
        raise ValueError(f"{name} gehört nicht zu den erlaubten Programmen")
    path = shutil.which(name)
    if path is None:
        raise SystemExit(f"{name} ist nicht installiert oder nicht im PATH.")
    # Verknüpfungen bleiben stehen: cargo ist oft eine auf rustup, das am
    # Namen erkennt, als was es gerufen wurde.
    return os.path.abspath(path)


def run(name: str, arguments: list[str], cwd: Path, env: dict | None = None) -> None:
    """Startet eines der erlaubten Programme ohne Shell, mit einzelnen Argumenten."""
    command = [program(name), *arguments]
    print("$", name, " ".join(arguments), flush=True)
    subprocess.run(command, cwd=cwd, env=env, check=True, shell=False)


def resolve_commit(ref: str) -> str:
    """Der Commit hinter ``ref`` als volle ID.

    Nur diese ID geht an die weiteren Aufrufe von git: Ein Wert, der wie eine
    Option aussieht oder keinen Commit nennt, kommt nicht durch.
    """
    if not ref or ref.startswith("-"):
        raise SystemExit(f"{ref!r} ist kein Stand in git.")
    result = subprocess.run(
        [program("git"), "rev-parse", "--verify", "--quiet", "--end-of-options", f"{ref}^{{commit}}"],
        cwd=ROOT, capture_output=True, text=True, check=False, shell=False,
    )
    commit = result.stdout.strip()
    if result.returncode != 0 or not COMMIT_ID.fullmatch(commit):
        raise SystemExit(f"{ref!r} ist kein Stand in git.")
    return commit


def core_path(path: Path) -> Path:
    """Der volle Pfad eines fertigen Kerns. Er muss eine ausführbare Datei sein."""
    full = path.resolve()
    if not full.is_file() or not os.access(full, os.X_OK):
        raise SystemExit(f"{path} ist kein ausführbarer Kern.")
    return full


def build_core(source: Path, target: Path) -> Path:
    """Baut den Kern aus ``source`` in den Ordner ``target``."""
    run("cargo", ["build", "--release", "--locked", "--target-dir", str(target)], source)
    return core_path(target / "release" / executable_name())


def build_base(ref: str) -> Path:
    """Baut den Kern des Standes ``ref`` in einem eigenen Arbeitsbaum."""
    commit = resolve_commit(ref)
    tree = WORK / "base"
    if tree.exists():
        run("git", ["worktree", "remove", "--force", "--", str(tree)], ROOT)
    WORK.mkdir(parents=True, exist_ok=True)
    run("git", ["worktree", "add", "--detach", "--", str(tree), commit], ROOT)
    try:
        return build_core(tree, WORK / "base-target")
    finally:
        run("git", ["worktree", "remove", "--force", "--", str(tree)], ROOT)


def record_requests(folder: Path) -> None:
    """Lässt die Tests des Kerns laufen und legt ihre Anfragen in ``folder``."""
    if folder.exists():
        shutil.rmtree(folder)
    folder.mkdir(parents=True)
    arguments = ["test", "--locked", "--test", "route", "--test", "status"]
    run("cargo", arguments, ROOT, {**os.environ, RECORD_ENV: str(folder)})


def save_board(path: Path, options: dict) -> int:
    """Legt die Anfrage ab, die in KiCad offene Platine leer zu routen."""
    from kipy import KiCad

    from diggerrouter.core import SCHEMA
    from diggerrouter.kicad_board import read_board

    model = read_board(KiCad(timeout_ms=300_000).get_board())
    model["tracks"] = []
    model["vias"] = []
    nets = sorted(net["name"] for net in model.get("nets", []) if net.get("name"))
    request = {"schema": SCHEMA, "command": "route", "board": model, "nets": nets, "options": options}
    path.parent.mkdir(parents=True, exist_ok=True)
    # Erst daneben schreiben: Ein Abbruch lässt die alte Datei ganz.
    part = path.with_name(path.name + ".part")
    part.write_text(json.dumps(request, separators=(",", ":")), encoding="utf-8")
    os.replace(part, path)
    print(f"{path}: {len(nets)} Netze, {len(model.get('pads', []))} Pads")
    return 0


def answer(core: Path, request: Path, timeout: float | None) -> bytes | None:
    """Alles, was der Kern auf die Anfrage ausgibt: Meldungen, Antwort,
    Fehlerausgabe und Rückgabewert. ``None``, wenn er nicht fertig wird."""
    try:
        with request.open("rb") as stream:
            result = subprocess.run(
                [str(core), "run"], stdin=stream, capture_output=True, timeout=timeout, check=False, shell=False
            )
    except subprocess.TimeoutExpired:
        return None
    return b"\0".join([result.stdout, result.stderr, str(result.returncode).encode()])


def depends_on_clock(request: Path) -> bool:
    """Hat die Anfrage ein Zeitlimit über 0? Dann entscheidet die Uhr mit."""
    try:
        options = json.loads(request.read_text(encoding="utf-8")).get("options") or {}
    except (ValueError, AttributeError):
        return False
    return bool(options.get("time_limit_ms"))


@dataclass
class Comparison:
    same: int
    different: list[Path]
    skipped: list[Path]


def compare(old: Path, new: Path, requests: list[Path], *, jobs: int = 1, timeout: float | None = None) -> Comparison:
    """Schickt jede Anfrage an beide Kerne und vergleicht die Ausgaben."""
    usable = [request for request in requests if not depends_on_clock(request)]
    skipped = [request for request in requests if request not in usable]

    def differs(request: Path) -> bool:
        answers = (answer(old, request, timeout), answer(new, request, timeout))
        # Ohne Antwort ist nichts verglichen, auch wenn beide Kerne hängen.
        return None in answers or answers[0] != answers[1]

    with ThreadPoolExecutor(max_workers=max(1, jobs)) as pool:
        results = list(pool.map(differs, usable))
    different = [request for request, differs_ in zip(usable, results) if differs_]
    return Comparison(len(usable) - len(different), different, skipped)


def collect(folders: list[Path]) -> list[Path]:
    return sorted(path for folder in folders for path in folder.glob("*.json"))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", help="Stand in git, dessen Kern der Vergleich ist, zum Beispiel origin/main")
    parser.add_argument("--old", type=Path, help="fertiger Kern als Vergleich, statt --base")
    parser.add_argument("--new", type=Path, help="fertiger Kern, statt den des Arbeitsverzeichnisses zu bauen")
    parser.add_argument("--requests", type=Path, action="append", default=[], help="weiterer Ordner mit Anfragen")
    parser.add_argument("--no-tests", action="store_true", help="die Anfragen der Tests nicht aufzeichnen")
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 1)
    parser.add_argument("--timeout", type=float, default=None, help="Sekunden je Anfrage und Kern")
    parser.add_argument("--save-board", type=Path, help="Anfrage für die in KiCad offene Platine ablegen")
    parser.add_argument("--options", default="{}", help="Einstellungen des Kerns für --save-board, als JSON")
    args = parser.parse_args(argv)

    if args.save_board:
        return save_board(args.save_board, json.loads(args.options))
    if bool(args.base) == bool(args.old):
        parser.error("genau eines von --base und --old angeben")

    old = core_path(args.old) if args.old else build_base(args.base)
    new = core_path(args.new) if args.new else build_core(ROOT, ROOT / "target")
    folders = list(args.requests)
    if not args.no_tests:
        record_requests(WORK / "requests")
        folders.append(WORK / "requests")
    requests = collect(folders)
    if not requests:
        print("Keine Anfragen gefunden.", file=sys.stderr)
        return 2

    result = compare(old, new, requests, jobs=args.jobs, timeout=args.timeout)
    for request in result.skipped:
        print(f"ausgelassen (Zeitlimit): {request}")
    for request in result.different:
        print(f"UNTERSCHIED: {request}")
        print(f"  {old} run < {request}")
        print(f"  {new} run < {request}")
    print(f"{result.same} von {result.same + len(result.different)} Antworten gleich.")
    return 1 if result.different else 0


if __name__ == "__main__":
    raise SystemExit(main())
