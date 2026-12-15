"""Zugriff des Plugins auf die offene Platine über die IPC-API von KiCad.

@relation(ARCH-001, ARCH-006, scope=file)
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

from . import actions, routing_options
from .i18n import tr
from .actions import DissolveResult, RouteResult
from .core import board_status
from .kicad_board import copper_layers, project_classes, read_board

#: Wartezeit auf eine Antwort von KiCad in Millisekunden. Das Auslesen großer
#: Platinen braucht mehrere Sekunden.
TIMEOUT_MS = 15000

IDENTIFIER = "com.github.the78mole.diggerrouter"


class BackendUnavailable(Exception):
    """KiCad ist nicht erreichbar oder hat keine Platine offen."""


class BackendNoBoard(Exception):
    """KiCad läuft, hat aber keine Platine offen."""


class BackendBusy(Exception):
    """KiCad kann gerade nicht antworten, zum Beispiel während der Nutzer routet."""


def _connect() -> Any:
    from kipy import KiCad

    return KiCad(client_name=f"{IDENTIFIER}.signals", timeout_ms=TIMEOUT_MS)


def _kipy_errors() -> tuple:
    """Fehlerklassen von kicad-python und die Codes für "KiCad ist beschäftigt".

    Ohne kicad-python (Tests mit einer Platzhalter-Verbindung) sind die
    Klassen leer, ``except`` fängt dann nichts.
    """
    try:
        from kipy.errors import ApiError
        from kipy.errors import ConnectionError as KiCadConnectionError
        from kipy.proto.common import ApiStatusCode
    except ImportError:
        return (), (), ()
    busy = (ApiStatusCode.AS_BUSY, ApiStatusCode.AS_NOT_READY, ApiStatusCode.AS_TIMEOUT)
    return ApiError, KiCadConnectionError, busy


@dataclass
class ZoneInfo:
    """Eine Kupferfläche, wie das Fenster "Einstellungen" sie nennt."""

    id: str
    net: str
    name: str = ""
    layers: list[str] = field(default_factory=list)

    @property
    def label(self) -> str:
        where = ", ".join(self.layers) or tr("no copper layer")
        return tr("{net} on {where}", net=self.net, where=where) + (f" ({self.name})" if self.name else "")


@dataclass
class RoutingContext:
    """Was das Fenster "Einstellungen" über die Platine wissen muss."""

    #: Datei der Einstellungen. ``None``, solange die Platine zu keinem
    #: gespeicherten Projekt gehört.
    path: Path | None
    #: Kupferlagen von oben nach unten.
    layers: list[str] = field(default_factory=list)
    classes: list[str] = field(default_factory=list)
    options: routing_options.RoutingOptions = field(default_factory=routing_options.RoutingOptions)
    #: Kupferflächen mit Netz, in der Reihenfolge der Anzeige.
    zones: list[ZoneInfo] = field(default_factory=list)


def board_zones(board: Any) -> list[ZoneInfo]:
    """Die Kupferflächen der Platine, die zu einem Netz gehören (RK-033).

    @relation(RK-033, scope=function)
    """
    names = dict(copper_layers(board))
    zones = []
    for zone in board.get_zones():
        net = zone.net
        if zone.is_rule_area() or net is None or not net.name:
            continue
        layers = [names[layer] for layer in zone.layers if layer in names]
        zones.append(ZoneInfo(zone.id.value, net.name, zone.name or "", layers))
    return sorted(zones, key=lambda zone: (zone.net, zone.layers, zone.name, zone.id))


class KiCadBackend:
    """Liest den Routing-Stand und führt Aktionen auf der Platine aus.

    Die Verbindung entsteht beim ersten Zugriff, also im Arbeits-Thread des
    Fensters, und wird nach einem Verbindungsfehler neu aufgebaut.
    """

    def __init__(self, connect: Callable[[], Any] = _connect, status: Callable[..., list] = board_status):
        self._connect = connect
        self._status = status
        self._kicad: Any = None
        #: Name der zuletzt gelesenen Platine. Daran erkennt das Fenster
        #: einen Wechsel der Platine.
        self.board_name: str | None = None

    def _call(self, function: Callable[[Any], Any]) -> Any:
        api_error, connection_error, busy_codes = _kipy_errors()
        try:
            if self._kicad is None:
                self._kicad = self._connect()
            board = self._kicad.get_board()
            self.board_name = getattr(board, "name", None)
            return function(board)
        except connection_error as error:
            self._kicad = None
            raise BackendUnavailable(str(error)) from error
        except api_error as error:
            if error.code in busy_codes:
                raise BackendBusy(str(error)) from error
            if "at least one board" in str(error):
                self.board_name = None
                raise BackendNoBoard(tr("No board is open in KiCad.")) from error
            raise

    def status(self) -> list[dict]:
        return self._status(self._call(read_board))

    def dissolve(self, nets: list[str], allow_locked: int) -> DissolveResult | int:
        """Löst die Netze auf, wenn höchstens ``allow_locked`` Elemente gesperrt sind.

        Sind es mehr, als der Nutzer bestätigt hat, löscht die Funktion nichts
        und gibt die aktuelle Zahl zurück (RTE-007).

        @relation(RTE-007, scope=function)
        """

        def run(board: Any) -> DissolveResult | int:
            routing = actions.collect_routing(board, nets)
            if routing.locked > allow_locked:
                return routing.locked
            return actions.dissolve(board, routing)

        return self._call(run)

    def route(
        self,
        nets: list[str],
        board_name: str | None = None,
        *,
        progress: Callable[[dict], None] | None = None,
        cancel: Any = None,
        decide: Callable[[actions.Cancelled], str] | None = None,
        unlock: Callable[[int], bool] | None = None,
    ) -> RouteResult:
        """Ergänzt die fehlenden Verbindungen der Netze (RTE-001).

        ``board_name`` ist die Platine, auf der der Nutzer die Netze gewählt
        hat. Ist inzwischen eine andere offen, routet die Funktion nichts.
        ``progress``, ``cancel``, ``decide`` und ``unlock`` wie bei ``actions.route``.

        @relation(RTE-001, ARCH-004, scope=function)
        """

        def run(board: Any) -> RouteResult:
            if board_name is not None and getattr(board, "name", None) != board_name:
                raise actions.BoardChanged(tr("A different board is open in KiCad in the meantime. Nothing was routed."))
            extra = {"progress": progress, "cancel": cancel, "decide": decide, "unlock": unlock}
            return actions.route(board, nets, **{key: value for key, value in extra.items() if value is not None})

        return self._call(run)

    def routing_context(self) -> RoutingContext:
        """Lagen, Netzklassen und gespeicherte Einstellungen der offenen Platine."""

        def run(board: Any) -> RoutingContext:
            path = routing_options.options_path(board)
            names = {getattr(netclass, "name", "") for netclass in project_classes(board)} | {"Default"}
            classes = ["Default", *sorted(name for name in names if name and name != "Default")]
            layers = [name for _, name in copper_layers(board)]
            return RoutingContext(path, layers, classes, routing_options.load(path), board_zones(board))

        return self._call(run)

    def selection(self) -> tuple[int, list[str]]:
        """Zahl der ausgewählten Elemente im PCB-Editor und ihre Netze (PCB-002).

        @relation(PCB-002, scope=function)
        """

        def run(board: Any) -> tuple[int, list[str]]:
            items = list(board.get_selection())
            return len(items), actions.nets_of_selection(items)

        return self._call(run)

    def unfinished_nets(self) -> list[str]:
        return actions.unfinished_nets(self.status())


def settings_path_from(ask: Callable[[str], str], identifier: str) -> str | None:
    """Verzeichnis für Einstellungen des Plugins, erfragt mit ``ask``.

    KiCad 9 weist gerade die gültigen Kennungen (mit Punkten) als ungültig
    ab und nimmt nur Namen ohne Punkt an. Dann nennt ein solcher Name das
    Verzeichnis, in dem die Einstellungen aller Plugins liegen.

    @relation(ARCH-007, scope=function)
    """
    try:
        return ask(identifier)
    except Exception as error:  # noqa: BLE001 - zweiter Versuch nur bei diesem Fehler
        # Antwortet KiCad gar nicht, kostete die zweite Frage nur Zeit.
        if "identifier" not in str(error):
            return None
    try:
        probe = "diggerrouter"
        path = Path(ask(probe))
    except Exception:  # noqa: BLE001 - ohne Pfad gelten die Vorgaben
        return None
    return str(path.parent / identifier) if path.name == probe else None


def plugin_settings_path() -> str | None:
    """Verzeichnis für Einstellungen des Plugins, wie KiCad es nennt."""
    try:
        from kipy import KiCad

        kicad = KiCad(timeout_ms=3000)
    except Exception:  # noqa: BLE001 - ohne Pfad gelten die Vorgaben
        return None
    return settings_path_from(kicad.get_plugin_settings_path, IDENTIFIER)


def shows_plugin_output(version: tuple[int, int, int] | None) -> bool:
    """Zeigt diese Version von KiCad, was eine Aktion ausgibt?

    Ab 10.0.1 stehen die Ausgaben in den Meldungen von KiCad. Davor sieht
    der Nutzer sie nicht, auch nicht mit KiCad 9. Ohne bekannte Version
    gilt das Alte: Ein Fenster zu viel schadet weniger als eine Meldung,
    die niemand sieht.

    @relation(ARCH-007, scope=function)
    """
    return version is not None and version >= (10, 0, 1)


def kicad_version() -> tuple[int, int, int] | None:
    """Version des laufenden KiCad oder ``None``, wenn sie nicht zu erfahren ist."""
    try:
        from kipy import KiCad

        version = KiCad(timeout_ms=3000).get_version()
        return int(version.major), int(version.minor), int(version.patch)
    except Exception:  # noqa: BLE001 - ohne Version gelten die Vorgaben
        return None
