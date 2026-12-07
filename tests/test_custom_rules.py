"""Tests für das Lesen der eigenen Regeln von KiCad: Leiterbahnbreite (RK-040),
Leitungslänge und Längengleichheit (RTE-031)."""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

from diggerrouter import actions, custom_rules, kicad_board  # noqa: E402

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
    # Was nach mehr als Lage und Netzklasse fragt, wird genannt und nicht angewendet.
    assert rules.skipped == ["In einer Fläche"]
    widths = lambda name, width: custom_rules.layer_widths(rules, name, width, LAYERS)  # noqa: E731
    # Ohne Bedingung gilt die Regel für jede Klasse, "inner" für die inneren Lagen.
    assert widths("Default", 250_000) == {"In1.Cu": 150_000, "In2.Cu": 150_000}
    # Die spätere Regel geht vor: HS auf In2 mit 0,2 mm. 8 mil sind 0,2032 mm.
    assert widths("HS", 250_000) == {"F.Cu": 203_200, "In1.Cu": 150_000, "In2.Cu": 200_000, "B.Cu": 203_200}
    # Ohne empfohlene Breite gilt die der Klasse in den Grenzen der Regel.
    assert widths("Power", 300_000)["B.Cu"] == 500_000
    assert widths("Power", 800_000)["B.Cu"] == 800_000
    assert widths("Supply", 300_000)["B.Cu"] == 500_000
    # Ein Netz mit mehreren Klassen: hasNetclass trifft, der Vergleich des ganzen Namens nicht.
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
    # Zwei Lagen: Beide sind außen.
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
    # Eine Breite über 100 mm ist keine Leiterbahn.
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
    # Ohne Datei gibt es keine Regeln.
    assert kicad_board.read_custom_rules(board).widths == []
    (tmp_path / "demo.kicad_dru").write_text(RULES, encoding="utf-8")
    rules = kicad_board.read_custom_rules(board)
    classes = {
        "Default": {"name": "Default", "track_width": 250_000},
        "HS": {"name": "HS", "track_width": None},
        "Power": {"name": "Power", "track_width": 800_000},
    }
    kicad_board.apply_custom_rules(classes, rules, LAYERS)
    assert classes["Default"]["layer_widths"] == {"In1.Cu": 150_000, "In2.Cu": 150_000}
    # Ohne eigene Breite rechnet die Klasse mit der von Default.
    assert classes["HS"]["layer_widths"]["In2.Cu"] == 200_000
    assert classes["Power"]["layer_widths"] == {"In1.Cu": 150_000, "In2.Cu": 150_000, "B.Cu": 800_000}
    # Eine kaputte Datei ist ein Fehler: Sonst routete das Plugin mit falschen Breiten.
    (tmp_path / "demo.kicad_dru").write_text("(rule", encoding="utf-8")
    with pytest.raises(kicad_board.ProjectFileError):
        kicad_board.read_custom_rules(board)


def test_hinweis_auf_nicht_ausgewertete_regeln():
    """@relation(RK-040, scope=function)"""
    result = actions.RouteResult(skipped_rules=["In einer Fläche"], tracks=3)
    hint = actions.rule_hint(result)
    assert 'Die eigene Regel "In einer Fläche" zur Leiterbahnbreite konnte' in hint
    assert actions.zone_hint(result) == hint
    # Ohne neue Leiterbahnen gibt es nichts zu melden.
    assert actions.rule_hint(actions.RouteResult(skipped_rules=["x"])) == ""
    many = actions.rule_hint(actions.RouteResult(skipped_rules=[str(i) for i in range(7)], tracks=1))
    assert many.startswith("Die eigenen Regeln") and "…" in many and "konnten" in many


@pytest.mark.parametrize(
    ("condition", "expected"),
    [
        # Gemessen am DRC von KiCad 10.0.8 mit der Klasse POWER und dem Netz VCC.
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
        # Zeichenketten in doppelten Anführungszeichen kennt KiCad nicht.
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
    # Der Kern kennt die Breite je Netzklasse, nicht je Netz.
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
    # Nur die Bedingung mit der Fläche kann das Plugin nicht auswerten.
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
        # Länge in Grenzen, und gleich lang wie die anderen: bleibt liegen.
        "/D0": {"fixed": True, "length": {"min": 30_000_000, "max": 60_000_000}},
        # Die spätere Regel geht vor.
        "/CLK_P": {"fixed": True, "length": {"max": 45_000_000}},
        "/CLK_N": {"length": {"max": 45_000_000}},
        "/CLK_AUX": {"length": {"max": 45_000_000}},
        # Laufzeit und Länge auf einzelnen Lagen rechnet der Kern nicht nach.
        "/RST": {"fixed": True},
        "/INT": {"fixed": True},
        # Eine spätere Regel zur Länge ersetzt die mit der Laufzeit.
        "/RST_B": {"length": {"max": 20_000_000}},
        "/OUT": {"length": {"max": 80_000_000}},
    }
    # Eine Regel kann Breite und Länge zugleich vorgeben.
    assert custom_rules.layer_widths(rules, "Audio", 250_000, ["F.Cu", "B.Cu"]) == {"F.Cu": 300_000, "B.Cu": 300_000}
    assert custom_rules.net_specs(custom_rules.Rules(), nets) == {}


def test_hinweis_auf_nicht_ausgewertete_laengenregeln():
    """@relation(RTE-031, scope=function)"""
    result = actions.RouteResult(skipped_length_rules=["In einer Fläche"], tracks=3, shoved=["/D0"])
    hint = actions.length_rule_hint(result)
    assert '"In einer Fläche"' in hint and "DRC" in hint
    assert hint in actions.zone_hint(result)
    # Ohne verschobenes Kupfer ändert der Lauf keine Länge anderer Netze.
    assert actions.length_rule_hint(actions.RouteResult(skipped_length_rules=["x"], tracks=3)) == ""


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
        FakeStackupLayer(40, 0),  # Bestückungsdruck
        FakeStackupLayer(42, 10_000),  # Lötstopp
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
    # Fehlt eine Lage im Aufbau, bleibt die Angabe leer: Vias zählen dann nicht.
    assert kicad_board.layer_heights(FakeStackupBoard(entries[:4]), layers) == {}
    assert kicad_board.layer_heights(object(), layers) == {}


def test_vorgaben_zur_laenge_stehen_am_netz():
    """@relation(RTE-031, scope=function)"""
    nets = [{"name": "/D0", "class": "DDR"}, {"name": "/LED", "class": None}]
    kicad_board.apply_length_rules(nets, custom_rules.read(LENGTHS))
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

    # Viele Sterne gegen einen Namen, der knapp nicht passt.
    started = time.monotonic()
    assert custom_rules._glob("*a" * 60 + "*b", "a" * 200, True) is False
    assert time.monotonic() - started < 1.0
    # Tiefe Schachtelung und sehr lange Bedingungen gelten als nicht verstanden.
    assert custom_rules.Condition.parse("!" * 5000 + "A.NetName == 'x'") is None
    assert custom_rules.Condition.parse("(" * 5000 + "A.NetName == 'x'" + ")" * 5000) is None
    assert custom_rules.Condition.parse(" || ".join(["A.NetName == 'x'"] * 2000)) is None
    deep = "(" * 30 + "A.NetName == 'x'" + ")" * 30
    assert custom_rules.Condition.parse(deep).holds("Default", "X") is True
    chain = custom_rules.Condition.parse(" || ".join(["A.NetName == 'x'"] * 90))
    assert chain.holds("Default", "y") is False
