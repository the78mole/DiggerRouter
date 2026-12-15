"""Finds and starts the routing core for the running platform.

The core is a standalone program in Rust. The PCM package contains it for every
supported platform under ``bin/<platform>/``. At start the plugin picks the
matching program.

@relation(ARCH-003, ARCH-014, scope=file)
"""

from __future__ import annotations

import json
import os
import platform
import stat
import subprocess
import sys
import threading
from pathlib import Path
from typing import Callable

from .i18n import tr

#: Version of the protocol, must match ``SCHEMA`` in the core.
SCHEMA = 1

#: Directory with the programs of the core, one subdirectory per platform.
BIN_DIR = Path(__file__).resolve().parent.parent / "bin"

#: Environment variable with which developers name a core they built
#: themselves.
ENV_OVERRIDE = "DIGGERROUTER_CORE"

_ARCH_ALIASES = {
    "amd64": "x86_64",
    "x86_64": "x86_64",
    "x64": "x86_64",
    "arm64": "aarch64",
    "aarch64": "aarch64",
}


class CoreNotFoundError(RuntimeError):
    """The package has no routing core for the running platform."""


def platform_tag(system: str | None = None, machine: str | None = None) -> str:
    """Name of the subdirectory in ``bin/`` for a platform (ARCH-015).

    @relation(ARCH-015, scope=function)
    """
    system = (system or sys.platform).lower()
    machine = (machine or platform.machine()).lower()
    arch = _ARCH_ALIASES.get(machine, machine)
    if system.startswith("darwin") or system == "macos":
        # One program for Intel and Apple Silicon at once.
        return "macos-universal"
    if system.startswith("win"):
        # Windows on ARM runs the x86_64 program through emulation.
        return "windows-x86_64"
    if system.startswith("linux"):
        return f"linux-{arch}"
    return f"{system}-{arch}"


def executable_name(system: str | None = None) -> str:
    system = (system or sys.platform).lower()
    return "digger-core.exe" if system.startswith("win") else "digger-core"


def find_core(bin_dir: Path | None = None) -> Path:
    """Path to the routing core for the running platform (ARCH-015).

    @relation(ARCH-015, scope=function)
    """
    override = os.environ.get(ENV_OVERRIDE)
    if override:
        path = Path(override)
        if not path.is_file():
            raise CoreNotFoundError(tr(
                "{variable} does not point to a file: {path}",
                variable=ENV_OVERRIDE,
                path=path,
            ))
        return path

    bin_dir = bin_dir or BIN_DIR
    path = bin_dir / platform_tag() / executable_name()
    if not path.is_file():
        available = (
            sorted(p.name for p in bin_dir.iterdir() if p.is_dir())
            if bin_dir.is_dir()
            else []
        )
        raise CoreNotFoundError(
            tr(
                "No routing core found for the platform {platform}. Available in the package: "
                "{available}.",
                platform=platform_tag(),
                available=', '.join(available) or tr('none'),
            )
        )
    _ensure_executable(path)
    return path


def _ensure_executable(path: Path) -> None:
    """Sets the execute permission. The plugin manager of KiCad unpacks
    without it."""
    if os.name == "nt":
        return
    mode = path.stat().st_mode
    wanted = mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH
    if mode != wanted:
        path.chmod(wanted)


def _popen_kwargs() -> dict:
    """Starts the core without the user seeing a window (ARCH-005).

    @relation(ARCH-005, scope=function)
    """
    if os.name == "nt":
        # Do not let a console window flash up.
        return {"creationflags": subprocess.CREATE_NO_WINDOW}
    return {}


def core_version(path: Path | None = None, timeout: float = 10.0) -> dict:
    """Asks the core for its version."""
    path = path or find_core()
    result = subprocess.run(
        [str(path), "--version"],
        capture_output=True,
        text=True,
        timeout=timeout,
        check=True,
        **_popen_kwargs(),
    )
    return json.loads(result.stdout)


class CoreError(RuntimeError):
    """The core rejected a request or crashed."""

    def __init__(self, code: str, message: str):
        super().__init__(f"{message} ({code})")
        self.code = code
        self.message = message


def run_core(
    command: str,
    payload: dict | None = None,
    *,
    path: Path | None = None,
    timeout: float | None = 120.0,
) -> dict:
    """Sends a request to the core and returns the result.

    The protocol is described in ``core/src/protocol.rs``: a request as JSON
    on standard input, an answer as JSON on standard output.
    """
    path = path or find_core()
    request = {"schema": SCHEMA, "command": command, **(payload or {})}
    result = subprocess.run(
        [str(path), "run"],
        input=json.dumps(request, separators=(",", ":")),
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=timeout,
        **_popen_kwargs(),
    )
    response = None
    for line in result.stdout.splitlines():
        # Skip messages about the state before the answer.
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(message, dict) and "event" not in message:
            response = message
    if response is None:
        detail = result.stderr.strip() or tr("return code {code}", code=result.returncode)
        raise CoreError("no_response", tr("The routing core did not answer: {detail}", detail=detail))
    if not response.get("ok"):
        error = response.get("error") or {}
        raise CoreError(error.get("code", "unknown"), error.get("message", tr("Unknown error")))
    return response["result"]


def board_status(board: dict, *, detail: bool = False, **kwargs) -> list[dict]:
    """Routing state per net for a board from ``kicad_board.read_board``.

    With ``detail`` the core names, for unfinished nets under ``islands``, the
    groups of connected endpoints as IDs of the pads.

    @relation(RTE-013, scope=function)
    """
    return run_core("status", {"board": board, "detail": detail}, **kwargs)["nets"]


#: From this level of the sequence on (``protocol`` in ``--version``) the core reads
#: commands after the request instead of waiting for the end of the input (2), knows the
#: choice of angles (3), the cost of foreign copper zones (4), the post-optimisation (5),
#: the intervention level (6) and the level "rip up" (7). An older core would ignore them.
#: From 12 on ``status`` names the endpoints and the length per layer, from 13 on the core
#: knows the track width per net class and layer, from 14 on the height of vias in the track
#: length and nets that stay in place.
STREAM_PROTOCOL = 14

_stream_checked: set[str] = set()


def _require_stream(path: Path) -> None:
    """Rejects a core that is older than the plugin (ARCH-016).

    An older core would wait for the end of the input and never answer.

    @relation(ARCH-016, scope=function)
    """
    key = f"{path}:{path.stat().st_mtime_ns}"
    if key in _stream_checked:
        return
    try:
        protocol = core_version(path).get("protocol", 1)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        raise CoreError("no_response", tr("The routing core does not state its version: {error}", error=error)) from error
    if not isinstance(protocol, int) or protocol < STREAM_PROTOCOL:
        raise CoreError(
            "incompatible_core",
            tr(
                "The routing core {path} is older than the plugin and cannot route. Please "
                "reinstall the plugin.",
                path=path,
            ),
        )
    _stream_checked.add(key)


#: Time limit of a routing run in milliseconds, until there is a setting for it.
TIME_LIMIT_MS = 600_000


def run_core_stream(
    command: str,
    payload: dict | None = None,
    *,
    on_event: Callable[[dict], None] | None = None,
    cancel: threading.Event | None = None,
    path: Path | None = None,
) -> dict:
    """Like ``run_core``, for long requests.

    Before the answer the core reports its state, one line with the field
    ``event`` per message. ``on_event`` receives these messages. Once
    ``cancel`` is set, the core gets the line ``cancel`` and answers with the
    state it has reached (RTE-041).

    @relation(RTE-041, scope=function)
    """
    path = path or find_core()
    _require_stream(path)
    request = {"schema": SCHEMA, "command": command, **(payload or {})}
    process = subprocess.Popen(
        [str(path), "run"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        **_popen_kwargs(),
    )
    errors: list[str] = []
    done = threading.Event()

    def read_errors() -> None:
        errors.append(process.stderr.read())

    def watch_cancel() -> None:
        while not done.is_set():
            if cancel.wait(0.05):
                try:
                    process.stdin.write("cancel\n")
                    process.stdin.flush()
                except (OSError, ValueError):
                    pass  # The core has already finished.
                return

    threads = [threading.Thread(target=read_errors, daemon=True)]
    response = None
    try:
        threads[0].start()
        try:
            # The core reads the whole request before it writes anything.
            process.stdin.write(json.dumps(request, separators=(",", ":")) + "\n")
            process.stdin.flush()
        except OSError:
            pass  # The core crashed, the cause is in its error output.
        if cancel is not None:
            threads.append(threading.Thread(target=watch_cancel, daemon=True))
            threads[-1].start()
        for line in process.stdout:
            try:
                message = json.loads(line)
            except json.JSONDecodeError:
                continue
            if "event" in message:
                if on_event is not None:
                    on_event(message)
            else:
                response = message
    finally:
        done.set()
        for thread in threads[1:]:
            thread.join()
        try:
            process.stdin.close()
        except OSError:
            pass
        if process.poll() is None and response is None:
            # An error in the caller: the core shall not keep computing.
            process.kill()
        process.wait()
        threads[0].join()
        process.stdout.close()
        process.stderr.close()
    if response is None:
        detail = "".join(errors).strip() or tr("return code {code}", code=process.returncode)
        raise CoreError("no_response", tr("The routing core did not answer: {detail}", detail=detail))
    if not response.get("ok"):
        error = response.get("error") or {}
        raise CoreError(error.get("code", "unknown"), error.get("message", tr("Unknown error")))
    return response["result"]


def route(
    board: dict,
    nets: list[str],
    *,
    options: dict | None = None,
    on_progress: Callable[[dict], None] | None = None,
    cancel: threading.Event | None = None,
    timeout: float | None = None,
    **kwargs,
) -> dict:
    """Routes the nets. The core determines the order.

    ``timeout`` in seconds sets the time limit of the run. The core then ends
    with the state it has reached.

    The result names the new ``tracks`` and ``vias``, per net under ``nets``
    whether it is complete and which connections stay open, and under ``end``
    why the run ended. ``on_progress`` receives the state before every net,
    ``cancel`` cancels the run.

    @relation(RTE-001, RTE-041, scope=function)
    """
    options = {"time_limit_ms": TIME_LIMIT_MS, **(options or {})}
    if timeout is not None:
        options["time_limit_ms"] = round(timeout * 1000)
    payload = {"board": board, "nets": list(nets), "options": options}
    return run_core_stream("route", payload, on_event=on_progress, cancel=cancel, **kwargs)
