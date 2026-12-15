"""Aktionen des Plugins auf der Platine: Netze routen und auflösen.

Jede Aktion läuft in einem einzigen Commit der IPC-API. KiCad legt dafür genau
einen Undo-Schritt an (RTE-040).

@relation(RTE-040, scope=file)
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Callable, Iterable

from .i18n import N_, decimal, tr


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

    @relation(RTE-003, RTE-004, scope=function)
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
    """Text des Undo-Schritts, deutsch zum Beispiel ``DiggerRouter: GND auflösen``.

    ``action`` ist ``route`` oder ``dissolve``.
    """
    one = len(nets) == 1
    if action == "dissolve":
        if one:
            return tr("DiggerRouter: rip up {net}", net=nets[0])
        return tr("DiggerRouter: rip up {count} nets", count=len(nets))
    if one:
        return tr("DiggerRouter: route {net}", net=nets[0])
    return tr("DiggerRouter: route {count} nets", count=len(nets))


def dissolve(board: Any, routing: NetRouting) -> DissolveResult:
    """Löscht die gesammelten Leiterbahnen und Vias in einem Undo-Schritt.

    Die Rückfrage vor dem Löschen gesperrter Elemente (RTE-007) stellt der
    Aufrufer, bevor er diese Funktion ruft.

    @relation(RTE-007, scope=function)
    """
    nets = sorted(routing.per_net)
    result = DissolveResult(nets=nets)
    if not routing.items:
        return result
    commit = board.begin_commit()
    try:
        board.remove_items(routing.items)
        board.push_commit(commit, commit_message("dissolve", nets))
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
    # @relation(RTE-006, scope=line)
    incomplete: list[dict] = field(default_factory=list)
    #: Netze fremder Kupferflächen, durch die neue Leiterbahnen laufen.
    crossed_zones: list[str] = field(default_factory=list)
    #: Inseln von Kupferflächen, von denen neues Kupfer Pads abtrennt
    #: (RK-034): ``net``, ``zone``, ``layer`` und ``pads``.
    # @relation(RK-034, scope=line)
    cut_zones: list[dict] = field(default_factory=list)
    #: Abstandsverletzungen, die die Platine schon vor dem Routen enthielt
    #: (RK-074): ``kind`` (``clearance`` oder ``edge``), ``a`` und ``b`` mit
    #: ``kind``, ``id`` und ``net``, dazu ``layer`` und ``clearance``. Beim
    #: Platinenrand fehlt ``b``.
    # @relation(RK-074, scope=line)
    existing_violations: list[dict] = field(default_factory=list)
    #: Eigene Regeln der Platine zur Leiterbahnbreite, die das Plugin nicht
    #: auswerten konnte (RK-040).
    # @relation(RK-040, scope=line)
    skipped_rules: list[str] = field(default_factory=list)
    #: Eigene Regeln zu Leitungslänge und Längengleichheit, deren Bedingung
    #: das Plugin nicht auswerten konnte (RTE-031).
    # @relation(RTE-031, scope=line)
    skipped_length_rules: list[str] = field(default_factory=list)
    #: Warum der Lauf geendet hat (RK-070): ``complete``, ``passes``,
    #: ``stagnation``, ``time_limit`` oder ``cancelled``.
    # @relation(RK-070, scope=line)
    end: str = "complete"
    #: Zahl der Durchgänge (RK-050). 0, wenn der Kern nicht gelaufen ist.
    # @relation(RK-050, scope=line)
    passes: int = 0
    #: Zahl der Läufe des Kerns: mehr als einer, wenn er das Routing
    #: wiederholt hat (RK-059).
    # @relation(RK-059, scope=line)
    attempts: int = 1
    #: Was der Nutzer nach einem Abbruch verworfen hat (RTE-042):
    #: Zahl der Leiterbahnen und Vias, die der Kern verlegt hatte.
    # @relation(RTE-042, scope=line)
    discarded: int = 0
    #: Netze, deren Netzklasse vom Routen ausgeschlossen ist (RK-043).
    # @relation(RK-043, scope=line)
    excluded: list[str] = field(default_factory=list)
    #: Netze, deren Kupfer für die neuen Verbindungen ausgewichen ist
    #: (RTE-031), und die Zahl der Leiterbahnen und Vias, die der Kern
    #: dafür entfernt und neu verlegt hat.
    # @relation(RTE-031, scope=range_start)
    shoved: list[str] = field(default_factory=list)
    moved: int = 0
    # @relation(RTE-031, scope=range_end)
    #: Die davon, deren Kupfer der Kern aufgelöst hat (RTE-032): Ob er sie
    #: wieder verbinden konnte, steht bei den offenen Verbindungen.
    # @relation(RTE-032, scope=line)
    dissolved: list[str] = field(default_factory=list)
    #: Meldungen zu Netzen, die nicht gewählt waren, deren Kupfer der Kern
    #: aufgelöst hat und die er nicht wieder vollständig verbinden konnte
    #: (RTE-034): ``name`` und ``open`` wie bei ``incomplete``.
    # @relation(RTE-034, scope=line)
    reopened: list[dict] = field(default_factory=list)
    #: Zahl der gesperrten Leiterbahnen und Vias, die einer offenen
    #: Verbindung im Weg sind und liegen geblieben sind (RTE-035).
    # @relation(RTE-035, scope=line)
    locked_in_way: int = 0


#: Antworten auf die Rückfrage nach einem Abbruch (RTE-042).
# @relation(RTE-042, scope=line)
KEEP = "keep"
#: Nur was der Lauf für das Netz verlegt hat, an dem er gerade arbeitete.
DROP_ACTIVE = "drop_active"
#: Alles, was der Lauf verlegt hat.
RESTORE = "restore"


@dataclass
class Cancelled:
    """Stand eines abgebrochenen Laufs, für die Rückfrage (RTE-042).

    @relation(RTE-042, scope=class)
    """

    tracks: int = 0
    vias: int = 0
    #: Zahl der Netze, für die der Lauf etwas verlegt hat.
    nets: int = 0
    #: Das Netz, an dem der Kern beim Abbruch arbeitete, wenn es
    #: unvollständig geblieben ist und schon etwas dafür verlegt war.
    active: str | None = None
    #: Zahl der Leiterbahnen und Vias, die der Lauf für dieses Netz verlegt hat.
    active_items: int = 0


def cancelled_state(solved: dict) -> Cancelled:
    items = [*solved["tracks"], *solved["vias"]]
    # Ist Kupfer ausgewichen, hängen die Netze aneinander: Das Verlegte
    # eines einzelnen ließe sich nicht mehr für sich entfernen.
    active = None if solved.get("removed_tracks") or solved.get("removed_vias") else solved.get("active")
    active_items = sum(1 for item in items if item["net"] == active) if active else 0
    return Cancelled(
        tracks=len(solved["tracks"]),
        vias=len(solved["vias"]),
        nets=len({item["net"] for item in items}),
        active=active if active_items else None,
        active_items=active_items,
    )


def cancel_question(state: Cancelled, display: Callable[[str], str] = str) -> str:
    """Text der Rückfrage nach einem Abbruch (RTE-042).

    @relation(RTE-042, scope=function)
    """
    laid = _laid(state.tracks, state.vias)
    if state.nets == 1:
        text = tr("Routing is cancelled. Until then DiggerRouter has laid {laid} in one net.", laid=laid)
    else:
        text = tr(
            "Routing is cancelled. Until then DiggerRouter has laid {laid} in {count} nets.",
            laid=laid,
            count=state.nets,
        )
    if state.active:
        net = display(state.active)
        if state.active_items == 1:
            text += tr(" The net {net} was still in progress (1 item).", net=net)
        else:
            text += tr(" The net {net} was still in progress ({count} items).", net=net, count=state.active_items)
    return text + tr("\n\nWhat should happen to the unfinished routing?")


def apply_choice(solved: dict, choice: str) -> int:
    """Entfernt aus dem Ergebnis des Kerns, was der Nutzer verwirft.

    Gibt die Zahl der entfernten Leiterbahnen und Vias zurück.
    """
    before = len(solved["tracks"]) + len(solved["vias"])
    moved = bool(solved.get("removed_tracks") or solved.get("removed_vias"))
    if choice == RESTORE:
        keep = lambda item: False  # noqa: E731
        # Auch was ausgewichen ist, bleibt, wo es war.
        for key in ("removed_tracks", "removed_vias", "shoved", "dissolved"):
            solved[key] = []
        # Was der Kern von sich aus neu routen musste, ist wieder ganz.
        solved["nets"] = [net for net in solved["nets"] if net["name"] not in solved.get("extra", ())]
    elif choice == DROP_ACTIVE and solved.get("active") and not moved:
        keep = lambda item: item["net"] != solved["active"]  # noqa: E731
    else:
        return 0
    solved["tracks"] = [item for item in solved["tracks"] if keep(item)]
    solved["vias"] = [item for item in solved["vias"] if keep(item)]
    # Die Meldungen je Netz nennen, was bleibt.
    for net in solved["nets"]:
        for kind in ("tracks", "vias"):
            if kind in net:
                net[kind] = sum(1 for item in solved[kind] if item["net"] == net["name"])
    # Die Meldungen des Kerns zu Kupferflächen gelten für alles Verlegte.
    # Bleibt nichts, entfallen sie. Bleibt ein Teil, lieber ein Hinweis zu
    # viel als einer zu wenig.
    if not solved["tracks"] and not solved["vias"]:
        solved["crossed_zones"] = []
        solved["cut_zones"] = []
    return before - len(solved["tracks"]) - len(solved["vias"])


def progress_text(event: dict, display: Callable[[str], str] = str) -> str:
    """Stand eines laufenden Routens in einer Zeile (SIG-006).

    @relation(SIG-006, RK-057, RK-059, scope=function)
    """
    # Nach dem Routen verbessert der Kern das Ergebnis (RK-057).
    net = display(event["net"])
    text = tr("Improving {net}", net=net) if event.get("optimizing") else tr("Routing {net}", net=net)
    if event.get("total", 1) > 1:
        text += tr(" ({complete} of {total} nets finished)", complete=event["complete"], total=event["total"])
    if event.get("pass", 1) > 1:
        text += tr(", pass {number}", number=event["pass"])
    # Der Kern wiederholt das Routing, weil etwas offen geblieben ist (RK-059).
    if event.get("attempt", 1) > 1:
        text += tr(", repetition {number}", number=event["attempt"] - 1)
    return text + " …"


class BoardChanged(Exception):
    """Die Platine ist nicht mehr die, für die die Aktion gedacht war.

    @relation(RTE-043, scope=class)
    """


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


def loop_nets(model: dict, status: list[dict], names: Iterable[str] | None, options: dict | None) -> list[str]:
    """Fertige Netze, die der Kern trotzdem ansehen soll (RK-036).

    Für eine Netzklasse mit "auch über Flächen" verlegt der Kern Leiterbahnen
    auch dort, wo eine Kupferfläche die Pads schon verbindet. Solche Netze
    gelten als fertig und kämen sonst nicht an die Reihe.

    @relation(RK-036, scope=function)
    """
    classes = set((options or {}).get("loop_classes", []))
    if not classes:
        return []
    wanted = None if names is None else set(names)
    # Ohne Angabe gehört ein Netz wie im Kern zur Klasse "Default".
    in_class = {net["name"] for net in model.get("nets", []) if (net.get("class") or "Default") in classes}
    with_zone = {zone.get("net") for zone in model.get("zones", [])}
    return sorted(
        net["name"]
        for net in status
        if net["name"] in in_class
        and net["name"] in with_zone
        and net["state"] not in UNFINISHED
        and net.get("endpoints", 0) >= 2
        and (wanted is None or net["name"] in wanted)
    )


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
        kind = model.get("kind", "through")
        if kind != "through":
            # Die Lagen zuerst: Der Typ setzt sie sonst auf alle (RK-020).
            first, last = model["layers"]
            via.padstack.drill.start_layer = layers[first]
            via.padstack.drill.end_layer = layers[last]
        via.type = {"blind": ViaType.VT_BLIND_BURIED, "micro": ViaType.VT_MICRO}.get(kind, ViaType.VT_THROUGH)
        via.position = Vector2.from_xy(*model["position"])
        via.diameter = model["diameter"]
        via.drill_diameter = model["drill"]
        via.net = nets[model["net"]]
        items.append(via)
    return items


def find_items(board: Any, ids: Iterable[str]) -> list:
    """Die Leiterbahnen und Vias der Platine mit diesen IDs."""
    wanted = set(ids)
    if not wanted:
        return []
    return [item for item in [*board.get_tracks(), *board.get_vias()] if item.id.value in wanted]


def locked_question(count: int) -> str:
    """Text der Rückfrage vor dem Eingriff in gesperrte Elemente (RTE-035).

    @relation(RTE-035, scope=function)
    """
    if count == 1:
        first = tr("One locked track or via is in the way of an open connection.")
    else:
        first = tr("{count} locked tracks or vias are in the way of an open connection.", count=count)
    return first + tr(
        "\n\nMay DiggerRouter also move locked items? Routing then runs once more. "
        "DiggerRouter lays moved items anew, they are no longer locked afterwards."
    )


def core_options(board: Any, model: dict) -> dict | None:
    """Die Einstellungen des Projekts, wie der Kern sie erwartet.

    Ohne Projekt gelten die Vorgaben des Plugins.
    """
    from . import routing_options

    path = routing_options.options_path(board)
    layers = [layer["name"] for layer in model.get("layers", [])]
    classes = [netclass["name"] for netclass in model.get("classes", [])]
    return routing_options.load(path).to_core(layers, classes)


def route(
    board: Any,
    nets: Iterable[str],
    *,
    read: Callable[[Any], dict] | None = None,
    status: Callable[[dict], list] | None = None,
    solve: Callable[..., dict] | None = None,
    build: Callable[[Any, dict], list] | None = None,
    progress: Callable[[dict], None] | None = None,
    cancel: Any = None,
    decide: Callable[[Cancelled], str] | None = None,
    options: Callable[[Any, dict], dict | None] | None = None,
    unlock: Callable[[int], bool] | None = None,
    find: Callable[[Any, Iterable[str]], list] | None = None,
) -> RouteResult:
    """Routet die fehlenden Verbindungen der Netze in einem Undo-Schritt.

    Vorhandene Leiterbahnen und Vias der gewählten Netze bleiben unverändert
    (RTE-001). Die anderer Netze bleiben es nur mit der Eingriffstiefe "kein
    Eingriff": Mit der Vorgabe "schieben" dürfen sie ausweichen, siehe
    unten. Was der Kern verlegen konnte, bleibt auch dann, wenn ein Netz unvollständig ist
    (RTE-006).

    ``progress`` erhält die Meldungen des Kerns zum Stand. ``cancel`` ist ein
    ``threading.Event``: gesetzt, bricht es den Lauf ab (RTE-041). Nach einem
    Abbruch fragt ``decide``, was mit dem Verlegten geschehen soll, und
    antwortet mit ``KEEP``, ``DROP_ACTIVE`` oder ``RESTORE`` (RTE-042). Ohne
    ``decide`` bleibt alles Verlegte.

    ``options`` liefert zu Platine und Modell die Einstellungen für den Kern.
    Ohne Angabe gelten die des Projekts (``routing_options``).

    In der Stufe "schieben" weicht Kupfer anderer Netze aus (RTE-031): Der
    Kern nennt, was er dafür entfernt, und liefert den Ersatz. Beides
    geschieht im selben Undo-Schritt. Sind gesperrte Elemente im Weg, fragt
    ``unlock`` mit ihrer Zahl, ob auch sie weichen dürfen (RTE-035). Nach
    einem Ja läuft das Routen noch einmal. ``find`` sucht die Elemente der
    Platine zu den IDs des Kerns.

    @relation(RTE-001, RTE-006, RTE-041, RTE-042, RTE-031, RTE-035, scope=function)
    @relation(RTE-034, RTE-040, scope=function)
    """
    from . import core, kicad_board

    read = read or kicad_board.read_board
    status = status or core.board_status
    solve = solve or core.route
    build = build or build_items
    options = options or core_options
    find = find or find_items

    # Die Namen werden zweimal gebraucht, auch wenn sie als Iterator kommen.
    nets = None if nets is None else list(nets)
    model = read(board)
    chosen = options(board, model)
    rows = status(model)
    todo = unfinished_nets(rows, nets)
    todo += [name for name in loop_nets(model, rows, nets, chosen) if name not in todo]
    result = RouteResult(
        nets=todo,
        skipped_rules=list(model.get("skipped_rules", [])),
        skipped_length_rules=list(model.get("skipped_length_rules", [])),
    )
    if not todo:
        return result
    if cancel is not None and cancel.is_set():
        # Abbruch schon während des Auslesens der Platine.
        result.end = "cancelled"
        result.incomplete = [{"name": name, "open": []} for name in todo]
        return result
    extra = {key: value for key, value in (("on_progress", progress), ("cancel", cancel)) if value is not None}
    if chosen is not None:
        extra["options"] = chosen
    solved = solve(model, todo, **extra)
    locked = solved.get("locked_in_way", [])
    if locked and unlock is not None and solved.get("end", "complete") != "cancelled" and unlock(len(locked)):
        level = (chosen or {}).get("level")
        extra["options"] = {
            **(chosen or {}),
            "level": level if level in ("shove", "dissolve") else "shove",
            "shove_locked": True,
        }
        solved = solve(model, todo, **extra)
    result.end = solved.get("end", "complete")
    result.passes = solved.get("passes", 1)
    result.attempts = solved.get("attempts", 1)
    # Netze, die nicht gewählt waren und die der Kern nach dem Auflösen
    # von sich aus neu geroutet hat (RTE-034).
    solved["extra"] = [net["name"] for net in solved["nets"] if net["name"] not in todo]
    if result.end == "cancelled" and decide is not None and solved["tracks"] + solved["vias"]:
        result.discarded = apply_choice(solved, decide(cancelled_state(solved)))
    asked = [net for net in solved["nets"] if net["name"] not in solved["extra"]]
    result.excluded = [net["name"] for net in asked if net.get("excluded")]
    result.incomplete = [net for net in asked if not net["complete"] and not net.get("excluded")]
    result.reopened = [net for net in solved["nets"] if net["name"] in solved["extra"] and not net["complete"]]
    result.tracks = len(solved["tracks"])
    result.vias = len(solved["vias"])
    result.crossed_zones = list(solved.get("crossed_zones", []))
    result.cut_zones = list(solved.get("cut_zones", []))
    result.existing_violations = list(solved.get("existing_violations", []))
    result.locked_in_way = len(solved.get("locked_in_way", []))
    if result.tracks + result.vias == 0:
        return result
    removed = [*solved.get("removed_tracks", []), *solved.get("removed_vias", [])]
    result.shoved = list(solved.get("shoved", [])) if removed else []
    result.dissolved = list(solved.get("dissolved", [])) if removed else []
    result.moved = len(removed)
    if read(board) != model:
        # Jemand hat die Platine während der Rechnung geändert. Das Ergebnis
        # passt nicht mehr zu ihr, es könnte Abstände verletzen.
        raise BoardChanged(tr("The board has changed during routing. Nothing was laid. Please route again."))
    old = find(board, removed)
    if len(old) != len(removed):
        raise BoardChanged(tr("The board has changed during routing. Nothing was laid. Please route again."))
    items = build(board, solved)
    commit = board.begin_commit()
    try:
        # Was ausgewichen ist, verschwindet im selben Undo-Schritt, in dem
        # sein Ersatz entsteht (RTE-040).
        if old:
            board.remove_items(old)
        board.create_items(items)
        board.push_commit(commit, commit_message("route", todo))
    except BaseException:
        try:
            board.drop_commit(commit)
        except Exception:  # noqa: BLE001 - der erste Fehler ist der wichtige
            pass
        raise
    return result


def _tracks(number: int) -> str:
    return tr("1 track") if number == 1 else tr("{count} tracks", count=number)


def _vias(number: int) -> str:
    return tr("1 via") if number == 1 else tr("{count} vias", count=number)


def _laid(tracks: int, vias: int) -> str:
    """Was verlegt ist, zum Beispiel ``3 tracks and 1 via``."""
    if vias:
        return tr("{tracks} and {vias}", tracks=_tracks(tracks), vias=_vias(vias))
    return _tracks(tracks)


def _pad_name(pad: dict) -> str:
    return f"{pad['component'] or '?'}.{pad['pin'] or '?'}"


def open_connections(incomplete: list[dict], display: Callable[[str], str] = str, limit: int = 8) -> str:
    """Die offenen Verbindungen als Text, je Zeile ein Netz (RTE-006, RK-072).

    @relation(RTE-006, RK-072, scope=function)
    """
    lines = []
    for net in incomplete[:limit]:
        pairs = [f"{_pad_name(c['from'])} – {_pad_name(c['to'])}" for c in net["open"][:4]]
        if len(net["open"]) > 4:
            pairs.append("…")
        line = f"{display(net['name'])}: {', '.join(pairs)}"
        if net.get("search_limit"):
            # Kein Beweis, dass es keinen Weg gibt.
            line += tr(" (search stopped at its limit)")
        lines.append(line)
    if len(incomplete) > limit:
        lines.append(tr("… and {count} more nets", count=len(incomplete) - limit))
    return "\n".join(lines)


def route_summary(result: RouteResult, display: Callable[[str], str] = str) -> str:
    """Rückmeldung nach dem Routen in einem Satz (UR-011).

    @relation(UR-011, RK-070, RTE-031, scope=function)
    """
    if not result.nets:
        return tr("There was nothing to route.")
    nets = [name for name in result.nets if name not in result.excluded]
    skipped = ""
    if result.excluded:
        names = ", ".join(display(name) for name in result.excluded[:5]) + (" …" if len(result.excluded) > 5 else "")
        if len(result.excluded) == 1:
            skipped = tr(
                "{names} belongs to a net class that is excluded from routing in the settings.", names=names
            )
        else:
            skipped = tr(
                "{count} nets ({names}) belong to a net class that is excluded from routing in the settings.",
                count=len(result.excluded),
                names=names,
            )
    if not nets:
        return skipped
    skipped = f" {skipped}" if skipped else ""
    laid = _laid(result.tracks, result.vias)
    undo = tr(" Undo with Ctrl+Z in the PCB editor.") if result.tracks + result.vias else ""
    # Warum der Lauf vor dem Ziel geendet hat (RK-070).
    early = {"cancelled": tr("Routing cancelled. "), "time_limit": tr("Time limit reached. ")}.get(result.end, "")
    if result.discarded and not result.tracks + result.vias:
        return early + tr("Nothing was laid, the board is as before routing.") + skipped
    if result.discarded:
        if result.discarded == 1:
            undo = tr(" 1 item discarded.") + undo
        else:
            undo = tr(" {count} items discarded.", count=result.discarded) + undo
    if result.reopened:
        names = ", ".join(display(net["name"]) for net in result.reopened[:5])
        names += " …" if len(result.reopened) > 5 else ""
        undo = tr(" Ripped up and not completely reconnected: {names}.", names=names) + undo
    if result.moved:
        names = ", ".join(display(name) for name in result.shoved[:5]) + (" …" if len(result.shoved) > 5 else "")
        one = result.moved == 1
        # Aufgelöstes ist nicht immer wieder verbunden: Das sagt der Text
        # nur von dem, was verdrängt und sofort neu verlegt ist (RTE-031).
        if result.dissolved and one:
            moved = tr(" For this, 1 existing item of {names} was removed and the nets were rerouted.", names=names)
        elif result.dissolved:
            moved = tr(
                " For this, {count} existing items of {names} were removed and the nets were rerouted.",
                count=result.moved,
                names=names,
            )
        elif one:
            moved = tr(" For this, 1 existing item of {names} was laid anew.", names=names)
        else:
            moved = tr(" For this, {count} existing items of {names} were laid anew.", count=result.moved, names=names)
        undo = moved + undo
    if result.locked_in_way == 1:
        undo += tr(" 1 locked item is in the way and stayed in place.")
    elif result.locked_in_way:
        undo += tr(" {count} locked items are in the way and stayed in place.", count=result.locked_in_way)
    undo += skipped
    if not result.incomplete and len(nets) == 1:
        head = tr("{net} routed: {laid} laid.", net=display(nets[0]), laid=laid)
    elif not result.incomplete:
        head = tr("{count} nets routed: {laid} laid.", count=len(nets), laid=laid)
    elif len(nets) == 1:
        head = tr("{net} stayed incomplete: {laid} laid.", net=display(nets[0]), laid=laid)
    else:
        head = tr(
            "{done} of {count} nets completely routed: {laid} laid.",
            done=len(nets) - len(result.incomplete),
            count=len(nets),
            laid=laid,
        )
    return early + head + undo


def zone_hint(result: RouteResult, display: Callable[[str], str] = str) -> str:
    """Hinweis, wenn neue Leiterbahnen durch fremde Kupferflächen laufen.

    Das Plugin füllt die Flächen nicht selbst neu: KiCad legte dafür einen
    zweiten Undo-Schritt an (RTE-040).

    @relation(RTE-040, scope=function)
    """
    parts = (cut_hint(result, display), violation_hint(result, display), rule_hint(result), length_rule_hint(result))
    cut = "\n\n".join(part for part in parts if part)
    if not result.crossed_zones:
        return cut
    names = ", ".join(display(name) for name in result.crossed_zones[:5])
    if len(result.crossed_zones) > 5:
        names += " …"
    if len(result.crossed_zones) == 1:
        hint = tr(
            "New tracks run through the copper zone of {names}. "
            "Please refill the zones (key B) and then check the state of these nets.",
            names=names,
        )
    else:
        hint = tr(
            "New tracks run through copper zones of {names}. "
            "Please refill the zones (key B) and then check the state of these nets.",
            names=names,
        )
    return f"{hint}\n\n{cut}" if cut else hint


def rule_hint(result: RouteResult) -> str:
    """Hinweis auf eigene Regeln zur Leiterbahnbreite, die nicht ausgewertet wurden (RK-040).

    Das Plugin versteht Regeln, die nach Lage und Netzklasse unterscheiden.
    Für alle anderen gilt die Breite der Netzklasse, und der DRC von KiCad
    zeigt, wo das nicht passt.

    @relation(RK-040, scope=function)
    """
    if not result.skipped_rules or result.tracks == 0:
        return ""
    names = ", ".join(f'"{name}"' for name in result.skipped_rules[:5])
    if len(result.skipped_rules) > 5:
        names += " …"
    if len(result.skipped_rules) == 1:
        return tr(
            "DiggerRouter could not evaluate the custom rule {names} on track width: "
            "rules that distinguish by layer and net class are understood. "
            "The new tracks have the width of their net class. Please check with the DRC of KiCad.",
            names=names,
        )
    return tr(
        "DiggerRouter could not evaluate the custom rules {names} on track width: "
        "rules that distinguish by layer and net class are understood. "
        "The new tracks have the width of their net class. Please check with the DRC of KiCad.",
        names=names,
    )


def length_rule_hint(result: RouteResult) -> str:
    """Hinweis auf eigene Regeln zu Leitungslänge und Längengleichheit, die
    nicht ausgewertet wurden, wenn der Lauf Kupfer anderer Netze verschoben
    hat (RTE-031).

    @relation(RTE-031, scope=function)
    """
    if not result.skipped_length_rules or not (result.shoved or result.dissolved):
        return ""
    names = ", ".join(f'"{name}"' for name in result.skipped_length_rules[:5])
    if len(result.skipped_length_rules) > 5:
        names += " …"
    if len(result.skipped_length_rules) == 1:
        return tr(
            "DiggerRouter could not evaluate the custom rule {names} on track length: "
            "conditions with net class and net name are understood. "
            "The run has moved tracks of other nets. Please check with the DRC of KiCad.",
            names=names,
        )
    return tr(
        "DiggerRouter could not evaluate the custom rules {names} on track length: "
        "conditions with net class and net name are understood. "
        "The run has moved tracks of other nets. Please check with the DRC of KiCad.",
        names=names,
    )


def cut_hint(result: RouteResult, display: Callable[[str], str] = str) -> str:
    """Warnung, wenn neues Kupfer Pads von ihrer Kupferfläche abtrennt (RK-034).

    Der Kern weicht solchen Flächen aus, wo es einen anderen Weg gibt. Wo
    nicht, geht die Verbindung vor, und er meldet die Pads.

    @relation(RK-034, scope=function)
    """
    if not result.cut_zones:
        return ""
    lines = []
    for zone in result.cut_zones[:5]:
        pads = [_pad_name(pad) for pad in zone["pads"]]
        listed = ", ".join(pads[:8]) + (" …" if len(pads) > 8 else "")
        lines.append(tr("{net} on {layer}: {pads}", net=display(zone["net"]), layer=zone["layer"], pads=listed))
    if len(result.cut_zones) > 5:
        lines.append("…")
    return tr(
        "Attention: after filling, a copper zone falls apart. "
        "These pads then no longer hang on the main part of their zone, please check:\n"
    ) + "\n".join(lines)


def _mm(nm: int) -> str:
    return decimal(f"{nm / 1_000_000:g}")


_COPPER_KINDS = {"pad": N_("Pad"), "track": N_("Track"), "via": N_("Via"), "graphic": N_("Graphic")}


def violation_hint(result: RouteResult, display: Callable[[str], str] = str) -> str:
    """Hinweis auf Abstandsverletzungen, die schon vor dem Routen da waren (RK-074).

    Sie sind kein Fehler des Routens: Neues Kupfer hält auch zu diesen
    Stellen den Abstand.

    @relation(RK-074, scope=function)
    """
    found = result.existing_violations
    if not found:
        return ""

    def name(copper: dict) -> str:
        kind = tr(_COPPER_KINDS.get(copper.get("kind", ""), N_("Copper")))
        # Nur ein Pad hat einen Namen, den der Nutzer kennt.
        own = f" {copper['id']}" if copper.get("kind") == "pad" else ""
        return f"{kind}{own} ({display(copper.get('net', ''))})"

    # Mehrere Stücke einer Leiterbahn am selben Pad lesen sich gleich: Jede
    # Zeile steht einmal.
    def other(violation: dict) -> str:
        return name(violation["b"]) if violation.get("b") else tr("board edge")

    # Ohne verlangten Abstand (im differentiellen Paar) ist es ein Kurzschluss.
    def need(violation: dict) -> str:
        gap = violation["clearance"]
        return tr("{gap} mm are required", gap=_mm(gap)) if gap > 0 else tr("the copper touches")

    texts = dict.fromkeys(
        tr("{a} and {b} on {layer}, {need}", a=name(v["a"]), b=other(v), layer=v["layer"], need=need(v)) for v in found
    )
    lines = list(texts)[:5]
    if len(texts) > 5:
        lines.append("…")
    if len(found) == 1:
        head = tr(
            "Already before routing, the board contained 1 place where copper does not keep the clearance "
            "to another net or to the board edge. "
            "Routing has not changed that and has not added another one:\n"
        )
    else:
        head = tr(
            "Already before routing, the board contained {count} places where copper does not keep the clearance "
            "to another net or to the board edge. "
            "Routing has not changed that and has not added another one:\n",
            count=len(found),
        )
    return head + "\n".join(lines)


def nets_of_selection(items: Iterable[Any]) -> list[str]:
    """Die Netze der Auswahl im PCB-Editor (PCB-002).

    Pads, Leiterbahnen, Vias und Kupferflächen nennen ihr Netz selbst. Bei
    Bauteilen zählen die Netze ihrer Pads: So kommt eine Auswahl aus dem
    Schaltplan im PCB-Editor an.

    @relation(PCB-002, scope=function)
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
