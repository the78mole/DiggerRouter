"""Inhalt der Signalliste ohne Bedienoberfläche: Zeilen, Sortierung, Filter.

Das Fenster in ``signal_window.py`` zeigt diese Zeilen an. Die Logik steht
hier getrennt, damit sie sich ohne wxPython und ohne KiCad prüfen lässt.
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from typing import Iterable

from .i18n import N_, decimal, tr

#: Routing-Stände, wie der Kern sie meldet (RTE-013), und ``single`` für ein
#: Netz mit nur einem Endpunkt (SIG-011).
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
    """Eine Zeile der Signalliste: ein Netz (SIG-010).

    @relation(SIG-010, scope=class)
    """

    name: str
    #: ``y``: Zahl der Endpunkte.
    endpoints: int
    #: ``x``: Zahl der verbundenen Endpunkte.
    connected: int
    state: str
    #: Länge des minimalen Spannbaums in Nanometern (SIG-019).
    # @relation(SIG-019, scope=line)
    min_length: int
    #: Summe der Leiterbahnlängen in Nanometern (SIG-020).
    # @relation(SIG-020, scope=range_start)
    routed_length: int
    tracks: int = 0
    vias: int = 0
    # @relation(SIG-020, scope=range_end)
    #: Zahl der gesperrten Leiterbahnen und Vias.
    locked: int = 0
    #: Die Endpunkte als Paare aus Bauteil und Nummer des Pads (SIG-025).
    # @relation(SIG-025, scope=line)
    pads: tuple[tuple[str, str], ...] = ()
    #: Lagen mit Leiterbahnen des Netzes und deren Länge in Nanometern, in
    #: der Reihenfolge des Lagenaufbaus (SIG-029).
    # @relation(SIG-029, scope=line)
    layers: tuple[tuple[str, int], ...] = ()

    @property
    def progress_label(self) -> str:
        """Beschriftung des Fortschrittsbalkens: ``x/y``, kein Prozentwert (SIG-014, SIG-016).

        @relation(SIG-014, SIG-016, scope=function)
        """
        return f"{self.connected}/{self.endpoints}"

    @property
    def fraction(self) -> float:
        """Anteil ``x`` von ``y`` zwischen 0 und 1 (SIG-015).

        @relation(SIG-015, scope=function)
        """
        return self.connected / self.endpoints if self.endpoints else 0.0

    @property
    def is_single(self) -> bool:
        """Hat das Netz nur einen Endpunkt (SIG-011)?

        @relation(SIG-011, scope=function)
        """
        return self.state == SINGLE

    @property
    def can_route(self) -> bool:
        """Gibt es für "routen" etwas zu tun (SIG-021)?

        @relation(SIG-021, scope=function)
        """
        return self.state in (UNROUTED, PARTIAL)

    @property
    def can_dissolve(self) -> bool:
        """Gibt es Leiterbahnen oder Vias, die "auflösen" entfernt (SIG-022)?

        @relation(SIG-022, scope=function)
        """
        return self.tracks + self.vias > 0


def rows_from_status(nets: Iterable[dict]) -> list[Row]:
    """Zeilen aus der Antwort des Kerns auf das Kommando ``status``.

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
    """Sortierschlüssel für Netznamen: ``D2`` kommt vor ``D10`` (SIG-030).

    @relation(SIG-030, scope=function)
    """
    parts = _NUMBER.split(name.casefold())
    return tuple((0, int(part)) if part.isdigit() else (1, part) for part in parts)


def completeness_key(row: Row) -> tuple:
    """Sortierschlüssel nach Vollständigkeit, bei Gleichstand nach Name (SIG-031).

    Netze mit nur einem Endpunkt stehen am Ende: Bei ihnen gibt es nichts zu
    routen.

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
    """Netzname, wie KiCad ihn anzeigt: ``{slash}`` im Namen wird zu ``/``.

    @relation(SIG-013, scope=function)
    """
    return _ESCAPE.sub(lambda match: _ESCAPES[match.group(0)], name)


def matches(row: Row, text: str) -> bool:
    """Enthält der Name des Netzes den Suchtext (SIG-032)? Groß und klein zählen gleich.

    @relation(SIG-032, scope=function)
    """
    return text.strip().casefold() in display_name(row.name).casefold()


def format_length(nanometers: int) -> str:
    """Länge in Millimetern mit zwei Nachkommastellen, deutsch zum Beispiel ``12,35``.

    @relation(SIG-019, SIG-020, scope=function)
    """
    return decimal(f"{nanometers / 1_000_000:.2f}")


#: So viele Bauteile nennt der Tooltip höchstens (SIG-026).
# @relation(SIG-026, scope=line)
TOOLTIP_COMPONENTS = 20


def component_tooltip(row: Row) -> str:
    """Die Bauteile des Netzes mit den Nummern ihrer Pads, eines je Zeile (SIG-025).

    Jedes Bauteil steht einmal da, zum Beispiel ``U1 (3, 7)``, und jede
    Nummer je Bauteil einmal, auch wenn mehrere Pads sie tragen. Bauteile und
    Pads sind nach ihrem Namen sortiert, Zahlen darin nach ihrem Wert. Von
    mehr als 20 Bauteilen stehen die ersten 20 da und darunter die Zahl der
    übrigen (SIG-026). Ohne Endpunkt ist der Text leer.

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
    """Die Lagen mit Leiterbahnen des Netzes und deren Länge, eine je Zeile (SIG-029).

    Zum Beispiel ``F.Cu: 12,40 mm``, in der Reihenfolge des Lagenaufbaus. Die
    Längen ergeben zusammen die geroutete Länge der Zeile. Ohne Leiterbahn
    ist der Text leer: Dann erscheint kein Tooltip.

    @relation(SIG-028, SIG-029, scope=function)
    """
    return "\n".join(f"{name}: {format_length(length)} mm" for name, length in row.layers)


def summary(rows: Iterable[Row]) -> str:
    """Eine Zeile Überblick für die Statuszeile des Fensters.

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
    """Text der Rückfrage vor dem Auflösen gesperrter Elemente (RTE-007).

    ``None``, wenn keines der Netze gesperrte Leiterbahnen oder Vias hat.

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


#: Sortierbare Spalten der Liste.
SORT_CHECK, SORT_NAME, SORT_PROGRESS, SORT_MIN_LENGTH, SORT_ROUTED_LENGTH = (
    "check",
    "name",
    "progress",
    "min_length",
    "routed_length",
)


class NetTable:
    """Die sichtbaren Zeilen der Liste: gefiltert, sortiert, mit Häkchen (SIG-012).

    Die Klasse kennt keine Bedienoberfläche. Das Fenster zeigt ``visible`` an.

    @relation(SIG-012, scope=class)
    """

    def __init__(self) -> None:
        self._rows: list[Row] = []
        self._checked: set[str] = set()
        self._search = ""
        self.sort_column = SORT_NAME
        self.ascending = True
        self.visible: list[Row] = []

    # -- Inhalt ---------------------------------------------------------

    def rows(self) -> list[Row]:
        return list(self._rows)

    def set_rows(self, rows: Iterable[Row]) -> bool:
        """Übernimmt einen neuen Stand. Häkchen bleiben am Netz hängen.

        Gibt zurück, ob sich die sichtbaren Zeilen geändert haben.
        """
        self._rows = list(rows)
        self._checked &= {row.name for row in self._rows}
        return self._update()

    def set_search(self, text: str) -> bool:
        self._search = text
        return self._update()

    def sort_by(self, column: str, ascending: bool | None = None) -> bool:
        """Sortiert nach der Spalte. Ohne Richtung dreht ein zweiter Aufruf sie um."""
        if ascending is None:
            ascending = not self.ascending if column == self.sort_column else True
        self.sort_column, self.ascending = column, ascending
        return self._update()

    # -- Häkchen --------------------------------------------------------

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

    # -- Reihenfolge ----------------------------------------------------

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
            # Netze mit nur einem Endpunkt stehen in beiden Richtungen am
            # Ende: Bei ihnen gibt es nichts zu routen (SIG-031).
            rows.sort(key=lambda row: row.is_single)
        changed = rows != self.visible
        self.visible = rows
        return changed
