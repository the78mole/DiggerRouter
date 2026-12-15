"""Findet und startet den Routing-Kern für die laufende Plattform.

Der Kern ist ein eigenständiges Programm in Rust. Das PCM-Paket enthält ihn für
jede unterstützte Plattform unter ``bin/<plattform>/``. Das Plugin wählt beim
Start das passende Programm aus.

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

#: Version des Protokolls, muss zu ``SCHEMA`` im Kern passen.
SCHEMA = 1

#: Verzeichnis mit den Programmen des Kerns, je Plattform ein Unterverzeichnis.
BIN_DIR = Path(__file__).resolve().parent.parent / "bin"

#: Umgebungsvariable, mit der Entwickler einen selbst gebauten Kern vorgeben.
ENV_OVERRIDE = "DIGGERROUTER_CORE"

_ARCH_ALIASES = {
    "amd64": "x86_64",
    "x86_64": "x86_64",
    "x64": "x86_64",
    "arm64": "aarch64",
    "aarch64": "aarch64",
}


class CoreNotFoundError(RuntimeError):
    """Für die laufende Plattform liegt kein Routing-Kern im Paket."""


def platform_tag(system: str | None = None, machine: str | None = None) -> str:
    """Name des Unterverzeichnisses in ``bin/`` für eine Plattform (ARCH-015).

    @relation(ARCH-015, scope=function)
    """
    system = (system or sys.platform).lower()
    machine = (machine or platform.machine()).lower()
    arch = _ARCH_ALIASES.get(machine, machine)
    if system.startswith("darwin") or system == "macos":
        # Ein Programm für Intel und Apple Silicon zugleich.
        return "macos-universal"
    if system.startswith("win"):
        # Windows auf ARM führt das x86_64-Programm über die Emulation aus.
        return "windows-x86_64"
    if system.startswith("linux"):
        return f"linux-{arch}"
    return f"{system}-{arch}"


def executable_name(system: str | None = None) -> str:
    system = (system or sys.platform).lower()
    return "digger-core.exe" if system.startswith("win") else "digger-core"


def find_core(bin_dir: Path | None = None) -> Path:
    """Pfad zum Routing-Kern für die laufende Plattform (ARCH-015).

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
    """Setzt das Ausführungsrecht. Der Plugin-Manager von KiCad entpackt ohne."""
    if os.name == "nt":
        return
    mode = path.stat().st_mode
    wanted = mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH
    if mode != wanted:
        path.chmod(wanted)


def _popen_kwargs() -> dict:
    """Startet den Kern, ohne dass der Nutzer ein Fenster sieht (ARCH-005).

    @relation(ARCH-005, scope=function)
    """
    if os.name == "nt":
        # Kein Konsolenfenster aufblitzen lassen.
        return {"creationflags": subprocess.CREATE_NO_WINDOW}
    return {}


def core_version(path: Path | None = None, timeout: float = 10.0) -> dict:
    """Fragt den Kern nach seiner Version."""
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
    """Der Kern hat eine Anfrage abgelehnt oder ist abgestürzt."""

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
    """Schickt eine Anfrage an den Kern und gibt das Ergebnis zurück.

    Das Protokoll steht in ``core/src/protocol.rs``: eine Anfrage als JSON auf
    der Standardeingabe, eine Antwort als JSON auf der Standardausgabe.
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
        # Meldungen zum Stand vor der Antwort überspringen.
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
    """Routing-Stand je Netz für eine Platine aus ``kicad_board.read_board``.

    Mit ``detail`` nennt der Kern für unfertige Netze unter ``islands`` die
    Gruppen verbundener Endpunkte als IDs der Pads.

    @relation(RTE-013, scope=function)
    """
    return run_core("status", {"board": board, "detail": detail}, **kwargs)["nets"]


#: Ab diesem Stand des Ablaufs (``protocol`` in ``--version``) liest der Kern
#: nach der Anfrage Kommandos, statt auf das Ende der Eingabe zu warten (2),
#: kennt die Wahl der Winkel (3), die Kosten fremder Kupferflächen (4), die
#: Nachoptimierung (5) die Eingriffstiefe (6) und die Stufe "auflösen" (7). Ein älterer Kern
#: würde sie übergehen. Ab 12 nennt ``status`` die Endpunkte und die Länge je Lage,
#: ab 13 kennt der Kern die Breite der Leiterbahn je Netzklasse und Lage,
#: ab 14 die Höhe der Vias in der Leitungslänge und liegen bleibende Netze.
STREAM_PROTOCOL = 14

_stream_checked: set[str] = set()


def _require_stream(path: Path) -> None:
    """Lehnt einen Kern ab, der älter ist als das Plugin (ARCH-016).

    Ein älterer Kern wartete auf das Ende der Eingabe und antwortete nie.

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


#: Zeitlimit eines Routens in Millisekunden, bis es eine Einstellung dafür gibt.
TIME_LIMIT_MS = 600_000


def run_core_stream(
    command: str,
    payload: dict | None = None,
    *,
    on_event: Callable[[dict], None] | None = None,
    cancel: threading.Event | None = None,
    path: Path | None = None,
) -> dict:
    """Wie ``run_core``, für lange Anfragen.

    Der Kern meldet vor der Antwort seinen Stand, je Meldung eine Zeile mit
    dem Feld ``event``. ``on_event`` erhält diese Meldungen. Ist ``cancel``
    gesetzt, bekommt der Kern die Zeile ``cancel`` und antwortet mit dem
    Stand, den er erreicht hat (RTE-041).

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
                    pass  # Der Kern ist schon fertig.
                return

    threads = [threading.Thread(target=read_errors, daemon=True)]
    response = None
    try:
        threads[0].start()
        try:
            # Der Kern liest die ganze Anfrage, bevor er etwas schreibt.
            process.stdin.write(json.dumps(request, separators=(",", ":")) + "\n")
            process.stdin.flush()
        except OSError:
            pass  # Der Kern ist abgestürzt, die Ursache steht in seiner Fehlerausgabe.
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
            # Ein Fehler im Aufrufer: Der Kern soll nicht weiterrechnen.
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
    """Routet die Netze. Die Reihenfolge legt der Kern fest.

    ``timeout`` in Sekunden setzt das Zeitlimit des Laufs. Der Kern endet
    dann mit dem Stand, den er erreicht hat.

    Das Ergebnis nennt die neuen ``tracks`` und ``vias``, je Netz unter
    ``nets``, ob es vollständig ist und welche Verbindungen offen bleiben,
    und unter ``end``, warum der Lauf geendet hat. ``on_progress`` erhält
    vor jedem Netz den Stand, ``cancel`` bricht den Lauf ab.

    @relation(RTE-001, RTE-041, scope=function)
    """
    options = {"time_limit_ms": TIME_LIMIT_MS, **(options or {})}
    if timeout is not None:
        options["time_limit_ms"] = round(timeout * 1000)
    payload = {"board": board, "nets": list(nets), "options": options}
    return run_core_stream("route", payload, on_event=on_progress, cancel=cancel, **kwargs)
