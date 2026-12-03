"""Zugriff der Signalliste auf die offene Platine über die IPC-API von KiCad."""

from __future__ import annotations

from typing import Any, Callable

from . import actions
from .actions import DissolveResult
from .core import board_status
from .kicad_board import read_board

#: Wartezeit auf eine Antwort von KiCad in Millisekunden. Das Auslesen großer
#: Platinen braucht mehrere Sekunden.
TIMEOUT_MS = 15000

IDENTIFIER = "com.github.the78mole.diggerrouter"


class BackendUnavailable(Exception):
    """KiCad ist nicht erreichbar oder hat keine Platine offen."""


class BackendBusy(Exception):
    """KiCad kann gerade nicht antworten, zum Beispiel während der Nutzer routet."""


def _connect() -> Any:
    from kipy import KiCad

    return KiCad(client_name=f"{IDENTIFIER}.signals", timeout_ms=TIMEOUT_MS)


class KiCadBackend:
    """Liest den Routing-Stand und führt Aktionen auf der Platine aus.

    Die Verbindung entsteht beim ersten Zugriff, also im Arbeits-Thread des
    Fensters, und wird nach einem Verbindungsfehler neu aufgebaut.
    """

    def __init__(self, connect: Callable[[], Any] = _connect, status: Callable[..., list] = board_status):
        self._connect = connect
        self._status = status
        self._kicad: Any = None

    def _call(self, function: Callable[[Any], Any]) -> Any:
        from kipy.errors import ApiError
        from kipy.errors import ConnectionError as KiCadConnectionError
        from kipy.proto.common import ApiStatusCode

        try:
            if self._kicad is None:
                self._kicad = self._connect()
            return function(self._kicad.get_board())
        except KiCadConnectionError as error:
            self._kicad = None
            raise BackendUnavailable(str(error)) from error
        except ApiError as error:
            if error.code in (ApiStatusCode.AS_BUSY, ApiStatusCode.AS_NOT_READY, ApiStatusCode.AS_TIMEOUT):
                raise BackendBusy(str(error)) from error
            if "at least one board" in str(error):
                raise BackendUnavailable("In KiCad ist keine Platine offen.") from error
            raise

    def status(self) -> list[dict]:
        return self._status(self._call(read_board))

    def dissolve(self, nets: list[str], allow_locked: bool) -> DissolveResult | int:
        def run(board: Any) -> DissolveResult | int:
            routing = actions.collect_routing(board, nets)
            if routing.locked and not allow_locked:
                return routing.locked
            return actions.dissolve(board, routing)

        return self._call(run)


def plugin_settings_path() -> str | None:
    """Verzeichnis für Einstellungen des Plugins, wie KiCad es nennt."""
    try:
        from kipy import KiCad

        return KiCad(timeout_ms=3000).get_plugin_settings_path(IDENTIFIER)
    except Exception:  # noqa: BLE001 - ohne Pfad gelten die Vorgaben
        return None
