#!/usr/bin/env python3
"""Measures the quality of the routing on a reference board.

The script checks the thresholds of the user requirements for the quality of the routing:
rule-compliant, complete and clean result.

@relation(UR-009, UR-015, UR-016, scope=file)

It needs a running KiCad instance (10.0.1 or later) with the API switched on and an open board as
well as ``kicad-cli``. It deletes all tracks and vias of the open board, routes all nets like the
button of the plugin, saves and lets the DRC of KiCad run before and after the run. Use only with a
copy of the board.

    python tools/measure_quality.py --pcb kopie/pic_programmer.kicad_pcb --board einfach
    python tools/measure_quality.py --pcb kopie/kit-dev-coldfire-xilinx_5213.kicad_pcb --board dicht

Reference boards are the demos ``pic_programmer`` (simple, ``einfach``) and
``kit-dev-coldfire-xilinx_5213`` (dense, ``dicht``) of KiCad. The run on the dense board takes about
half an hour. The script ends with 1 if a threshold is violated.

A core has to be available for the running platform, for example through
``DIGGERROUTER_CORE=target/release/digger-core``.
"""

from __future__ import annotations

import argparse
import collections
import json
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "plugin"))

# Kinds of DRC messages that make the laid copper violate the rules.
RULE_ERRORS = frozenset(
    {
        "clearance",
        "shorting_items",
        "tracks_crossing",
        "track_width",
        "via_diameter",
        "annular_width",
        "drill_out_of_range",
        "hole_clearance",
        "hole_to_hole",
        "copper_edge_clearance",
    }
)
# Copper that ends without a connection.
LOOSE_ENDS = frozenset({"track_dangling", "via_dangling"})

# Share of the nets that have to be connected completely.
COMPLETE_SHARE = {"einfach": 1.0, "dicht": 0.8}
MEDIAN_RATIO = 1.1
NINETY_RATIO = 1.35
VIAS_PER_CONNECTION = 0.5


def figures(status: list[dict]) -> dict:
    """Key figures from the state of the nets after the run.

    Nets with at least two endpoints are counted. The ratio of routed to
    minimal length applies to the completely connected ones.
    """
    nets = [net for net in status if net["endpoints"] >= 2]
    done = [net for net in nets if net["state"] == "routed"]
    ratios = sorted(
        net["routed_length"] / net["min_length"] for net in done if net["min_length"] > 0
    )
    connections = sum(net["endpoints"] - 1 for net in nets)
    return {
        "nets": len(nets),
        "complete": len(done),
        "median_ratio": statistics.median(ratios) if ratios else 0.0,
        "share_within_ninety": (
            sum(1 for ratio in ratios if ratio <= NINETY_RATIO) / len(ratios) if ratios else 1.0
        ),
        "vias_per_connection": (
            sum(net["vias"] for net in nets) / connections if connections else 0.0
        ),
    }


def _message(item: dict) -> tuple:
    """A message of the DRC, such that the same one before and after the run
    compares equal."""
    places = sorted(
        (part.get("description", ""), part.get("pos", {}).get("x"), part.get("pos", {}).get("y"))
        for part in item.get("items", [])
    )
    return (item["type"], item.get("description", ""), tuple(places))


def new_messages(before: dict, after: dict, kinds: frozenset[str]) -> dict[str, int]:
    """Messages of the kinds ``kinds`` that the DRC shows only after the run.

    Every message is compared on its own: if an old one disappears and a new
    one of the same kind is added, the new one counts.
    """
    def messages(report: dict) -> collections.Counter:
        return collections.Counter(
            _message(item) for item in report.get("violations", []) if item["type"] in kinds
        )

    added = messages(after) - messages(before)
    count: collections.Counter = collections.Counter()
    for message, times in added.items():
        count[message[0]] += times
    return dict(sorted(count.items()))


def evaluate(values: dict, rule_errors: dict, loose_ends: dict, board: str) -> list[tuple]:
    """Per threshold: name, measured value as text, met."""
    share = values["complete"] / values["nets"] if values["nets"] else 1.0
    return [
        ("UR-009 new rule violations", str(sum(rule_errors.values())), not rule_errors),
        (
            f"UR-015 nets complete (at least {COMPLETE_SHARE[board]:.0%})",
            f"{values['complete']} of {values['nets']} ({share:.0%})",
            share >= COMPLETE_SHARE[board],
        ),
        (
            f"UR-016 length to minimal length, median (at most {MEDIAN_RATIO})",
            f"{values['median_ratio']:.2f}",
            values["median_ratio"] <= MEDIAN_RATIO,
        ),
        (
            f"UR-016 nets up to {NINETY_RATIO} times the minimal length (at least 90 %)",
            f"{values['share_within_ninety']:.0%}",
            values["share_within_ninety"] >= 0.9,
        ),
        (
            f"UR-016 vias per connection (at most {VIAS_PER_CONNECTION})",
            f"{values['vias_per_connection']:.2f}",
            values["vias_per_connection"] <= VIAS_PER_CONNECTION,
        ),
        ("UR-016 copper with an open end", str(sum(loose_ends.values())), not loose_ends),
    ]


def wrong_board(open_name: str, pcb: Path) -> str:
    """Reason not to touch the open board, otherwise an empty text.

    The script deletes and saves the board open in KiCad and measures on the
    file ``pcb``. Both have to be the same board, and it has to be a copy: the
    file must not lie among the demos of KiCad.
    """
    if not pcb.is_file():
        return f"The file {pcb} does not exist."
    if Path(open_name).name != pcb.name:
        return (
            f"{Path(open_name).name} is open in KiCad, but {pcb.name} is to be measured. "
            "Nothing changed."
        )
    if "demos" in pcb.resolve().parts:
        return f"{pcb} lies in a folder with demos. Please work with a copy."
    return ""


def drc(pcb: Path) -> dict:
    with tempfile.TemporaryDirectory() as folder:
        report = Path(folder) / "drc.json"
        subprocess.run(
            [
                "kicad-cli", "pcb", "drc", "--refill-zones", "--all-track-errors",
                "--severity-all", "--format", "json", "-o", str(report), str(pcb),
            ],
            check=True,
            capture_output=True,
        )
        return json.loads(report.read_text(encoding="utf-8"))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--pcb", type=Path, required=True, help="file of the open board")
    parser.add_argument("--board", choices=sorted(COMPLETE_SHARE), required=True)
    args = parser.parse_args()

    from kipy import KiCad

    from diggerrouter.core_process import board_status
    from diggerrouter.kicad_backend import KiCadBackend
    from diggerrouter.kicad_board import read_board

    board = KiCad(timeout_ms=300_000).get_board()
    problem = wrong_board(board.name, args.pcb)
    if problem:
        print(problem, file=sys.stderr)
        return 2
    board.remove_items(list(board.get_tracks()) + list(board.get_vias()))
    board.refill_zones()
    time.sleep(5)
    board.save()
    before = drc(args.pcb)

    backend = KiCadBackend()
    started = time.monotonic()
    result = backend.route(backend.unfinished_nets())
    seconds = time.monotonic() - started
    board.refill_zones()
    time.sleep(5)
    board.save()
    after = drc(args.pcb)

    values = figures(board_status(read_board(board)))
    rows = evaluate(
        values,
        new_messages(before, after, RULE_ERRORS),
        new_messages(before, after, LOOSE_ENDS),
        args.board,
    )
    print(f"Run: {seconds:.0f} s, end {result.end}, {result.tracks} tracks, {result.vias} vias")
    print(f"Open connections according to KiCad: {len(after.get('unconnected_items', []))}")
    for name, value, kept in rows:
        print(f"{'ok  ' if kept else 'FAIL'} {name}: {value}")
    return 0 if all(kept for _, _, kept in rows) else 1


if __name__ == "__main__":
    sys.exit(main())
