#!/usr/bin/env python3
"""Compares two versions of the routing core byte by byte.

Meant for restructuring that must not change the behaviour: both cores answer
the same requests, and every answer including the progress messages and the
error output has to be equal. The core computes without randomness, equal
requests give equal answers.

    python tools/compare_cores.py --base origin/main

builds the core of the working directory and the core of ``origin/main`` (in
a worktree of its own under ``target/compare``), records the requests of the
tests of the core (``cargo test``, just under 500) and compares. The script
ends with 1 if an answer differs and names the requests, and with 2 if there
was nothing to compare.

Instead of ``--base`` a finished core can be given with ``--old``, instead of
the working directory one with ``--new``. ``--requests`` names further folders
with requests, for example of reference boards:

    python tools/compare_cores.py --save-board requests/pic_programmer.json
    python tools/compare_cores.py --base origin/main --requests requests

``--save-board`` needs a running KiCad instance (10.0.1 or later) with the
API switched on and an open board. It reads the board like the plugin and
stores the request to route all nets of the empty board. It does not change
the board in KiCad. ``--options`` shortens the run, for example
``--options '{"max_passes": 1, "fallback_runs": 0}'``.

The script works under ``target/compare``: do not start it twice at the same
time in one working directory.

Requests with a time limit above 0 depend on the clock and are not suitable
for the comparison. ``--save-board`` therefore sets none.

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
import tempfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

#: Environment variable with which the tests of the core store their requests
#: (``core/tests/shared/mod.rs``).
RECORD_ENV = "DIGGER_RECORD_REQUESTS"
WORK = ROOT / "target" / "compare"
COMMIT_ID = re.compile(r"[0-9a-f]{40}([0-9a-f]{24})?")


def executable_name() -> str:
    return "digger-core.exe" if os.name == "nt" else "digger-core"


#: The only programs the script starts besides the cores.
PROGRAMS = ("cargo", "git")


def program(name: str) -> str:
    """The full path of one of the allowed programs, resolved from ``PATH``."""
    if name not in PROGRAMS:
        raise ValueError(f"{name} is not one of the allowed programs")
    path = shutil.which(name)
    if path is None:
        raise SystemExit(f"{name} is not installed or not in PATH.")
    # Links stay as they are: cargo is often one to rustup, which tells by
    # the name what it was called as.
    return os.path.abspath(path)


def run(name: str, arguments: list[str], cwd: Path, env: dict | None = None) -> None:
    """Starts one of the allowed programs without a shell, with separate arguments."""
    command = [program(name), *arguments]
    print("$", name, " ".join(arguments), flush=True)
    # The program is one of PROGRAMS with its full path, the arguments are
    # separate and there is no shell. Hence the exception for the scanner.
    # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit, python.django.security.injection.command.subprocess-injection
    subprocess.run(command, cwd=cwd, env=env, check=True, shell=False)  # nosec B603


def resolve_commit(ref: str) -> str:
    """The commit behind ``ref`` as its full id.

    Only this id goes to the further calls of git: a value that looks like an
    option or names no commit does not get through.
    """
    if not ref or ref.startswith("-"):
        raise SystemExit(f"{ref!r} is not a revision in git.")
    # git with its full path, no shell, and the revision behind
    # --end-of-options is only read as a revision. Hence the exception for
    # the scanner.
    # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit, python.django.security.injection.command.subprocess-injection
    result = subprocess.run(  # nosec B603
        [program("git"), "rev-parse", "--verify", "--quiet", "--end-of-options", f"{ref}^{{commit}}"],
        cwd=ROOT, capture_output=True, text=True, check=False, shell=False,
    )
    commit = result.stdout.strip()
    if result.returncode != 0 or not COMMIT_ID.fullmatch(commit):
        raise SystemExit(f"{ref!r} is not a revision in git.")
    return commit


def core_path(path: Path) -> Path:
    """The full path of a finished core. It has to be an executable file."""
    full = path.resolve()
    if not full.is_file() or not os.access(full, os.X_OK):
        raise SystemExit(f"{path} is not an executable core.")
    return full


def build_core(source: Path, target: Path) -> Path:
    """Builds the core from ``source`` into the folder ``target``."""
    run("cargo", ["build", "--release", "--locked", "--target-dir", str(target)], source)
    return core_path(target / "release" / executable_name())


def build_base(ref: str) -> Path:
    """Builds the core of the revision ``ref`` in a worktree of its own."""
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
    """Runs the tests of the core and stores their requests in ``folder``."""
    if folder.exists():
        shutil.rmtree(folder)
    folder.mkdir(parents=True)
    arguments = ["test", "--locked", "--test", "route", "--test", "status"]
    run("cargo", arguments, ROOT, {**os.environ, RECORD_ENV: str(folder)})


def write_atomically(path: Path, text: str) -> None:
    """Writes ``text`` to ``path`` so that an interruption leaves the old file intact.

    The text goes to a new file next to it with a name nobody can foresee,
    created exclusively: a link planted under a known name is not followed.
    """
    handle, part = tempfile.mkstemp(dir=path.parent, prefix=path.name + ".", suffix=".part")
    try:
        with os.fdopen(handle, "w", encoding="utf-8") as stream:
            stream.write(text)
        os.replace(part, path)
    except BaseException:
        Path(part).unlink(missing_ok=True)
        raise


def save_board(path: Path, options: dict) -> int:
    """Stores the request to route the board open in KiCad from empty."""
    from kipy import KiCad

    from diggerrouter.core_process import SCHEMA
    from diggerrouter.kicad_board import read_board

    model = read_board(KiCad(timeout_ms=300_000).get_board())
    model["tracks"] = []
    model["vias"] = []
    nets = sorted(net["name"] for net in model.get("nets", []) if net.get("name"))
    request = {"schema": SCHEMA, "command": "route", "board": model, "nets": nets, "options": options}
    path.parent.mkdir(parents=True, exist_ok=True)
    write_atomically(path, json.dumps(request, separators=(",", ":")))
    print(f"{path}: {len(nets)} nets, {len(model.get('pads', []))} pads")
    return 0


def answer(core: Path, request: Path, timeout: float | None) -> bytes | None:
    """Everything the core puts out for the request: messages, answer, error
    output and exit code. ``None`` if it does not finish in time."""
    # Starting the core that was named is the purpose of this tool. The path
    # is checked by core_path, the argument is fixed and there is no shell.
    # Hence the exception for the scanner at exactly this call.
    try:
        with request.open("rb") as stream:
            # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit, python.django.security.injection.command.subprocess-injection
            result = subprocess.run(  # nosec B603
                [str(core), "run"], stdin=stream, capture_output=True, timeout=timeout, check=False, shell=False
            )
    except subprocess.TimeoutExpired:
        return None
    return b"\0".join([result.stdout, result.stderr, str(result.returncode).encode()])


def depends_on_clock(request: Path) -> bool:
    """Does the request have a time limit above 0? Then the clock has a say.

    Anything that is no request with such a limit (broken JSON, other types)
    is compared: the core answers it with an error that has to stay equal.
    """
    try:
        content = json.loads(request.read_bytes())
    except ValueError:
        return False
    options = content.get("options") if isinstance(content, dict) else None
    limit = options.get("time_limit_ms") if isinstance(options, dict) else None
    return isinstance(limit, (int, float)) and not isinstance(limit, bool) and limit > 0


@dataclass
class Comparison:
    same: int
    different: list[Path]
    skipped: list[Path]


def compare(old: Path, new: Path, requests: list[Path], *, jobs: int = 1, timeout: float | None = None) -> Comparison:
    """Sends every request to both cores and compares the output."""
    usable = [request for request in requests if not depends_on_clock(request)]
    skipped = [request for request in requests if request not in usable]

    def differs(request: Path) -> bool:
        answers = (answer(old, request, timeout), answer(new, request, timeout))
        # Without an answer nothing is compared, even if both cores hang.
        return None in answers or answers[0] != answers[1]

    with ThreadPoolExecutor(max_workers=max(1, jobs)) as pool:
        results = list(pool.map(differs, usable))
    different = [request for request, differs_ in zip(usable, results) if differs_]
    return Comparison(len(usable) - len(different), different, skipped)


def collect(folders: list[Path]) -> list[Path]:
    return sorted(path for folder in folders for path in folder.glob("*.json"))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", help="revision in git whose core is the reference, for example origin/main")
    parser.add_argument("--old", type=Path, help="finished core as the reference, instead of --base")
    parser.add_argument("--new", type=Path, help="finished core, instead of building the one of the working directory")
    parser.add_argument("--requests", type=Path, action="append", default=[], help="further folder with requests")
    parser.add_argument("--no-tests", action="store_true", help="do not record the requests of the tests")
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 1)
    parser.add_argument("--timeout", type=float, default=None, help="seconds per request and core")
    parser.add_argument("--save-board", type=Path, help="store the request for the board open in KiCad")
    parser.add_argument("--options", default="{}", help="options of the core for --save-board, as JSON")
    args = parser.parse_args(argv)

    if args.save_board:
        return save_board(args.save_board, json.loads(args.options))
    if bool(args.base) == bool(args.old):
        parser.error("give exactly one of --base and --old")

    old = core_path(args.old) if args.old else build_base(args.base)
    if args.new:
        new = core_path(args.new)
    else:
        target = ROOT / "target"
        if old == (target / "release" / executable_name()).resolve():
            # Building would replace the reference with the new core.
            parser.error(f"--old is the core the build writes to. Copy it first or give --new: {old}")
        new = build_core(ROOT, target)
    folders = list(args.requests)
    if not args.no_tests:
        record_requests(WORK / "requests")
        folders.append(WORK / "requests")
    requests = collect(folders)
    if not requests:
        print("No requests found.", file=sys.stderr)
        return 2

    result = compare(old, new, requests, jobs=args.jobs, timeout=args.timeout)
    for request in result.skipped:
        print(f"skipped (time limit): {request}")
    for request in result.different:
        print(f"DIFFERENT: {request}")
        print(f"  {old} run < {request}")
        print(f"  {new} run < {request}")
    compared = result.same + len(result.different)
    print(f"{result.same} of {compared} answers equal.")
    if result.different:
        return 1
    if not compared:
        print("No request was compared.", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
