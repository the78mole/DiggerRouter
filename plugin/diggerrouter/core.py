"""Findet und startet den Routing-Kern für die laufende Plattform.

Der Kern ist ein eigenständiges Programm in Rust. Das PCM-Paket enthält ihn für
jede unterstützte Plattform unter ``bin/<plattform>/``. Das Plugin wählt beim
Start das passende Programm aus.
"""

from __future__ import annotations

import json
import os
import platform
import stat
import subprocess
import sys
from pathlib import Path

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
    """Name des Unterverzeichnisses in ``bin/`` für eine Plattform."""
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
    """Pfad zum Routing-Kern für die laufende Plattform."""
    override = os.environ.get(ENV_OVERRIDE)
    if override:
        path = Path(override)
        if not path.is_file():
            raise CoreNotFoundError(f"{ENV_OVERRIDE} zeigt auf keine Datei: {path}")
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
            f"Kein Routing-Kern für die Plattform {platform_tag()} gefunden. "
            f"Im Paket vorhanden: {', '.join(available) or 'keine'}."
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
    try:
        response = json.loads(result.stdout)
    except json.JSONDecodeError:
        detail = result.stderr.strip() or f"Rückgabewert {result.returncode}"
        raise CoreError("no_response", f"Der Routing-Kern hat nicht geantwortet: {detail}") from None
    if not response.get("ok"):
        error = response.get("error") or {}
        raise CoreError(error.get("code", "unknown"), error.get("message", "Unbekannter Fehler"))
    return response["result"]


def board_status(board: dict, *, detail: bool = False, **kwargs) -> list[dict]:
    """Routing-Stand je Netz für eine Platine aus ``kicad_board.read_board``.

    Mit ``detail`` nennt der Kern für unfertige Netze unter ``islands`` die
    Gruppen verbundener Endpunkte als IDs der Pads.
    """
    return run_core("status", {"board": board, "detail": detail}, **kwargs)["nets"]


def route(board: dict, nets: list[str], *, timeout: float | None = 600.0, **kwargs) -> dict:
    """Routet die Netze in der gegebenen Reihenfolge.

    Das Ergebnis nennt die neuen ``tracks`` und ``vias`` und je Netz unter
    ``nets``, ob es vollständig ist und welche Verbindungen offen bleiben.
    """
    return run_core("route", {"board": board, "nets": list(nets)}, timeout=timeout, **kwargs)
