"""Inhalt der Signalliste ohne Bedienoberfläche: Zeilen, Sortierung, Filter.

Das Fenster in ``signal_window.py`` zeigt diese Zeilen an. Die Logik steht
hier getrennt, damit sie sich ohne Qt und ohne KiCad prüfen lässt.
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from typing import Iterable

#: Routing-Stände, wie der Kern sie meldet (RTE-013), und ``single`` für ein
#: Netz mit nur einem Endpunkt (SIG-011).
SINGLE, UNROUTED, PARTIAL, ROUTED = "single", "unrouted", "partial", "routed"

STATE_LABELS = {
    SINGLE: "nur ein Endpunkt",
    UNROUTED: "nicht geroutet",
    PARTIAL: "teilweise geroutet",
    ROUTED: "vollständig geroutet",
}


@dataclass(frozen=True)
class Row:
    """Eine Zeile der Signalliste: ein Netz (SIG-010)."""

    name: str
    #: ``y``: Zahl der Endpunkte.
    endpoints: int
    #: ``x``: Zahl der verbundenen Endpunkte.
    connected: int
    state: str
    #: Länge des minimalen Spannbaums in Nanometern (SIG-019).
    min_length: int
    #: Summe der Leiterbahnlängen in Nanometern (SIG-020).
    routed_length: int
    tracks: int = 0
    vias: int = 0
    #: Zahl der gesperrten Leiterbahnen und Vias.
    locked: int = 0

    @property
    def progress_label(self) -> str:
        """Beschriftung des Fortschrittsbalkens: ``x/y``, kein Prozentwert (SIG-016)."""
        return f"{self.connected}/{self.endpoints}"

    @property
    def fraction(self) -> float:
        """Anteil ``x`` von ``y`` zwischen 0 und 1 (SIG-015)."""
        return self.connected / self.endpoints if self.endpoints else 0.0

    @property
    def is_single(self) -> bool:
        return self.state == SINGLE

    @property
    def can_route(self) -> bool:
        """Gibt es für "routen" etwas zu tun (SIG-021)?"""
        return self.state in (UNROUTED, PARTIAL)

    @property
    def can_dissolve(self) -> bool:
        """Gibt es Leiterbahnen oder Vias, die "auflösen" entfernt (SIG-022)?"""
        return self.tracks + self.vias > 0


def rows_from_status(nets: Iterable[dict]) -> list[Row]:
    """Zeilen aus der Antwort des Kerns auf das Kommando ``status``."""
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
        )
        for net in nets
    ]


_NUMBER = re.compile(r"(\d+)")


def name_key(name: str) -> tuple:
    """Sortierschlüssel für Netznamen: ``D2`` kommt vor ``D10`` (SIG-030)."""
    parts = _NUMBER.split(name.casefold())
    return tuple((0, int(part)) if part.isdigit() else (1, part) for part in parts)


def completeness_key(row: Row) -> tuple:
    """Sortierschlüssel nach Vollständigkeit, bei Gleichstand nach Name (SIG-031).

    Netze mit nur einem Endpunkt stehen am Ende: Bei ihnen gibt es nichts zu
    routen.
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
    """Netzname, wie KiCad ihn anzeigt: ``{slash}`` im Namen wird zu ``/``."""
    return _ESCAPE.sub(lambda match: _ESCAPES[match.group(0)], name)


def matches(row: Row, text: str) -> bool:
    """Enthält der Name des Netzes den Suchtext (SIG-032)? Groß und klein zählen gleich."""
    return text.strip().casefold() in display_name(row.name).casefold()


def format_length(nanometers: int) -> str:
    """Länge in Millimetern mit zwei Nachkommastellen, zum Beispiel ``12,35``."""
    return f"{nanometers / 1_000_000:.2f}".replace(".", ",")


def summary(rows: Iterable[Row]) -> str:
    """Eine Zeile Überblick für die Statuszeile des Fensters."""
    counts = {SINGLE: 0, UNROUTED: 0, PARTIAL: 0, ROUTED: 0}
    for row in rows:
        counts[row.state] += 1
    total = sum(counts.values())
    text = (
        f"{total} Netze: {counts[ROUTED]} vollständig, {counts[PARTIAL]} teilweise, "
        f"{counts[UNROUTED]} nicht geroutet"
    )
    if counts[SINGLE]:
        text += f", {counts[SINGLE]} mit nur einem Endpunkt"
    return text


def locked_question(rows: Iterable[Row]) -> str | None:
    """Text der Rückfrage vor dem Auflösen gesperrter Elemente (RTE-007).

    ``None``, wenn keines der Netze gesperrte Leiterbahnen oder Vias hat.
    """
    affected = [row for row in rows if row.locked]
    if not affected:
        return None
    total = sum(row.locked for row in affected)
    elements = "gesperrte Leiterbahn oder ein gesperrtes Via" if total == 1 else "gesperrte Leiterbahnen oder Vias"
    if len(affected) == 1:
        where = f"Das Netz {affected[0].name} enthält"
    else:
        names = ", ".join(row.name for row in affected[:5])
        if len(affected) > 5:
            names += f" und {len(affected) - 5} weitere"
        where = f"Die Netze {names} enthalten"
    count = "eine" if total == 1 else str(total)
    return f"{where} {count} {elements}. Auch diese löschen?"
