#!/usr/bin/env python3
"""Vergleicht den Routing-Stand des Kerns mit der Sicht von KiCad.

Das Skript braucht eine laufende KiCad-Instanz (ab 10.0.1) mit eingeschalteter
API und offener Platine. Es liest die Platine wie das Plugin, lässt den Kern
die Gruppen verbundener Endpunkte berechnen und fragt KiCad für jedes Pad,
welche Pads mit ihm verbunden sind. Abweichungen gibt es aus.

    python tools/compare_connectivity.py
    python tools/compare_connectivity.py --remove 150 --seed 3

``--remove`` löscht vorher zufällig gewählte Leiterbahnen und Vias, damit auch
unfertige Netze geprüft werden. Das ändert die offene Platine: nur mit einer
Kopie verwenden und danach nicht speichern.

Für die laufende Plattform muss ein Kern vorhanden sein, zum Beispiel über
``DIGGERROUTER_CORE=target/release/digger-core``.

@relation(RTE-011, RTE-012, scope=file)
"""

from __future__ import annotations

import argparse
import collections
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "plugin"))

from diggerrouter.core import board_status  # noqa: E402
from diggerrouter.kicad_board import read_board  # noqa: E402


def remove_random_items(board, count: int, seed: int) -> None:
    items = list(board.get_tracks()) + list(board.get_vias())
    victims = random.Random(seed).sample(items, min(count, len(items)))
    commit = board.begin_commit()
    board.remove_items(victims)
    board.push_commit(commit, "Test: Leiterbahnen und Vias entfernt")
    try:
        board.refill_zones(block=True)
    except Exception as error:  # noqa: BLE001 - große Platinen brauchen länger
        # Mit veralteten Füllungen wäre der Vergleich nicht aussagekräftig.
        raise SystemExit(
            f"Kupferflächen neu füllen ist fehlgeschlagen ({error}). Warten, bis KiCad "
            "fertig ist, und den Vergleich ohne --remove wiederholen."
        ) from error


def kicad_groups(board, pads) -> int | None:
    """Zahl der Gruppen verbundener Pads laut KiCad, ``None`` ohne Antwort."""
    from kipy.proto.common.types import KiCadObjectType

    ids = {pad.id.value for pad in pads}
    parent = {pad_id: pad_id for pad_id in ids}

    def find(pad_id: str) -> str:
        while parent[pad_id] != pad_id:
            parent[pad_id] = parent[parent[pad_id]]
            pad_id = parent[pad_id]
        return pad_id

    for pad in pads:
        connected = board.get_connected_items(pad, types=[KiCadObjectType.KOT_PCB_PAD])
        if not connected:
            # KiCad nennt sonst mindestens das Pad selbst. Für manche Pads
            # bleibt die Antwort leer, dann taugt sie nicht zum Vergleich.
            return None
        for other in connected:
            if other.id.value in ids:
                parent[find(other.id.value)] = find(pad.id.value)
    return len({find(pad_id) for pad_id in ids})


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--remove", type=int, default=0, help="so viele Leiterbahnen und Vias löschen")
    parser.add_argument("--seed", type=int, default=1, help="Startwert für die Auswahl")
    args = parser.parse_args()

    from kipy import KiCad

    board = KiCad().get_board()
    if args.remove:
        remove_random_items(board, args.remove, args.seed)

    model = read_board(board)
    status = {net["name"]: net for net in board_status(model)}
    no_connect = {pad["id"] for pad in model["pads"] if pad["no_connect"]}
    pads_by_net = collections.defaultdict(list)
    for pad in board.get_pads():
        if pad.net.name in status and pad.id.value not in no_connect:
            pads_by_net[pad.net.name].append(pad)

    compared = unanswered = differing = 0
    for name, pads in sorted(pads_by_net.items()):
        groups = kicad_groups(board, pads)
        if groups is None:
            unanswered += 1
            continue
        compared += 1
        if groups != status[name]["groups"]:
            differing += 1
            print(f"Abweichung in {name}: KiCad {groups} Gruppen, Kern {status[name]}")
    states = collections.Counter(net["state"] for net in status.values())
    print(
        f"{board.name}: {compared} Netze verglichen, {differing} Abweichungen, "
        f"{unanswered} ohne Antwort von KiCad. Routing-Stand: {dict(states)}"
    )
    return 1 if differing else 0


if __name__ == "__main__":
    sys.exit(main())
