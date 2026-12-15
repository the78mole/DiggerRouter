#!/usr/bin/env python3
"""Compares the routing state of the core with the view of KiCad.

The script needs a running KiCad instance (10.0.1 or later) with the API
switched on and an open board. It reads the board like the plugin, lets the
core compute the groups of connected endpoints and asks KiCad for every pad
which pads are connected to it. It prints deviations.

    python tools/compare_connectivity.py
    python tools/compare_connectivity.py --remove 150 --seed 3

``--remove`` first deletes randomly chosen tracks and vias so that unfinished
nets are checked too. That changes the open board: use only with a copy and do
not save afterwards.

A core has to be available for the running platform, for example through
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

from diggerrouter.core_process import board_status  # noqa: E402
from diggerrouter.kicad_board import read_board  # noqa: E402


def remove_random_items(board, count: int, seed: int) -> None:
    items = list(board.get_tracks()) + list(board.get_vias())
    victims = random.Random(seed).sample(items, min(count, len(items)))
    commit = board.begin_commit()
    board.remove_items(victims)
    board.push_commit(commit, "Test: tracks and vias removed")
    try:
        board.refill_zones(block=True)
    except Exception as error:  # noqa: BLE001 - large boards take longer
        # With outdated fills the comparison would not be meaningful.
        raise SystemExit(
            f"Refilling the copper zones failed ({error}). Wait until KiCad "
            "has finished, and repeat the comparison without --remove."
        ) from error


def kicad_groups(board, pads) -> int | None:
    """Number of groups of connected pads according to KiCad, ``None``
    without an answer."""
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
            # Otherwise KiCad names at least the pad itself. For some pads the
            # answer stays empty, then it is of no use for the comparison.
            return None
        for other in connected:
            if other.id.value in ids:
                parent[find(other.id.value)] = find(pad.id.value)
    return len({find(pad_id) for pad_id in ids})


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--remove", type=int, default=0, help="delete this many tracks and vias")
    parser.add_argument("--seed", type=int, default=1, help="seed for the selection")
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
            print(f"Deviation in {name}: KiCad {groups} groups, core {status[name]}")
    states = collections.Counter(net["state"] for net in status.values())
    print(
        f"{board.name}: {compared} nets compared, {differing} deviations, "
        f"{unanswered} without an answer from KiCad. Routing state: {dict(states)}"
    )
    return 1 if differing else 0


if __name__ == "__main__":
    sys.exit(main())
