#!/usr/bin/env python3
"""Misst die Güte des Routings auf einer Referenzplatine.

Das Skript prüft die Schwellen der Nutzeranforderungen zur Güte des Routings:
regelkonformes, vollständiges und sauberes Ergebnis.

@relation(UR-009, UR-015, UR-016, scope=file)

Es braucht eine laufende KiCad-Instanz (ab 10.0.1) mit eingeschalteter API und
offener Platine sowie ``kicad-cli``. Es löscht alle Leiterbahnen und Vias der
offenen Platine, routet alle Netze wie der Knopf des Plugins, speichert und
lässt den DRC von KiCad vor und nach dem Lauf rechnen. Nur mit einer Kopie der
Platine verwenden.

    python tools/measure_quality.py --pcb kopie/pic_programmer.kicad_pcb --board einfach
    python tools/measure_quality.py --pcb kopie/kit-dev-coldfire-xilinx_5213.kicad_pcb --board dicht

Referenzplatinen sind die Demos ``pic_programmer`` (einfach) und
``kit-dev-coldfire-xilinx_5213`` (dicht) von KiCad. Der Lauf auf der dichten
Platine dauert etwa eine halbe Stunde. Das Skript endet mit 1, wenn eine
Schwelle verletzt ist.

Für die laufende Plattform muss ein Kern vorhanden sein, zum Beispiel über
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

# Arten von DRC-Meldungen, die das verlegte Kupfer regelwidrig machen.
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
# Kupfer, das ohne Anschluss endet.
LOOSE_ENDS = frozenset({"track_dangling", "via_dangling"})

# Anteil der Netze, die vollständig verbunden sein müssen.
COMPLETE_SHARE = {"einfach": 1.0, "dicht": 0.8}
MEDIAN_RATIO = 1.1
NINETY_RATIO = 1.35
VIAS_PER_CONNECTION = 0.5


def figures(status: list[dict]) -> dict:
    """Kennzahlen aus dem Stand der Netze nach dem Lauf.

    Gezählt werden Netze mit mindestens zwei Endpunkten. Das Verhältnis von
    gerouteter zu minimaler Länge gilt für die vollständig verbundenen.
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
    """Eine Meldung des DRC, so dass sich dieselbe vor und nach dem Lauf gleicht."""
    places = sorted(
        (part.get("description", ""), part.get("pos", {}).get("x"), part.get("pos", {}).get("y"))
        for part in item.get("items", [])
    )
    return (item["type"], item.get("description", ""), tuple(places))


def new_messages(before: dict, after: dict, kinds: frozenset[str]) -> dict[str, int]:
    """Meldungen der Arten ``kinds``, die der DRC erst nach dem Lauf zeigt.

    Verglichen wird jede Meldung einzeln: Verschwindet eine alte und kommt
    eine neue derselben Art dazu, zählt die neue.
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
    """Je Schwelle: Name, Messwert als Text, eingehalten."""
    share = values["complete"] / values["nets"] if values["nets"] else 1.0
    return [
        ("UR-009 neue Regelverletzungen", str(sum(rule_errors.values())), not rule_errors),
        (
            f"UR-015 Netze vollständig (mindestens {COMPLETE_SHARE[board]:.0%})",
            f"{values['complete']} von {values['nets']} ({share:.0%})",
            share >= COMPLETE_SHARE[board],
        ),
        (
            f"UR-016 Länge zu minimaler Länge, Median (höchstens {MEDIAN_RATIO})",
            f"{values['median_ratio']:.2f}",
            values["median_ratio"] <= MEDIAN_RATIO,
        ),
        (
            f"UR-016 Netze bis zum {NINETY_RATIO}-fachen der minimalen Länge (mindestens 90 %)",
            f"{values['share_within_ninety']:.0%}",
            values["share_within_ninety"] >= 0.9,
        ),
        (
            f"UR-016 Vias je Verbindung (höchstens {VIAS_PER_CONNECTION})",
            f"{values['vias_per_connection']:.2f}",
            values["vias_per_connection"] <= VIAS_PER_CONNECTION,
        ),
        ("UR-016 Kupfer mit offenem Ende", str(sum(loose_ends.values())), not loose_ends),
    ]


def wrong_board(open_name: str, pcb: Path) -> str:
    """Grund, die offene Platine nicht anzufassen, sonst ein leerer Text.

    Das Skript löscht und speichert die in KiCad offene Platine und misst an
    der Datei ``pcb``. Beides muss dieselbe Platine sein, und es muss eine
    Kopie sein: Die Datei darf nicht unter den Demos von KiCad liegen.
    """
    if not pcb.is_file():
        return f"Die Datei {pcb} gibt es nicht."
    if Path(open_name).name != pcb.name:
        return (
            f"In KiCad ist {Path(open_name).name} offen, gemessen werden soll {pcb.name}. "
            "Nichts geändert."
        )
    if "demos" in pcb.resolve().parts:
        return f"{pcb} liegt in einem Ordner mit Demos. Bitte mit einer Kopie arbeiten."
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
    parser.add_argument("--pcb", type=Path, required=True, help="Datei der offenen Platine")
    parser.add_argument("--board", choices=sorted(COMPLETE_SHARE), required=True)
    args = parser.parse_args()

    from kipy import KiCad

    from diggerrouter.core import board_status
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
    print(f"Lauf: {seconds:.0f} s, Ende {result.end}, {result.tracks} Leiterbahnen, {result.vias} Vias")
    print(f"Offene Verbindungen laut KiCad: {len(after.get('unconnected_items', []))}")
    for name, value, kept in rows:
        print(f"{'ok  ' if kept else 'NEIN'} {name}: {value}")
    return 0 if all(kept for _, _, kept in rows) else 1


if __name__ == "__main__":
    sys.exit(main())
