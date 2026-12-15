"""Key figures and thresholds of the quality measurement on the reference
boards.

@relation(UR-009, UR-015, UR-016, scope=file)
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tools"))

import measure_quality as mq  # noqa: E402


def net(endpoints=2, state="routed", routed=110, minimum=100, vias=0):
    return {
        "endpoints": endpoints,
        "state": state,
        "routed_length": routed,
        "min_length": minimum,
        "vias": vias,
    }


def test_figures_count_only_nets_with_two_endpoints():
    values = mq.figures([net(), net(endpoints=1), net(state="partial", routed=10)])
    assert (values["nets"], values["complete"]) == (2, 1)
    assert values["median_ratio"] == 1.1


def test_length_ratio_looks_at_complete_nets_only():
    status = [net(routed=100)] * 9 + [net(routed=200), net(state="unrouted", routed=0)]
    values = mq.figures(status)
    assert values["median_ratio"] == 1.0
    assert values["share_within_ninety"] == 0.9


def test_vias_are_counted_per_connection():
    values = mq.figures([net(endpoints=3, vias=1), net(endpoints=3, vias=1)])
    assert values["vias_per_connection"] == 0.5


def message(kind, x=0.0):
    return {
        "type": kind,
        "description": "Text",
        "items": [{"description": "Track", "pos": {"x": x, "y": 1.0}}],
    }


def test_only_messages_the_run_added_count():
    before = {"violations": [message("clearance"), message("lib_footprint_issues")]}
    after = {
        "violations": [
            message("clearance"),
            message("clearance", 2.0),
            message("track_dangling"),
            message("lib_footprint_issues"),
        ]
    }
    assert mq.new_messages(before, after, mq.RULE_ERRORS) == {"clearance": 1}
    assert mq.new_messages(before, after, mq.LOOSE_ENDS) == {"track_dangling": 1}
    assert mq.new_messages(after, after, mq.RULE_ERRORS) == {}


def test_new_message_counts_even_if_an_old_one_of_its_kind_is_gone():
    before = {"violations": [message("clearance", 1.0)]}
    after = {"violations": [message("clearance", 2.0)]}
    assert mq.new_messages(before, after, mq.RULE_ERRORS) == {"clearance": 1}


def test_script_only_touches_the_board_it_measures(tmp_path):
    pcb = tmp_path / "kopie" / "a.kicad_pcb"
    assert "does not exist" in mq.wrong_board("a.kicad_pcb", pcb)
    pcb.parent.mkdir()
    pcb.write_text("")
    assert mq.wrong_board("a.kicad_pcb", pcb) == ""
    assert "Nothing changed" in mq.wrong_board("b.kicad_pcb", pcb)
    demo = tmp_path / "demos" / "a.kicad_pcb"
    demo.parent.mkdir()
    demo.write_text("")
    assert "copy" in mq.wrong_board("a.kicad_pcb", demo)


def test_thresholds_of_the_reference_boards():
    values = mq.figures([net()] * 8 + [net(state="partial")] * 2)
    dense = mq.evaluate(values, {}, {}, "dicht")
    assert all(kept for _, _, kept in dense)
    simple = mq.evaluate(values, {}, {}, "einfach")
    assert [kept for _, _, kept in simple] == [True, False, True, True, True, True]


def test_rule_errors_and_loose_ends_fail():
    values = mq.figures([net()])
    rows = mq.evaluate(values, {"clearance": 1}, {"track_dangling": 2}, "einfach")
    assert [kept for _, _, kept in rows] == [False, True, True, True, True, False]
    assert rows[-1][1] == "2"


def test_long_tracks_and_many_vias_fail():
    values = mq.figures([net(routed=130, vias=1)])
    rows = mq.evaluate(values, {}, {}, "einfach")
    assert [kept for _, _, kept in rows] == [True, True, False, True, False, True]
