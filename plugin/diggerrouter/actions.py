"""Actions of the plugin on the board: route nets and rip them up.

Every action runs in a single commit of the IPC API. KiCad creates exactly one
undo step for it (RTE-040).

@relation(RTE-040, scope=file)
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Callable, Iterable

from .i18n import tr


@dataclass
class NetCopper:
    """The tracks and vias of the chosen nets."""

    items: list = field(default_factory=list)
    #: Number of tracks and vias per net.
    per_net: dict[str, int] = field(default_factory=dict)
    #: Number of locked tracks and vias per net.
    locked_per_net: dict[str, int] = field(default_factory=dict)

    @property
    def locked(self) -> int:
        return sum(self.locked_per_net.values())


@dataclass
class DissolveResult:
    """What a rip-up has removed."""

    removed: int = 0
    locked: int = 0
    nets: list[str] = field(default_factory=list)


def collect_copper(board: Any, nets: Iterable[str]) -> NetCopper:
    """Collects all tracks and vias of the nets (RTE-003).

    This includes items laid by hand and locked items (RTE-004). Pads, copper
    zones and graphics stay untouched.

    @relation(RTE-003, RTE-004, scope=function)
    """
    wanted = set(nets)
    routing = NetCopper()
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
    """Text of the undo step, in German for example ``DiggerRouter: GND auflösen``.

    ``action`` is ``route`` or ``dissolve``.
    """
    one = len(nets) == 1
    if action == "dissolve":
        if one:
            return tr("DiggerRouter: rip up {net}", net=nets[0])
        return tr("DiggerRouter: rip up {count} nets", count=len(nets))
    if one:
        return tr("DiggerRouter: route {net}", net=nets[0])
    return tr("DiggerRouter: route {count} nets", count=len(nets))


def dissolve(board: Any, routing: NetCopper) -> DissolveResult:
    """Deletes the collected tracks and vias in one undo step.

    The caller asks before deleting locked items (RTE-007), before it calls
    this function.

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
        except Exception:  # noqa: BLE001 - the first error is the important one
            pass
        raise
    result.removed = len(routing.items)
    result.locked = routing.locked
    return result


@dataclass
class RouteSummary:
    """What a routing run has laid."""

    #: Nets for which the core had something to do, in the order of routing.
    nets: list[str] = field(default_factory=list)
    tracks: int = 0
    vias: int = 0
    #: Messages of the core about the nets that stayed incomplete (RTE-006):
    #: ``name`` and ``open`` with the open connections.
    # @relation(RTE-006, scope=line)
    incomplete: list[dict] = field(default_factory=list)
    #: Nets of foreign copper zones that new tracks run through.
    crossed_zones: list[str] = field(default_factory=list)
    #: Islands of copper zones from which new copper cuts off pads (RK-034):
    #: ``net``, ``zone``, ``layer`` and ``pads``.
    # @relation(RK-034, scope=line)
    cut_zones: list[dict] = field(default_factory=list)
    #: Clearance violations that the board contained already before routing
    #: (RK-074): ``kind`` (``clearance`` or ``edge``), ``a`` and ``b`` with
    #: ``kind``, ``id`` and ``net``, plus ``layer`` and ``clearance``. For the
    #: board edge ``b`` is missing.
    # @relation(RK-074, scope=line)
    existing_violations: list[dict] = field(default_factory=list)
    #: Custom rules of the board for the track width that the plugin could not
    #: evaluate (RK-040).
    # @relation(RK-040, scope=line)
    skipped_rules: list[str] = field(default_factory=list)
    #: Custom rules for track length and length matching whose condition the
    #: plugin could not evaluate (RTE-031).
    # @relation(RTE-031, scope=line)
    skipped_length_rules: list[str] = field(default_factory=list)
    #: Why the run ended (RK-070): ``complete``, ``passes``, ``stagnation``,
    #: ``time_limit`` or ``cancelled``.
    # @relation(RK-070, scope=line)
    end: str = "complete"
    #: Number of passes (RK-050). 0 if the core did not run.
    # @relation(RK-050, scope=line)
    passes: int = 0
    #: Number of runs of the core: more than one if it repeated the routing
    #: (RK-059).
    # @relation(RK-059, scope=line)
    attempts: int = 1
    #: What the user discarded after a cancellation (RTE-042): number of
    #: tracks and vias that the core had laid.
    # @relation(RTE-042, scope=line)
    discarded: int = 0
    #: Nets whose net class is excluded from routing (RK-043).
    # @relation(RK-043, scope=line)
    excluded: list[str] = field(default_factory=list)
    #: Nets whose copper gave way to the new connections (RTE-031), and the
    #: number of tracks and vias that the core removed and laid anew for it.
    # @relation(RTE-031, scope=range_start)
    shoved: list[str] = field(default_factory=list)
    moved: int = 0
    # @relation(RTE-031, scope=range_end)
    #: Those of them whose copper the core ripped up (RTE-032): whether it
    #: could connect them again is told by the open connections.
    # @relation(RTE-032, scope=line)
    dissolved: list[str] = field(default_factory=list)
    #: Messages about nets that were not chosen, whose copper the core ripped
    #: up and which it could not connect completely again (RTE-034): ``name``
    #: and ``open`` as in ``incomplete``.
    # @relation(RTE-034, scope=line)
    reopened: list[dict] = field(default_factory=list)
    #: Number of locked tracks and vias that are in the way of an open
    #: connection and stayed in place (RTE-035).
    # @relation(RTE-035, scope=line)
    locked_in_way: int = 0


#: Answers to the question after a cancellation (RTE-042).
# @relation(RTE-042, scope=line)
KEEP = "keep"
#: Only what the run has laid for the net it was working on.
DROP_ACTIVE = "drop_active"
#: Everything the run has laid.
RESTORE = "restore"


@dataclass
class CancelledState:
    """State of a cancelled run, for the question (RTE-042).

    @relation(RTE-042, scope=class)
    """

    tracks: int = 0
    vias: int = 0
    #: Number of nets for which the run has laid something.
    nets: int = 0
    #: The net the core was working on when it was cancelled, if it stayed
    #: incomplete and something had already been laid for it.
    active: str | None = None
    #: Number of tracks and vias that the run has laid for this net.
    active_items: int = 0


def cancelled_state(solved: dict) -> CancelledState:
    items = [*solved["tracks"], *solved["vias"]]
    # If copper gave way, the nets depend on each other: what was laid for a
    # single one could no longer be removed on its own.
    active = None if solved.get("removed_tracks") or solved.get("removed_vias") else solved.get("active")
    active_items = sum(1 for item in items if item["net"] == active) if active else 0
    return CancelledState(
        tracks=len(solved["tracks"]),
        vias=len(solved["vias"]),
        nets=len({item["net"] for item in items}),
        active=active if active_items else None,
        active_items=active_items,
    )


def apply_choice(solved: dict, choice: str) -> int:
    """Removes from the result of the core what the user discards.

    Returns the number of removed tracks and vias.
    """
    before = len(solved["tracks"]) + len(solved["vias"])
    moved = bool(solved.get("removed_tracks") or solved.get("removed_vias"))
    if choice == RESTORE:
        keep = lambda item: False  # noqa: E731
        # What gave way also stays where it was.
        for key in ("removed_tracks", "removed_vias", "shoved", "dissolved"):
            solved[key] = []
        # What the core had to reroute on its own is whole again.
        solved["nets"] = [net for net in solved["nets"] if net["name"] not in solved.get("extra", ())]
    elif choice == DROP_ACTIVE and solved.get("active") and not moved:
        keep = lambda item: item["net"] != solved["active"]  # noqa: E731
    else:
        return 0
    solved["tracks"] = [item for item in solved["tracks"] if keep(item)]
    solved["vias"] = [item for item in solved["vias"] if keep(item)]
    # The messages per net tell what stays.
    for net in solved["nets"]:
        for kind in ("tracks", "vias"):
            if kind in net:
                net[kind] = sum(1 for item in solved[kind] if item["net"] == net["name"])
    # The messages of the core about copper zones apply to everything laid. If
    # nothing stays, they are dropped. If a part stays, rather one hint too
    # many than one too few.
    if not solved["tracks"] and not solved["vias"]:
        solved["crossed_zones"] = []
        solved["cut_zones"] = []
    return before - len(solved["tracks"]) - len(solved["vias"])


class BoardChanged(Exception):
    """The board is no longer the one the action was meant for.

    @relation(RTE-043, scope=class)
    """


#: Routing states in which there is something to do for "route".
UNFINISHED = ("unrouted", "partial")


def unfinished_nets(status: list[dict], names: Iterable[str] | None = None) -> list[str]:
    """The unfinished nets, short ones first.

    With ``names`` only the named ones. Laying short nets first leaves more
    room for the long ones than the other way round.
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
    """Finished nets that the core shall look at nevertheless (RK-036).

    For a net class with "also across zones" the core lays tracks also where a
    copper zone already connects the pads. Such nets count as finished and
    would otherwise not get their turn.

    @relation(RK-036, scope=function)
    """
    classes = set((options or {}).get("loop_classes", []))
    if not classes:
        return []
    wanted = None if names is None else set(names)
    # Without a value a net belongs to the class "Default", as in the core.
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
    """Tracks and vias of the core as objects of the IPC API."""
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
            # The layers first: otherwise the type sets them to all (RK-020).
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
    """The tracks and vias of the board with these IDs."""
    wanted = set(ids)
    if not wanted:
        return []
    return [item for item in [*board.get_tracks(), *board.get_vias()] if item.id.value in wanted]


def core_options(board: Any, model: dict) -> dict | None:
    """The settings of the project as the core expects them.

    Without a project the defaults of the plugin apply.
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
    decide: Callable[[CancelledState], str] | None = None,
    options: Callable[[Any, dict], dict | None] | None = None,
    unlock: Callable[[int], bool] | None = None,
    find: Callable[[Any, Iterable[str]], list] | None = None,
) -> RouteSummary:
    """Routes the missing connections of the nets in one undo step.

    Existing tracks and vias of the chosen nets stay unchanged (RTE-001). Those of other
    nets do so only with the intervention level "no intervention": with the default
    "shove" they may give way, see below. What the core could lay stays even if a net is
    incomplete (RTE-006).

    ``progress`` receives the messages of the core about the state. ``cancel`` is a
    ``threading.Event``: once set, it cancels the run (RTE-041). After a cancellation
    ``decide`` asks what shall happen to what was laid and answers with ``KEEP``,
    ``DROP_ACTIVE`` or ``RESTORE`` (RTE-042). Without ``decide`` everything laid stays.

    ``options`` returns the settings for the core for board and model. Without it those of
    the project apply (``routing_options``).

    In the level "shove" copper of other nets gives way (RTE-031): the core names what it
    removes for it and delivers the replacement. Both happen in the same undo step. If
    locked items are in the way, ``unlock`` asks with their number whether they may give
    way too (RTE-035). After a yes the routing runs once more. ``find`` looks up the items
    of the board for the IDs of the core.

    @relation(RTE-001, RTE-006, RTE-041, RTE-042, RTE-031, RTE-035, scope=function)
    @relation(RTE-034, RTE-040, scope=function)
    """
    from . import core_process, kicad_board

    read = read or kicad_board.read_board
    status = status or core_process.board_status
    solve = solve or core_process.route
    build = build or build_items
    options = options or core_options
    find = find or find_items

    # The names are needed twice, even if they come as an iterator.
    nets = None if nets is None else list(nets)
    model = read(board)
    chosen = options(board, model)
    rows = status(model)
    todo = unfinished_nets(rows, nets)
    todo += [name for name in loop_nets(model, rows, nets, chosen) if name not in todo]
    result = RouteSummary(
        nets=todo,
        skipped_rules=list(model.get("skipped_rules", [])),
        skipped_length_rules=list(model.get("skipped_length_rules", [])),
    )
    if not todo:
        return result
    if cancel is not None and cancel.is_set():
        # Cancelled already while reading the board.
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
    # Nets that were not chosen and that the core rerouted on its own after
    # ripping them up (RTE-034).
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
        # Someone changed the board during the computation. The result no
        # longer fits it, it could violate clearances.
        raise BoardChanged(tr("The board has changed during routing. Nothing was laid. Please route again."))
    old = find(board, removed)
    if len(old) != len(removed):
        raise BoardChanged(tr("The board has changed during routing. Nothing was laid. Please route again."))
    items = build(board, solved)
    commit = board.begin_commit()
    try:
        # What gave way disappears in the same undo step in which its
        # replacement is created (RTE-040).
        if old:
            board.remove_items(old)
        board.create_items(items)
        board.push_commit(commit, commit_message("route", todo))
    except BaseException:
        try:
            board.drop_commit(commit)
        except Exception:  # noqa: BLE001 - the first error is the important one
            pass
        raise
    return result


def nets_of_selection(items: Iterable[Any]) -> list[str]:
    """The nets of the selection in the PCB editor (PCB-002).

    Pads, tracks, vias and copper zones name their net themselves. For
    components the nets of their pads count: this is how a selection from the
    schematic arrives in the PCB editor.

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
