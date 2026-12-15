"""Actions of the plugin on the board: route nets and rip them up.

Every action runs in a single commit of the IPC API. KiCad creates exactly one
undo step for it (RTE-040).

@relation(RTE-040, scope=file)
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Callable, Iterable

from .i18n import N_, decimal, tr


@dataclass
class NetRouting:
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


def collect_routing(board: Any, nets: Iterable[str]) -> NetRouting:
    """Collects all tracks and vias of the nets (RTE-003).

    This includes items laid by hand and locked items (RTE-004). Pads, copper
    zones and graphics stay untouched.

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


def dissolve(board: Any, routing: NetRouting) -> DissolveResult:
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
class RouteResult:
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
class Cancelled:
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


def cancelled_state(solved: dict) -> Cancelled:
    items = [*solved["tracks"], *solved["vias"]]
    # If copper gave way, the nets depend on each other: what was laid for a
    # single one could no longer be removed on its own.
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
    """Text of the question after a cancellation (RTE-042).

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


def progress_text(event: dict, display: Callable[[str], str] = str) -> str:
    """State of a running routing in one line (SIG-006).

    @relation(SIG-006, RK-057, RK-059, scope=function)
    """
    # After routing the core improves the result (RK-057).
    net = display(event["net"])
    text = tr("Improving {net}", net=net) if event.get("optimizing") else tr("Routing {net}", net=net)
    if event.get("total", 1) > 1:
        text += tr(" ({complete} of {total} nets finished)", complete=event["complete"], total=event["total"])
    if event.get("pass", 1) > 1:
        text += tr(", pass {number}", number=event["pass"])
    # The core repeats the routing because something stayed open (RK-059).
    if event.get("attempt", 1) > 1:
        text += tr(", repetition {number}", number=event["attempt"] - 1)
    return text + " …"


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


def locked_question(count: int) -> str:
    """Text of the question before intervening in locked items (RTE-035).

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
    decide: Callable[[Cancelled], str] | None = None,
    options: Callable[[Any, dict], dict | None] | None = None,
    unlock: Callable[[int], bool] | None = None,
    find: Callable[[Any, Iterable[str]], list] | None = None,
) -> RouteResult:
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
    from . import core, kicad_board

    read = read or kicad_board.read_board
    status = status or core.board_status
    solve = solve or core.route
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
    result = RouteResult(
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


def _tracks(number: int) -> str:
    return tr("1 track") if number == 1 else tr("{count} tracks", count=number)


def _vias(number: int) -> str:
    return tr("1 via") if number == 1 else tr("{count} vias", count=number)


def _laid(tracks: int, vias: int) -> str:
    """What has been laid, for example ``3 tracks and 1 via``."""
    if vias:
        return tr("{tracks} and {vias}", tracks=_tracks(tracks), vias=_vias(vias))
    return _tracks(tracks)


def _pad_name(pad: dict) -> str:
    return f"{pad['component'] or '?'}.{pad['pin'] or '?'}"


def open_connections(incomplete: list[dict], display: Callable[[str], str] = str, limit: int = 8) -> str:
    """The open connections as text, one net per line (RTE-006, RK-072).

    @relation(RTE-006, RK-072, scope=function)
    """
    lines = []
    for net in incomplete[:limit]:
        pairs = [f"{_pad_name(c['from'])} – {_pad_name(c['to'])}" for c in net["open"][:4]]
        if len(net["open"]) > 4:
            pairs.append("…")
        line = f"{display(net['name'])}: {', '.join(pairs)}"
        if net.get("search_limit"):
            # No proof that there is no path.
            line += tr(" (search stopped at its limit)")
        lines.append(line)
    if len(incomplete) > limit:
        lines.append(tr("… and {count} more nets", count=len(incomplete) - limit))
    return "\n".join(lines)


def route_summary(result: RouteResult, display: Callable[[str], str] = str) -> str:
    """Feedback after routing in one sentence (UR-011).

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
    # Why the run ended before reaching the goal (RK-070).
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
        # What was ripped up is not always connected again: the text says that
        # only of what was displaced and laid anew at once (RTE-031).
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
    """Hint when new tracks run through foreign copper zones.

    The plugin does not refill the zones itself: KiCad would create a second
    undo step for it (RTE-040).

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
    """Hint about custom rules for the track width that were not evaluated (RK-040).

    The plugin understands rules that distinguish by layer and net class. For all others the
    width of the net class applies, and the DRC of KiCad shows where that does not fit.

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
    """Hint about custom rules for track length and length matching that were
    not evaluated, when the run has moved copper of other nets (RTE-031).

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
    """Warning when new copper cuts off pads from their copper zone (RK-034).

    The core avoids such zones where there is another path. Where there is none,
    the connection takes precedence, and it reports the pads.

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
    """Hint about clearance violations that were there already before routing
    (RK-074).

    They are not an error of the routing: new copper keeps the clearance to these
    places too.

    @relation(RK-074, scope=function)
    """
    found = result.existing_violations
    if not found:
        return ""

    def name(copper: dict) -> str:
        kind = tr(_COPPER_KINDS.get(copper.get("kind", ""), N_("Copper")))
        # Only a pad has a name the user knows.
        own = f" {copper['id']}" if copper.get("kind") == "pad" else ""
        return f"{kind}{own} ({display(copper.get('net', ''))})"

    # Several pieces of a track at the same pad read the same: every line
    # appears once.
    def other(violation: dict) -> str:
        return name(violation["b"]) if violation.get("b") else tr("board edge")

    # Without a required clearance (in a differential pair) it is a short
    # circuit.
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
