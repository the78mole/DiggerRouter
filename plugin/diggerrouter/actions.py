"""Aktionen des Plugins auf der Platine: bisher das Auflösen von Netzen.

Jede Aktion läuft in einem einzigen Commit der IPC-API. KiCad legt dafür genau
einen Undo-Schritt an (RTE-040).
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Iterable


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
