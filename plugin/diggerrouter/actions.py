"""Aktionen des Plugins auf der Platine: Netze routen und auflösen.

Jede Aktion läuft in einem einzigen Commit der IPC-API. KiCad legt dafür genau
einen Undo-Schritt an (RTE-040).
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Callable, Iterable


@dataclass
class NetRouting:
    """Die Leiterbahnen und Vias der gewählten Netze."""

    items: list = field(default_factory=list)
    #: Zahl der Leiterbahnen und Vias je Netz.
    per_net: dict[str, int] = field(default_factory=dict)
    #: Zahl der gesperrten Leiterbahnen und Vias je Netz.
    locked_per_net: dict[str, int] = field(default_factory=dict)

    @property
    def locked(self) -> int:
        return sum(self.locked_per_net.values())


@dataclass
class DissolveResult:
    """Was ein Auflösen entfernt hat."""

    removed: int = 0
    locked: int = 0
    nets: list[str] = field(default_factory=list)


def collect_routing(board: Any, nets: Iterable[str]) -> NetRouting:
    """Sammelt alle Leiterbahnen und Vias der Netze (RTE-003).

    Dazu gehören auch von Hand verlegte und gesperrte Elemente (RTE-004).
    Pads, Kupferflächen und Grafik bleiben unberührt.
    """
    wanted = set(nets)
    routing = NetRouting()
    for item in [*board.get_tracks(), *board.get_vias()]:
        name = item.net.name
        if name not in wanted:
            continue
        routing.items.append(item)
        routing.per_net[name] = routing.per_net.get(name, 0) + 1
        if getattr(item, "locked", False):
            routing.locked_per_net[name] = routing.locked_per_net.get(name, 0) + 1
    return routing


def commit_message(action: str, nets: list[str]) -> str:
    """Text des Undo-Schritts, zum Beispiel ``DiggerRouter: GND auflösen``."""
    if len(nets) == 1:
        return f"DiggerRouter: {nets[0]} {action}"
    return f"DiggerRouter: {len(nets)} Netze {action}"


def dissolve(board: Any, routing: NetRouting) -> DissolveResult:
    """Löscht die gesammelten Leiterbahnen und Vias in einem Undo-Schritt.

    Die Rückfrage vor dem Löschen gesperrter Elemente (RTE-007) stellt der
    Aufrufer, bevor er diese Funktion ruft.
    """
    nets = sorted(routing.per_net)
    result = DissolveResult(nets=nets)
    if not routing.items:
        return result
    commit = board.begin_commit()
    try:
        board.remove_items(routing.items)
        board.push_commit(commit, commit_message("auflösen", nets))
    except BaseException:
        try:
            board.drop_commit(commit)
        except Exception:  # noqa: BLE001 - der erste Fehler ist der wichtige
            pass
        raise
    result.removed = len(routing.items)
    result.locked = routing.locked
    return result


@dataclass
class RouteResult:
    """Was ein Routen verlegt hat."""

    #: Netze, für die der Kern etwas zu tun hatte, in der Reihenfolge des Routens.
    nets: list[str] = field(default_factory=list)
    tracks: int = 0
    vias: int = 0
    #: Meldungen des Kerns zu den Netzen, die unvollständig geblieben sind
    #: (RTE-006): ``name`` und ``open`` mit den offenen Verbindungen.
    incomplete: list[dict] = field(default_factory=list)
    #: Netze fremder Kupferflächen, durch die neue Leiterbahnen laufen.
    crossed_zones: list[str] = field(default_factory=list)


class BoardChanged(Exception):
    """Die Platine ist nicht mehr die, für die die Aktion gedacht war."""


#: Routing-Stände, bei denen es für "routen" etwas zu tun gibt.
UNFINISHED = ("unrouted", "partial")


def unfinished_nets(status: list[dict], names: Iterable[str] | None = None) -> list[str]:
    """Die unfertigen Netze, kurze zuerst.

    Mit ``names`` nur die genannten. Kurze Netze zuerst zu verlegen lässt den
    langen mehr Platz, als es umgekehrt der Fall wäre.
    """
    wanted = None if names is None else set(names)
    rows = [
        net
        for net in status
        if net["state"] in UNFINISHED and (wanted is None or net["name"] in wanted)
    ]
    rows.sort(key=lambda net: (net["min_length"], net["name"]))
    return [net["name"] for net in rows]


def build_items(board: Any, result: dict) -> list:
    """Leiterbahnen und Vias des Kerns als Objekte der IPC-API."""
    from kipy.board_types import Track, Via, ViaType
    from kipy.geometry import Vector2

    from .kicad_board import copper_layers

    nets = {net.name: net for net in board.get_nets()}
    layers = {name: layer for layer, name in copper_layers(board)}
    items = []
    for model in result["tracks"]:
        track = Track()
        track.start = Vector2.from_xy(*model["start"])
        track.end = Vector2.from_xy(*model["end"])
        track.width = model["width"]
        track.layer = layers[model["layer"]]
        track.net = nets[model["net"]]
        items.append(track)
    for model in result["vias"]:
        via = Via()
        via.type = ViaType.VT_THROUGH
        via.position = Vector2.from_xy(*model["position"])
        via.diameter = model["diameter"]
        via.drill_diameter = model["drill"]
        via.net = nets[model["net"]]
        items.append(via)
    return items


def route(
    board: Any,
    nets: Iterable[str],
    *,
    read: Callable[[Any], dict] | None = None,
    status: Callable[[dict], list] | None = None,
    solve: Callable[[dict, list], dict] | None = None,
    build: Callable[[Any, dict], list] | None = None,
) -> RouteResult:
    """Routet die fehlenden Verbindungen der Netze in einem Undo-Schritt.

    Vorhandene Leiterbahnen und Vias bleiben unverändert (RTE-001). Was der
    Kern verlegen konnte, bleibt auch dann, wenn ein Netz unvollständig ist
    (RTE-006).
    """
    from . import core, kicad_board

    read = read or kicad_board.read_board
    status = status or core.board_status
    solve = solve or core.route
    build = build or build_items

    model = read(board)
    # Woran sich erkennen lässt, ob während der Rechnung jemand anderes
    # Leiterbahnen verlegt oder gelöscht hat.
    before = (len(model.get("tracks", ())), len(model.get("vias", ())))
    todo = unfinished_nets(status(model), nets)
    result = RouteResult(nets=todo)
    if not todo:
        return result
    solved = solve(model, todo)
    result.incomplete = [net for net in solved["nets"] if not net["complete"]]
    result.tracks = len(solved["tracks"])
    result.vias = len(solved["vias"])
    result.crossed_zones = list(solved.get("crossed_zones", []))
    if result.tracks + result.vias == 0:
        return result
    if (len(board.get_tracks()), len(board.get_vias())) != before:
        # Das Ergebnis passt nicht mehr zur Platine, es könnte Abstände verletzen.
        raise BoardChanged(
            "Die Platine hat sich während des Routens geändert. Es wurde nichts verlegt. Bitte noch einmal routen."
        )
    items = build(board, solved)
    commit = board.begin_commit()
    try:
        board.create_items(items)
        board.push_commit(commit, commit_message("routen", todo))
    except BaseException:
        try:
            board.drop_commit(commit)
        except Exception:  # noqa: BLE001 - der erste Fehler ist der wichtige
            pass
        raise
    return result


def _count(number: int, one: str, many: str) -> str:
    return f"1 {one}" if number == 1 else f"{number} {many}"


def _pad_name(pad: dict) -> str:
    return f"{pad['component'] or '?'}.{pad['pin'] or '?'}"


def open_connections(incomplete: list[dict], display: Callable[[str], str] = str, limit: int = 8) -> str:
    """Die offenen Verbindungen als Text, je Zeile ein Netz (RTE-006, RK-072)."""
    lines = []
    for net in incomplete[:limit]:
        pairs = [f"{_pad_name(c['from'])} – {_pad_name(c['to'])}" for c in net["open"][:4]]
        if len(net["open"]) > 4:
            pairs.append("…")
        line = f"{display(net['name'])}: {', '.join(pairs)}"
        if net.get("search_limit"):
            # Kein Beweis, dass es keinen Weg gibt.
            line += " (Suche an ihrer Grenze abgebrochen)"
        lines.append(line)
    if len(incomplete) > limit:
        lines.append(f"… und {len(incomplete) - limit} weitere Netze")
    return "\n".join(lines)


def route_summary(result: RouteResult, display: Callable[[str], str] = str) -> str:
    """Rückmeldung nach dem Routen in einem Satz (UR-011)."""
    if not result.nets:
        return "Es gab nichts zu routen."
    label = display(result.nets[0]) if len(result.nets) == 1 else f"{len(result.nets)} Netze"
    laid = _count(result.tracks, "Leiterbahn", "Leiterbahnen")
    if result.vias:
        laid += f" und {_count(result.vias, 'Via', 'Vias')}"
    undo = " Rückgängig mit Strg+Z im PCB-Editor." if result.tracks + result.vias else ""
    if not result.incomplete:
        return f"{label} geroutet: {laid} verlegt.{undo}"
    if len(result.nets) == 1:
        return f"{label} ist unvollständig geblieben: {laid} verlegt.{undo}"
    done = len(result.nets) - len(result.incomplete)
    return f"{done} von {len(result.nets)} Netzen vollständig geroutet: {laid} verlegt.{undo}"


def zone_hint(result: RouteResult, display: Callable[[str], str] = str) -> str:
    """Hinweis, wenn neue Leiterbahnen durch fremde Kupferflächen laufen.

    Das Plugin füllt die Flächen nicht selbst neu: KiCad legte dafür einen
    zweiten Undo-Schritt an (RTE-040).
    """
    if not result.crossed_zones:
        return ""
    names = ", ".join(display(name) for name in result.crossed_zones[:5])
    if len(result.crossed_zones) > 5:
        names += " …"
    area = "die Kupferfläche von" if len(result.crossed_zones) == 1 else "Kupferflächen von"
    return (
        f"Neue Leiterbahnen laufen durch {area} {names}. "
        "Bitte die Flächen neu füllen (Taste B) und danach den Stand dieser Netze prüfen."
    )


def nets_of_selection(items: Iterable[Any]) -> list[str]:
    """Die Netze der Auswahl im PCB-Editor (PCB-002).

    Pads, Leiterbahnen, Vias und Kupferflächen nennen ihr Netz selbst. Bei
    Bauteilen zählen die Netze ihrer Pads: So kommt eine Auswahl aus dem
    Schaltplan im PCB-Editor an.
    """
    names: set[str] = set()
    for item in items:
        name = getattr(getattr(item, "net", None), "name", "")
        if name:
            names.add(name)
            continue
        definition = getattr(item, "definition", None)
        for pad in getattr(definition, "pads", None) or ():
            name = getattr(getattr(pad, "net", None), "name", "")
            if name:
                names.add(name)
    return sorted(names)
