"""Tests for reading the custom rules of KiCad: track width (RK-040), track
length and length matching (RTE-031)."""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

from diggerrouter import actions, route_messages, custom_rules, kicad_board, project_file  # noqa: E402

LAYERS = ["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]

RULES = """
(version 1)
# Kommentar mit (Klammern) und "Anführungszeichen"
(rule "Alle innen schmal"
  (layer inner)
  (constraint track_width (min 0.1mm) (opt 0.15mm) (max 0.2mm)))
(rule "HS außen"
  (layer outer)
  (condition "A.NetClass == 'HS'")
  (constraint track_width (opt 8mil)))
(rule "Power auf B.Cu"
  (layer "B.Cu")
  (condition "A.Type == 'track' && A.hasNetclass('Power') || A.NetClass == 'Supply'")
  (constraint track_width (min 0.5mm)))
(rule "HS auf In2"
  (layer "In2.Cu")
  (condition "A.NetClass == 'HS'")
  (constraint track_width (opt 200um)))
(rule "Abstand"
  (condition "A.NetClass == 'HS'")
  (constraint clearance (min 0.3mm)))
(rule "In einer Fläche"
  (condition "A.intersectsArea('Eng')")
  (constraint track_width (opt 0.1mm)))
"""


def test_breite_je_netzklasse_und_lage():
    """@relation(RK-040, scope=function)"""
    rules = custom_rules.read(RULES)
    assert [rule.name for rule in rules.widths] == ["Alle innen schmal", "HS außen", "Power auf B.Cu", "HS auf In2"]
    # What asks for more than layer and net class is named and not applied.
    assert rules.skipped == ["In einer Fläche"]
    widths = lambda name, width: custom_rules.layer_widths(rules, name, width, LAYERS)  # noqa: E731
    # Without a condition the rule applies to every class, "inner" to the inner
    # layers.
    assert widths("Default", 250_000) == {"In1.Cu": 150_000, "In2.Cu": 150_000}
    # The later rule takes precedence: HS on In2 with 0.2 mm. 8 mil are 0.2032
    # mm.
    assert widths("HS", 250_000) == {"F.Cu": 203_200, "In1.Cu": 150_000, "In2.Cu": 200_000, "B.Cu": 203_200}
    # Without a recommended width that of the class applies within the limits
    # of the rule.
    assert widths("Power", 300_000)["B.Cu"] == 500_000
    assert widths("Power", 800_000)["B.Cu"] == 800_000
    assert widths("Supply", 300_000)["B.Cu"] == 500_000
    # A net with several classes: hasNetclass matches, the comparison of the whole name does
    # not.
    assert widths("HS,Power", 300_000) == {"In1.Cu": 150_000, "In2.Cu": 150_000, "B.Cu": 500_000}


def test_lage_als_name_muster_und_schluesselwort():
    """@relation(RK-040, scope=function)"""
    rules = custom_rules.read(
        '(rule a (layer "In?.Cu") (constraint track_width (opt 0.1mm)))'
        '(rule b (layer "inner") (constraint track_width (opt 0.3mm)))'
        "(rule c (layer outer) (condition \"A.NetClass != 'X'\") (constraint track_width (max 0.2mm)))"
    )
    assert custom_rules.layer_widths(rules, "Default", 250_000, LAYERS) == {
        "F.Cu": 200_000,
        "In1.Cu": 100_000,
        "In2.Cu": 100_000,
        "B.Cu": 200_000,
    }
    assert custom_rules.layer_widths(rules, "X", 250_000, LAYERS) == {"In1.Cu": 100_000, "In2.Cu": 100_000}
    # Two layers: both are outer.
    assert custom_rules.layer_widths(rules, "X", 250_000, ["F.Cu", "B.Cu"]) == {}


@pytest.mark.parametrize("text", ['(rule "a" (layer inner)', "(rule a))", '(rule "offen'])
def test_kaputte_datei_ist_ein_fehler(text):
    """@relation(RK-040, scope=function)"""
    with pytest.raises(custom_rules.RuleFileError):
        custom_rules.read(text)


def test_unbekannte_einheit_wird_genannt():
    """@relation(RK-040, scope=function)"""
    rules = custom_rules.read('(rule "Zoll" (constraint track_width (opt 5parsec)))')
    assert rules.widths == [] and rules.skipped == ["Zoll"]
    # A width above 100 mm is not a track.
    huge = custom_rules.read('(rule "Riesig" (constraint track_width (opt 5000000mm)))')
    assert huge.widths == [] and huge.skipped == ["Riesig"]


def test_ohne_breite_der_klasse_gilt_die_des_kerns_in_den_grenzen():
    """@relation(RK-040, scope=function)"""
    rules = custom_rules.read(
        '(rule a (layer "F.Cu") (constraint track_width (min 0.1mm)))'
        '(rule b (layer "B.Cu") (constraint track_width (max 0.15mm)))'
    )
    assert custom_rules.layer_widths(rules, "Default", None, ["F.Cu", "B.Cu"]) == {"F.Cu": 200_000, "B.Cu": 150_000}


class FakeProject:
    def __init__(self, path, name="demo"):
        self.path, self.name = str(path), name


class FakeBoard:
    def __init__(self, path):
        self._project = FakeProject(path)

    def get_project(self):
        return self._project


def test_regeln_kommen_aus_der_datei_neben_dem_projekt(tmp_path):
    """@relation(RK-040, scope=function)"""
    board = FakeBoard(tmp_path)
    # Without a file there are no rules.
    assert project_file.read_custom_rules(board).widths == []
    (tmp_path / "demo.kicad_dru").write_text(RULES, encoding="utf-8")
    rules = project_file.read_custom_rules(board)
    classes = {
        "Default": {"name": "Default", "track_width": 250_000},
        "HS": {"name": "HS", "track_width": None},
        "Power": {"name": "Power", "track_width": 800_000},
    }
    project_file.apply_custom_rules(classes, rules, LAYERS)
    assert classes["Default"]["layer_widths"] == {"In1.Cu": 150_000, "In2.Cu": 150_000}
    # Without a width of its own the class computes with that of Default.
    assert classes["HS"]["layer_widths"]["In2.Cu"] == 200_000
    assert classes["Power"]["layer_widths"] == {"In1.Cu": 150_000, "In2.Cu": 150_000, "B.Cu": 800_000}
    # A broken file is an error: otherwise the plugin would route with wrong widths.
    (tmp_path / "demo.kicad_dru").write_text("(rule", encoding="utf-8")
    with pytest.raises(project_file.ProjectFileError):
        project_file.read_custom_rules(board)


def test_hinweis_auf_nicht_ausgewertete_regeln():
    """@relation(RK-040, scope=function)"""
    result = actions.RouteSummary(skipped_rules=["In einer Fläche"], tracks=3)
    hint = route_messages.rule_hint(result)
    assert 'Die eigene Regel "In einer Fläche" zur Leiterbahnbreite konnte' in hint
    assert route_messages.zone_hint(result) == hint
    # Without new tracks there is nothing to report.
    assert route_messages.rule_hint(actions.RouteSummary(skipped_rules=["x"])) == ""
    many = route_messages.rule_hint(actions.RouteSummary(skipped_rules=[str(i) for i in range(7)], tracks=1))
    assert many.startswith("Die eigenen Regeln") and "…" in many and "konnten" in many


@pytest.mark.parametrize(
    ("condition", "expected"),
    [
        # Measured at the DRC of KiCad 10.0.8 with the class POWER and the net
        # VCC.
        ("A.NetClass == 'POWER'", True),
        ("A.NetClass == 'power'", True),
        ("A.NetClass == 'POW*'", True),
        ("A.NetClass == 'P?WER'", True),
        ("A.NetClass=='POWER'", True),
        ("A.NetClass != 'POWER'", False),
        ("A.NetClass == 'POWER,Default'", False),
        ("A.hasNetclass('POWER')", True),
        ("A.hasNetclass('power')", False),
        ("A.hasNetclass('POW*')", True),
        ("A.hasExactNetclass('power')", False),
        ("!A.hasNetclass('POWER')", False),
        ("!(A.NetClass == 'POWER')", False),
        ("A.NetName == 'VCC'", True),
        ("A.NetName == 'vcc'", True),
        ("A.NetName == 'V*'", True),
        ("A.NetName == '/V*'", False),
        ("A.NetName != 'VCC'", False),
        ("A.NetClass == 'power' && A.NetName != 'VCC'", False),
        ("A.NetName == 'GND' || A.NetName == 'VCC'", True),
        ("A.NetClass == 'X' || (A.NetName == 'VCC' && A.Type == 'Track')", True),
        ("A.Type == 'track'", True),
        ("A.Type != 'Via'", True),
        # KiCad does not know strings in double quotes.
        ('A.NetClass == "POWER"', None),
        ("A.intersectsArea('Eng')", None),
        ("A.NetClass == B.NetClass", None),
        ("A.NetClass == 'POWER' &&", None),
        ("(A.NetClass == 'POWER'", None),
        ("A.Net == 'VCC'", None),
    ],
)
def test_bedingungen_wie_in_kicad(condition, expected):
    """@relation(RK-040, RTE-031, scope=function)"""
    parsed = custom_rules.Condition.parse(condition)
    assert (parsed.holds("POWER", "VCC") if parsed else None) is expected


def test_breite_nach_netzname_wird_genannt():
    """@relation(RK-040, scope=function)"""
    # The core knows the width per net class, not per net.
    rules = custom_rules.read("(rule \"Takt\" (condition \"A.NetName == 'CLK'\") (constraint track_width (opt 0.1mm)))")
    assert rules.widths == [] and rules.skipped == ["Takt"]


LENGTHS = """
(version 1)
(rule "Bus"
  (condition "A.NetClass == 'DDR'")
  (constraint length (min 30mm) (max 60mm)))
(rule "Takt"
  (condition "A.NetName == '/CLK*'")
  (constraint length (max 45mm)))
(rule "Gleich lang"
  (condition "A.hasNetclass('DDR') && A.NetName != '/CLK_N'")
  (constraint skew (max 0.5mm)))
(rule "Laufzeit"
  (condition "A.NetName == '/RST*'")
  (constraint length (max 100ps)))
(rule "Reset B"
  (condition "A.NetName == '/RST_B'")
  (constraint length (max 20mm)))
(rule "Nur innen"
  (layer inner)
  (condition "A.NetName == '/INT'")
  (constraint length (max 10mm)))
(rule "In einer Fläche"
  (condition "A.insideArea('Eng')")
  (constraint length (max 10mm)))
(rule "Breite und Länge"
  (condition "A.NetClass == 'Audio'")
  (constraint track_width (opt 0.3mm))
  (constraint length (max 80mm)))
"""


def test_laenge_und_laengengleichheit_je_netz():
    """@relation(RTE-031, scope=function)"""
    rules = custom_rules.read(LENGTHS)
    # Only the condition with the zone cannot be evaluated by the plugin.
    assert rules.skipped_lengths == ["In einer Fläche"] and rules.skipped == []
    nets = [
        ("/D0", "DDR"),
        ("/CLK_P", "DDR"),
        ("/CLK_N", "DDR"),
        ("/CLK_AUX", None),
        ("/RST", "Default"),
        ("/RST_B", "Default"),
        ("/INT", "Default"),
        ("/OUT", "Audio"),
        ("/LED", "Default"),
    ]
    assert custom_rules.net_specs(rules, nets) == {
        # Length within limits, and as long as the others: stays in place.
        "/D0": {"fixed": True, "length": {"min": 30_000_000, "max": 60_000_000}},
        # The later rule takes precedence.
        "/CLK_P": {"fixed": True, "length": {"max": 45_000_000}},
        "/CLK_N": {"length": {"max": 45_000_000}},
        "/CLK_AUX": {"length": {"max": 45_000_000}},
        # The core does not verify propagation delay and length on single
        # layers.
        "/RST": {"fixed": True},
        "/INT": {"fixed": True},
        # A later rule for the length replaces the one with the propagation
        # delay.
        "/RST_B": {"length": {"max": 20_000_000}},
        "/OUT": {"length": {"max": 80_000_000}},
    }
    # A rule can set width and length at once.
    assert custom_rules.layer_widths(rules, "Audio", 250_000, ["F.Cu", "B.Cu"]) == {"F.Cu": 300_000, "B.Cu": 300_000}
    assert custom_rules.net_specs(custom_rules.Rules(), nets) == {}


def test_hinweis_auf_nicht_ausgewertete_laengenregeln():
    """@relation(RTE-031, scope=function)"""
    result = actions.RouteSummary(skipped_length_rules=["In einer Fläche"], tracks=3, shoved=["/D0"])
    hint = route_messages.length_rule_hint(result)
    assert '"In einer Fläche"' in hint and "DRC" in hint
    assert hint in route_messages.zone_hint(result)
    # Without moved copper the run changes no length of other nets.
    assert route_messages.length_rule_hint(actions.RouteSummary(skipped_length_rules=["x"], tracks=3)) == ""


class FakeStackupLayer:
    def __init__(self, layer, thickness):
        self.layer, self.thickness = layer, thickness


class FakeStackupBoard:
    def __init__(self, entries):
        self._entries = entries

    def get_stackup(self):
        return type("Stackup", (), {"layers": self._entries})()


def test_hoehe_der_lagen_aus_dem_lagenaufbau():
    """@relation(RTE-031, scope=function)"""
    entries = [
        FakeStackupLayer(40, 0),  # silkscreen
        FakeStackupLayer(42, 10_000),  # solder mask
        FakeStackupLayer(3, 35_000),
        FakeStackupLayer(1, 200_000),
        FakeStackupLayer(4, 17_500),
        FakeStackupLayer(1, 1_075_000),
        FakeStackupLayer(34, 35_000),
        FakeStackupLayer(41, 10_000),
    ]
    layers = [(3, "F.Cu"), (4, "In1.Cu"), (34, "B.Cu")]
    assert kicad_board.layer_heights(FakeStackupBoard(entries), layers) == {
        "F.Cu": (0, 35_000),
        "In1.Cu": (235_000, 252_500),
        "B.Cu": (1_327_500, 1_362_500),
    }
    # If a layer is missing in the stackup, the value stays empty: vias then do
    # not count.
    assert kicad_board.layer_heights(FakeStackupBoard(entries[:4]), layers) == {}
    assert kicad_board.layer_heights(object(), layers) == {}


def test_vorgaben_zur_laenge_stehen_am_netz():
    """@relation(RTE-031, scope=function)"""
    nets = [{"name": "/D0", "class": "DDR"}, {"name": "/LED", "class": None}]
    project_file.apply_length_rules(nets, custom_rules.read(LENGTHS))
    assert nets == [
        {"name": "/D0", "class": "DDR", "spec": {"fixed": True, "length": {"min": 30_000_000, "max": 60_000_000}}},
        {"name": "/LED", "class": None},
    ]


@pytest.mark.parametrize(
    ("pattern", "value", "expected"),
    [
        ("", "", True),
        ("*", "", True),
        ("?", "", False),
        ("a*", "abc", True),
        ("*c", "abc", True),
        ("a*c", "abc", True),
        ("a*b*c", "aXbXbXc", True),
        ("a*b*c", "aXbXbX", False),
        ("a?c", "abc", True),
        ("a?c", "ac", False),
        ("abc", "abcd", False),
        ("abc*", "ab", False),
        ("**a**", "bab", True),
        ("[a]", "a", False),
        ("a.c", "abc", False),
    ],
)
def test_muster_mit_stern_und_fragezeichen(pattern, value, expected):
    """@relation(RK-040, RTE-031, scope=function)"""
    assert custom_rules._glob(pattern, value, False) is expected


def test_boesartige_bedingungen_halten_das_routen_nicht_auf():
    """@relation(RTE-031, scope=function)"""
    import time

    # Many stars against a name that just does not match.
    started = time.monotonic()
    assert custom_rules._glob("*a" * 60 + "*b", "a" * 200, True) is False
    assert time.monotonic() - started < 1.0
    # Deep nesting and very long conditions count as not understood.
    assert custom_rules.Condition.parse("!" * 5000 + "A.NetName == 'x'") is None
    assert custom_rules.Condition.parse("(" * 5000 + "A.NetName == 'x'" + ")" * 5000) is None
    assert custom_rules.Condition.parse(" || ".join(["A.NetName == 'x'"] * 2000)) is None
    deep = "(" * 30 + "A.NetName == 'x'" + ")" * 30
    assert custom_rules.Condition.parse(deep).holds("Default", "X") is True
    chain = custom_rules.Condition.parse(" || ".join(["A.NetName == 'x'"] * 90))
    assert chain.holds("Default", "y") is False
