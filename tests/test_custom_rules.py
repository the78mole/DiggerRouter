"""Tests für das Lesen der eigenen Regeln von KiCad zur Leiterbahnbreite (RK-040)."""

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
  (condition "A.Type == 'track' && A.hasNetclass('Power') || A.NetClass == \\"Supply\\"")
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
