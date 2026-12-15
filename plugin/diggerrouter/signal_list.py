"""Content of the signal list without a user interface: rows, sorting, filter.

The window in ``signal_window.py`` displays these rows. The logic is kept
separate here so that it can be tested without wxPython and without KiCad.
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from typing import Iterable

from .i18n import N_, decimal, tr

#: Routing states as the core reports them (RTE-013), and ``single`` for a net
#: with only one endpoint (SIG-011).
# @relation(RTE-013, SIG-011, scope=line)
SINGLE, UNROUTED, PARTIAL, ROUTED = "single", "unrouted", "partial", "routed"

STATE_LABELS = {
    SINGLE: N_("only one endpoint"),
    UNROUTED: N_("not routed"),
    PARTIAL: N_("partly routed"),
    ROUTED: N_("completely routed"),
}


@dataclass(frozen=True)
class Row:
    """A row of the signal list: one net (SIG-010).

    @relation(SIG-010, scope=class)
    """

    name: str
    #: ``y``: number of endpoints.
    endpoints: int
    #: ``x``: number of connected endpoints.
    connected: int
    state: str
    #: Length of the minimum spanning tree in nanometres (SIG-019).
    # @relation(SIG-019, scope=line)
    min_length: int
    #: Sum of the track lengths in nanometres (SIG-020).
    # @relation(SIG-020, scope=range_start)
    routed_length: int
    tracks: int = 0
    vias: int = 0
    # @relation(SIG-020, scope=range_end)
    #: Number of locked tracks and vias.
    locked: int = 0
    #: The endpoints as pairs of component and number of the pad (SIG-025).
    # @relation(SIG-025, scope=line)
    pads: tuple[tuple[str, str], ...] = ()
    #: Layers with tracks of the net and their length in nanometres, in the
    #: order of the stackup (SIG-029).
    # @relation(SIG-029, scope=line)
    layers: tuple[tuple[str, int], ...] = ()

    @property
    def progress_label(self) -> str:
        """Label of the progress bar: ``x/y``, not a percentage (SIG-014, SIG-016).

        @relation(SIG-014, SIG-016, scope=function)
        """
        return f"{self.connected}/{self.endpoints}"

    @property
    def fraction(self) -> float:
        """Share ``x`` of ``y`` between 0 and 1 (SIG-015).

        @relation(SIG-015, scope=function)
        """
        return self.connected / self.endpoints if self.endpoints else 0.0

    @property
    def is_single(self) -> bool:
        """Does the net have only one endpoint (SIG-011)?

        @relation(SIG-011, scope=function)
        """
        return self.state == SINGLE

    @property
    def can_route(self) -> bool:
        """Is there something to do for "route" (SIG-021)?

        @relation(SIG-021, scope=function)
        """
        return self.state in (UNROUTED, PARTIAL)

    @property
    def can_dissolve(self) -> bool:
        """Are there tracks or vias that "rip up" removes (SIG-022)?

        @relation(SIG-022, scope=function)
        """
        return self.tracks + self.vias > 0


def rows_from_status(nets: Iterable[dict]) -> list[Row]:
    """Rows from the answer of the core to the command ``status``.

    @relation(SIG-010, scope=function)
    """
    return [
        Row(
            name=net["name"],
            endpoints=net["endpoints"],
            connected=net["connected"],
            state=net["state"],
            min_length=net["min_length"],
            routed_length=net["routed_length"],
            tracks=net.get("tracks", 0),
            vias=net.get("vias", 0),
            locked=net.get("locked", 0),
            pads=tuple((pad[0], pad[1]) for pad in net.get("pads", ())),
            layers=tuple((layer["name"], layer["length"]) for layer in net.get("layers", ())),
        )
        for net in nets
    ]


_NUMBER = re.compile(r"(\d+)")


def name_key(name: str) -> tuple:
    """Sort key for net names: ``D2`` comes before ``D10`` (SIG-030).

    @relation(SIG-030, scope=function)
    """
    parts = _NUMBER.split(name.casefold())
    return tuple((0, int(part)) if part.isdigit() else (1, part) for part in parts)


def completeness_key(row: Row) -> tuple:
    """Sort key by completeness, by name on a tie (SIG-031).

    Nets with only one endpoint are at the end: there is nothing to route for
    them.

    @relation(SIG-031, scope=function)
    """
    return (1 if row.is_single else 0, row.fraction, name_key(row.name))


_ESCAPES = {
    "{slash}": "/",
    "{backslash}": "\\",
    "{colon}": ":",
    "{space}": " ",
    "{dp}": ":",
    "{lt}": "<",
    "{gt}": ">",
    "{brace}": "{",
    "{tab}": "\t",
    "{return}": "\n",
}
_ESCAPE = re.compile("|".join(re.escape(key) for key in _ESCAPES))


def display_name(name: str) -> str:
    """Net name as KiCad displays it: ``{slash}`` in the name becomes ``/``.

    @relation(SIG-013, scope=function)
    """
    return _ESCAPE.sub(lambda match: _ESCAPES[match.group(0)], name)


def matches(row: Row, text: str) -> bool:
    """Does the name of the net contain the search text (SIG-032)? Upper and lower case
    count the same.

    @relation(SIG-032, scope=function)
    """
    return text.strip().casefold() in display_name(row.name).casefold()


def format_length(nanometers: int) -> str:
    """Length in millimetres with two decimal places, in German for example ``12,35``.

    @relation(SIG-019, SIG-020, scope=function)
    """
    return decimal(f"{nanometers / 1_000_000:.2f}")


#: At most this many components the tooltip names (SIG-026).
# @relation(SIG-026, scope=line)
TOOLTIP_COMPONENTS = 20


def component_tooltip(row: Row) -> str:
    """The components of the net with the numbers of their pads, one per line
    (SIG-025).

    Every component appears once, for example ``U1 (3, 7)``, and every number once
    per component, even if several pads carry it. Components and pads are sorted by
    their name, numbers in it by their value. Of more than 20 components the first
    20 appear and below them the number of the remaining ones (SIG-026). Without an
    endpoint the text is empty.

    @relation(SIG-023, SIG-025, SIG-026, scope=function)
    """
    parts: dict[str, list[str]] = {}
    for component, number in row.pads:
        parts.setdefault(component, []).append(number)
    lines = [
        f"{component or '?'} ({', '.join(sorted(set(parts[component]), key=name_key))})"
        for component in sorted(parts, key=name_key)
    ]
    rest = len(lines) - TOOLTIP_COMPONENTS
    if rest > 0:
        lines = [*lines[:TOOLTIP_COMPONENTS], tr("… and {rest} more", rest=rest)]
    return "\n".join(lines)


def layer_tooltip(row: Row) -> str:
    """The layers with tracks of the net and their length, one per line (SIG-029).

    For example ``F.Cu: 12,40 mm``, in the order of the stackup. The lengths add up to
    the routed length of the row. Without a track the text is empty: then no tooltip
    appears.

    @relation(SIG-028, SIG-029, scope=function)
    """
    return "\n".join(f"{name}: {format_length(length)} mm" for name, length in row.layers)


def summary(rows: Iterable[Row]) -> str:
    """One line of overview for the status line of the window.

    @relation(UR-006, scope=function)
    """
    counts = {SINGLE: 0, UNROUTED: 0, PARTIAL: 0, ROUTED: 0}
    for row in rows:
        counts[row.state] += 1
    total = sum(counts.values())
    text = (
        tr(
            "{total} nets: {routed} complete, {partial} partial, {unrouted} not routed",
            total=total,
            routed=counts[ROUTED],
            partial=counts[PARTIAL],
            unrouted=counts[UNROUTED],
        )
    )
    if counts[SINGLE]:
        text += tr(", {single} with only one endpoint", single=counts[SINGLE])
    return text


def locked_question(rows: Iterable[Row]) -> str | None:
    """Text of the question before ripping up locked items (RTE-007).

    ``None`` if none of the nets has locked tracks or vias.

    @relation(RTE-007, scope=function)
    """
    affected = [row for row in rows if row.locked]
    if not affected:
        return None
    total = sum(row.locked for row in affected)
    if len(affected) == 1:
        name = affected[0].name
        if total == 1:
            return tr("The net {name} contains one locked track or via. Delete it too?", name=name)
        return tr("The net {name} contains {count} locked tracks or vias. Delete these too?", name=name, count=total)
    names = ", ".join(row.name for row in affected[:5])
    if len(affected) > 5:
        names += tr(" and {count} more", count=len(affected) - 5)
    if total == 1:
        return tr("The nets {names} contain one locked track or via. Delete it too?", names=names)
    return tr("The nets {names} contain {count} locked tracks or vias. Delete these too?", names=names, count=total)


#: Sortable columns of the list.
SORT_CHECK, SORT_NAME, SORT_PROGRESS, SORT_MIN_LENGTH, SORT_ROUTED_LENGTH = (
    "check",
    "name",
    "progress",
    "min_length",
    "routed_length",
)


class NetTable:
    """The visible rows of the list: filtered, sorted, with checkboxes (SIG-012).

    The class knows no user interface. The window displays ``visible``.

    @relation(SIG-012, scope=class)
    """

    def __init__(self) -> None:
        self._rows: list[Row] = []
        self._checked: set[str] = set()
        self._search = ""
        self.sort_column = SORT_NAME
        self.ascending = True
        self.visible: list[Row] = []

    # -- Content --------------------------------------------------------

    def rows(self) -> list[Row]:
        return list(self._rows)

    def set_rows(self, rows: Iterable[Row]) -> bool:
        """Takes over a new state. Checkboxes stay with the net.

        Returns whether the visible rows have changed.
        """
        self._rows = list(rows)
        self._checked &= {row.name for row in self._rows}
        return self._update()

    def set_search(self, text: str) -> bool:
        self._search = text
        return self._update()

    def sort_by(self, column: str, ascending: bool | None = None) -> bool:
        """Sorts by the column. Without a direction a second call reverses it."""
        if ascending is None:
            ascending = not self.ascending if column == self.sort_column else True
        self.sort_column, self.ascending = column, ascending
        return self._update()

    # -- Checkboxes -----------------------------------------------------

    def is_checked(self, name: str) -> bool:
        return name in self._checked

    def checked_names(self) -> list[str]:
        return [row.name for row in self._rows if row.name in self._checked]

    def checked_rows(self) -> list[Row]:
        return [row for row in self._rows if row.name in self._checked]

    def set_checked(self, names: Iterable[str], checked: bool) -> None:
        if checked:
            self._checked |= set(names) & {row.name for row in self._rows}
        else:
            self._checked -= set(names)
        if self.sort_column == SORT_CHECK:
            self._update()

    def clear_checked(self) -> None:
        self.set_checked(list(self._checked), False)

    def visible_names(self) -> list[str]:
        return [row.name for row in self.visible]

    # -- Order ----------------------------------------------------------

    def _key(self, row: Row) -> tuple:
        name = name_key(row.name)
        if self.sort_column == SORT_PROGRESS:
            return (row.fraction, name)
        if self.sort_column == SORT_MIN_LENGTH:
            return (row.min_length, name)
        if self.sort_column == SORT_ROUTED_LENGTH:
            return (row.routed_length, name)
        if self.sort_column == SORT_CHECK:
            return (row.name not in self._checked, name)
        return name

    def _update(self) -> bool:
        """@relation(SIG-031, scope=function)"""
        rows = [row for row in self._rows if matches(row, self._search)]
        rows.sort(key=self._key, reverse=not self.ascending)
        if self.sort_column == SORT_PROGRESS:
            # Nets with only one endpoint are at the end in both directions:
            # there is nothing to route for them (SIG-031).
            rows.sort(key=lambda row: row.is_single)
        changed = rows != self.visible
        self.visible = rows
        return changed
