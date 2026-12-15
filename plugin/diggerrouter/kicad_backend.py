"""Access of the plugin to the open board through the IPC API of KiCad.

@relation(ARCH-001, ARCH-006, scope=file)
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

from . import actions, routing_options
from .i18n import tr
from .actions import DissolveResult, RouteSummary
from .core_process import board_status
from .kicad_board import copper_layers, read_board
from .project_file import project_classes

#: Time to wait for an answer from KiCad in milliseconds. Reading large boards
#: takes several seconds.
TIMEOUT_MS = 15000

IDENTIFIER = "com.github.the78mole.diggerrouter"


class BackendUnavailable(Exception):
    """KiCad cannot be reached or has no board open."""


class BackendNoBoard(Exception):
    """KiCad is running but has no board open."""


class BackendBusy(Exception):
    """KiCad cannot answer right now, for example while the user is routing."""


def _connect() -> Any:
    from kipy import KiCad

    return KiCad(client_name=f"{IDENTIFIER}.signals", timeout_ms=TIMEOUT_MS)


def _kipy_errors() -> tuple:
    """Error classes of kicad-python and the codes for "KiCad is busy".

    Without kicad-python (tests with a placeholder connection) the classes are
    empty, ``except`` then catches nothing.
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
    """A copper zone as the "Settings" window names it."""

    id: str
    net: str
    name: str = ""
    layers: list[str] = field(default_factory=list)

    @property
    def label(self) -> str:
        where = ", ".join(self.layers) or tr("no copper layer")
        return tr("{net} on {where}", net=self.net, where=where) + (f" ({self.name})" if self.name else "")


@dataclass
class SettingsContext:
    """What the "Settings" window has to know about the board."""

    #: File of the settings. ``None`` as long as the board belongs to no saved
    #: project.
    path: Path | None
    #: Copper layers from top to bottom.
    layers: list[str] = field(default_factory=list)
    classes: list[str] = field(default_factory=list)
    options: routing_options.RoutingOptions = field(default_factory=routing_options.RoutingOptions)
    #: Copper zones with a net, in the order of display.
    zones: list[ZoneInfo] = field(default_factory=list)


def board_zones(board: Any) -> list[ZoneInfo]:
    """The copper zones of the board that belong to a net (RK-033).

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
    """Reads the routing state and carries out actions on the board.

    The connection is created on first access, that is in the worker thread of
    the window, and is rebuilt after a connection error.
    """

    def __init__(self, connect: Callable[[], Any] = _connect, status: Callable[..., list] = board_status):
        self._connect = connect
        self._status = status
        self._kicad: Any = None
        #: Name of the board read last. By it the window detects a change of
        #: the board.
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
        """Rips up the nets if at most ``allow_locked`` items are locked.

        If there are more than the user confirmed, the function deletes nothing and
        returns the current number (RTE-007).

        @relation(RTE-007, scope=function)
        """

        def run(board: Any) -> DissolveResult | int:
            routing = actions.collect_copper(board, nets)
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
        decide: Callable[[actions.CancelledState], str] | None = None,
        unlock: Callable[[int], bool] | None = None,
    ) -> RouteSummary:
        """Adds the missing connections of the nets (RTE-001).

        ``board_name`` is the board on which the user chose the nets. If another one
        is open by now, the function routes nothing. ``progress``, ``cancel``,
        ``decide`` and ``unlock`` as in ``actions.route``.

        @relation(RTE-001, ARCH-004, scope=function)
        """

        def run(board: Any) -> RouteSummary:
            if board_name is not None and getattr(board, "name", None) != board_name:
                raise actions.BoardChanged(tr("A different board is open in KiCad in the meantime. Nothing was routed."))
            extra = {"progress": progress, "cancel": cancel, "decide": decide, "unlock": unlock}
            return actions.route(board, nets, **{key: value for key, value in extra.items() if value is not None})

        return self._call(run)

    def settings_context(self) -> SettingsContext:
        """Layers, net classes and stored settings of the open board."""

        def run(board: Any) -> SettingsContext:
            path = routing_options.options_path(board)
            names = {getattr(netclass, "name", "") for netclass in project_classes(board)} | {"Default"}
            classes = ["Default", *sorted(name for name in names if name and name != "Default")]
            layers = [name for _, name in copper_layers(board)]
            return SettingsContext(path, layers, classes, routing_options.load(path), board_zones(board))

        return self._call(run)

    def selection(self) -> tuple[int, list[str]]:
        """Number of selected items in the PCB editor and their nets (PCB-002).

        @relation(PCB-002, scope=function)
        """

        def run(board: Any) -> tuple[int, list[str]]:
            items = list(board.get_selection())
            return len(items), actions.nets_of_selection(items)

        return self._call(run)

    def unfinished_nets(self) -> list[str]:
        return actions.unfinished_nets(self.status())


def settings_path_from(ask: Callable[[str], str], identifier: str) -> str | None:
    """Directory for settings of the plugin, asked for with ``ask``.

    KiCad 9 rejects exactly the valid identifiers (with dots) as invalid and
    accepts only names without a dot. Such a name then yields the directory
    that holds the settings of all plugins.

    @relation(ARCH-007, scope=function)
    """
    try:
        return ask(identifier)
    except Exception as error:  # noqa: BLE001 - second attempt only for this error
        # If KiCad does not answer at all, the second question would only cost
        # time.
        if "identifier" not in str(error):
            return None
    try:
        probe = "diggerrouter"
        path = Path(ask(probe))
    except Exception:  # noqa: BLE001 - without a path the defaults apply
        return None
    return str(path.parent / identifier) if path.name == probe else None


def plugin_settings_path() -> str | None:
    """Directory for settings of the plugin as KiCad names it."""
    try:
        from kipy import KiCad

        kicad = KiCad(timeout_ms=3000)
    except Exception:  # noqa: BLE001 - without a path the defaults apply
        return None
    return settings_path_from(kicad.get_plugin_settings_path, IDENTIFIER)


def shows_plugin_output(version: tuple[int, int, int] | None) -> bool:
    """Does this version of KiCad show what an action prints?

    From 10.0.1 on the output appears in the messages of KiCad. Before that
    the user does not see it, not with KiCad 9 either. Without a known version
    the old behaviour applies: one window too many does less harm than a
    message nobody sees.

    @relation(ARCH-007, scope=function)
    """
    return version is not None and version >= (10, 0, 1)


def kicad_version() -> tuple[int, int, int] | None:
    """Version of the running KiCad or ``None`` if it cannot be found out."""
    try:
        from kipy import KiCad

        version = KiCad(timeout_ms=3000).get_version()
        return int(version.major), int(version.minor), int(version.patch)
    except Exception:  # noqa: BLE001 - without a version the defaults apply
        return None
