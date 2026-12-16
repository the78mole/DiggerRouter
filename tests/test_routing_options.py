"""Tests for the settings of the routing."""

from __future__ import annotations

import json
import sys
from pathlib import Path
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

from diggerrouter import option_hints, actions, route_messages, routing_options  # noqa: E402
from diggerrouter.actions import RouteSummary  # noqa: E402
from diggerrouter.routing_options import LayerOption, RoutingOptions  # noqa: E402


def test_vorgaben_entsprechen_dem_kern():
    assert RoutingOptions().to_core() == {
        "max_passes": 4,
        "stagnation_passes": 1,
        "time_limit_ms": 600_000,
        "layers": [],
        "vias": {"allowed": True, "cost": 5_000_000, "blind_cost": 7_500_000, "micro_cost": 7_500_000, "in_pad": False},
        "angles": "45",
        "class_angles": {},
        "net_angles": {},
        "exclude_classes": [],
        "priority_classes": [],
        "priority_rip_cost": 100_000_000,
        "loose_classes": [],
        "loop_classes": [],
        "optimize_passes": 1,
        "fallback_runs": 2,
        "level": "shove",
        "shove_depth": 3,
        "fixed_classes": [],
        "zones": {"cost": 1.0, "nets": {}, "areas": {}},
    }


def test_einstellungen_fuer_den_kern():
    options = RoutingOptions(
        layers={
            "F.Cu": LayerOption("prefer", "horizontal"),
            "In1.Cu": LayerOption("exclude"),
            "B.Cu": LayerOption(),
        },
        vias_allowed=False,
        via_cost_mm=12.5,
        via_cost_blind_mm=20,
        via_cost_micro_mm=3,
        via_in_pad=True,
        priority_rip_cost_mm=250,
        angles="any",
        class_angles={"HS": "90"},
        net_angles={"CLK": "45"},
        exclude_classes=["Power"],
        priority_classes=["HS"],
        loose_classes=["Analog"],
        optimize_passes=3,
        max_passes=7,
        stagnation_passes=2,
        time_limit_min=1.5,
    )
    assert options.to_core() == {
        "max_passes": 7,
        "stagnation_passes": 2,
        "time_limit_ms": 90_000,
        "layers": [
            {"name": "F.Cu", "usage": "prefer", "direction": "horizontal"},
            {"name": "In1.Cu", "usage": "exclude", "direction": "none"},
        ],
        # RK-022: cost per via type.
        "vias": {
            "allowed": False,
            "cost": 12_500_000,
            "blind_cost": 20_000_000,
            "micro_cost": 3_000_000,
            "in_pad": True,
        },
        "angles": "any",
        "class_angles": {"HS": "90"},
        "net_angles": {"CLK": "45"},
        "exclude_classes": ["Power"],
        "priority_classes": ["HS"],
        "priority_rip_cost": 250_000_000,
        "loose_classes": ["Analog"],
        "loop_classes": [],
        "optimize_passes": 3,
        "fallback_runs": 2,
        "level": "shove",
        "shove_depth": 3,
        "fixed_classes": [],
        "zones": {"cost": 1.0, "nets": {}, "areas": {}},
    }


def test_unbekannte_lagen_und_klassen_bleiben_weg():
    """@relation(RTE-051, scope=function)"""
    # A layer that no longer exists shall not prevent routing.
    options = RoutingOptions(
        layers={"F.Cu": LayerOption("avoid"), "In1.Cu": LayerOption("exclude")},
        exclude_classes=["Power", "Alt"],
        priority_classes=["Alt"],
        loose_classes=["Alt", "Default"],
    )
    core = options.to_core(["F.Cu", "B.Cu"], ["Default", "Power"])
    assert core["loose_classes"] == ["Default"]
    assert core["layers"] == [{"name": "F.Cu", "usage": "avoid", "direction": "none"}]
    assert core["exclude_classes"] == ["Power"]
    assert core["priority_classes"] == []


def test_speichern_und_laden(tmp_path):
    """@relation(RTE-050, scope=function)"""
    path = tmp_path / "demo.diggerrouter.json"
    options = RoutingOptions(
        layers={"In2.Cu": LayerOption("avoid", "vertical")},
        via_cost_mm=8.0,
        exclude_classes=["Power"],
        time_limit_min=3.0,
    )
    routing_options.save(path, options)
    assert routing_options.load(path) == options
    assert json.loads(path.read_text(encoding="utf-8"))["layers"] == {
        "In2.Cu": {"usage": "avoid", "direction": "vertical"}
    }


def test_fehlende_oder_kaputte_datei_ergibt_die_vorgaben(tmp_path):
    """@relation(RTE-051, scope=function)"""
    assert routing_options.load(None) == RoutingOptions()
    assert routing_options.load(tmp_path / "fehlt.json") == RoutingOptions()
    broken = tmp_path / "kaputt.json"
    broken.write_text("{", encoding="utf-8")
    assert routing_options.load(broken) == RoutingOptions()


def test_unpassende_werte_bekommen_die_vorgabe():
    """@relation(RK-056, RK-057, scope=function)"""
    options = RoutingOptions.from_json(
        {
            "layers": {"F.Cu": {"usage": "oben", "direction": "vertical"}, "B.Cu": 3, "In1.Cu": {"usage": ["avoid"]}},
            "vias_allowed": "nein",
            "via_cost_mm": 1000,
            "exclude_classes": ["Power", 7],
            "loose_classes": ["Analog", None],
            "optimize_passes": 50,
            "max_passes": 0,
            "stagnation_passes": True,
            "time_limit_min": -1,
        }
    )
    assert options.layers == {"F.Cu": LayerOption("normal", "vertical"), "In1.Cu": LayerOption()}
    assert options.vias_allowed is True
    assert options.via_cost_mm == routing_options.VIA_COST_MAX
    assert options.exclude_classes == ["Power"]
    assert options.loose_classes == ["Analog"]
    assert options.optimize_passes == routing_options.OPTIMIZE_PASSES_MAX
    assert RoutingOptions.from_json({"optimize_passes": 0}).optimize_passes == 0
    assert options.max_passes == 1
    assert options.stagnation_passes == 1
    assert options.time_limit_min == 0.1


def test_wiederholungen_mit_ausweichstrategie():
    """@relation(RK-059, scope=function)"""
    assert RoutingOptions().fallback_runs == routing_options.FALLBACK_RUNS_MAX
    options = RoutingOptions.from_json({"fallback_runs": 0})
    assert options.fallback_runs == 0
    assert options.to_core()["fallback_runs"] == 0
    assert RoutingOptions.from_json(options.to_json()).fallback_runs == 0
    # There are no more strategies than the core knows.
    assert RoutingOptions.from_json({"fallback_runs": 50}).fallback_runs == routing_options.FALLBACK_RUNS_MAX
    assert RoutingOptions.from_json({"fallback_runs": "viele"}).fallback_runs == routing_options.FALLBACK_RUNS_MAX


def test_datei_liegt_neben_dem_projekt(tmp_path):
    """@relation(RTE-050, scope=function)"""
    board = SimpleNamespace(get_project=lambda: SimpleNamespace(path=str(tmp_path), name="demo"))
    assert routing_options.options_path(board) == tmp_path / "demo.diggerrouter.json"
    unsaved = SimpleNamespace(get_project=lambda: SimpleNamespace(path="", name=""))
    assert routing_options.options_path(unsaved) is None
    assert routing_options.options_path(object()) is None


def test_hinweis_nennt_die_wirkung_in_leiterbahnlaenge():
    """@relation(RK-091, scope=function)"""
    hint = option_hints.via_cost_hint(7.5)
    assert "Ein Via zählt wie 7,5 mm Leiterbahn." in hint
    assert "um mehr als 15 mm länger" in hint
    assert "Sinnvoll sind 1 bis 30 mm, die Vorgabe ist 5 mm" in hint


def test_routen_gibt_dem_kern_die_einstellungen_des_projekts(tmp_path):
    """@relation(RTE-050, scope=function)"""
    routing_options.save(
        tmp_path / "demo.diggerrouter.json",
        RoutingOptions(layers={"B.Cu": LayerOption("avoid"), "In1.Cu": LayerOption("exclude")}, via_cost_mm=9.0),
    )
    board = SimpleNamespace(get_project=lambda: SimpleNamespace(path=str(tmp_path), name="demo"))
    model = {"layers": [{"name": "F.Cu"}, {"name": "B.Cu"}], "classes": [{"name": "Default"}]}
    seen = {}

    def solve(model, todo, options):
        seen.update(options)
        return {"tracks": [], "vias": [], "nets": [{"name": "A", "complete": False, "open": []}], "end": "passes"}

    actions.route(
        board,
        ["A"],
        read=lambda board: model,
        status=lambda model: [{"name": "A", "state": "unrouted", "min_length": 1}],
        solve=solve,
    )
    assert seen["layers"] == [{"name": "B.Cu", "usage": "avoid", "direction": "none"}]
    assert seen["vias"]["cost"] == 9_000_000


def test_ausgeschlossene_netze_sind_nicht_unvollstaendig():
    """@relation(RK-043, RK-059, scope=function)"""
    solved = {
        "tracks": [],
        "vias": [],
        "nets": [{"name": "VCC", "complete": False, "excluded": True, "open": []}],
        "end": "passes",
    }
    result = actions.route(
        object(),
        ["VCC"],
        read=lambda board: {},
        status=lambda model: [{"name": "VCC", "state": "unrouted", "min_length": 1}],
        solve=lambda model, todo, options: solved,
    )
    assert result.excluded == ["VCC"]
    assert result.incomplete == []
    # RK-059: without a value from the core it was one run.
    assert result.attempts == 1
    solved["attempts"] = 3
    again = actions.route(
        object(),
        ["VCC"],
        read=lambda board: {},
        status=lambda model: [{"name": "VCC", "state": "unrouted", "min_length": 1}],
        solve=lambda model, todo, options: solved,
    )
    assert again.attempts == 3
    assert route_messages.route_summary(result) == (
        "VCC gehört zu einer Netzklasse, die in den Einstellungen vom Routen ausgeschlossen ist."
    )


def test_rueckmeldung_nennt_ausgeschlossene_netze():
    """@relation(RK-043, scope=function)"""
    result = RouteSummary(nets=["A", "B", "VCC", "VDD"], tracks=3, excluded=["VCC", "VDD"])
    assert route_messages.route_summary(result) == (
        "2 Netze geroutet: 3 Leiterbahnen verlegt. Rückgängig mit Strg+Z im PCB-Editor. "
        "2 Netze (VCC, VDD) gehören zu einer Netzklasse, die in den Einstellungen vom Routen ausgeschlossen ist."
    )


def test_nan_und_unendlich_bekommen_die_vorgabe(tmp_path):
    """@relation(RTE-051, scope=function)"""
    # json reads NaN and Infinity without an error.
    path = tmp_path / "demo.diggerrouter.json"
    path.write_text('{"via_cost_mm": NaN, "time_limit_min": Infinity, "max_passes": NaN}', encoding="utf-8")
    assert routing_options.load(path) == RoutingOptions()
    routing_options.load(path).to_core()


def test_speichern_ersetzt_die_datei_in_einem_schritt(tmp_path, monkeypatch):
    """@relation(RTE-052, scope=function)"""
    path = tmp_path / "demo.diggerrouter.json"
    routing_options.save(path, RoutingOptions(via_cost_mm=8.0))

    def fail(source, target):
        raise OSError("Platte voll")

    monkeypatch.setattr(routing_options.os, "replace", fail)
    try:
        routing_options.save(path, RoutingOptions(via_cost_mm=20.0))
    except OSError:
        pass
    else:
        raise AssertionError("the error has to reach the caller")
    # The old file is still there, and no leftover remains.
    assert routing_options.load(path).via_cost_mm == 8.0
    assert [entry.name for entry in tmp_path.iterdir()] == [path.name]


def test_speichern_folgt_keinem_verweis(tmp_path):
    """@relation(RTE-052, scope=function)"""
    other = tmp_path / "andere.txt"
    other.write_text("bleibt", encoding="utf-8")
    path = tmp_path / "demo.diggerrouter.json"
    try:
        path.symlink_to(other)
    except (OSError, NotImplementedError):
        return  # The platform does not allow links here.
    routing_options.save(path, RoutingOptions(via_cost_mm=8.0))
    assert other.read_text(encoding="utf-8") == "bleibt"
    assert not path.is_symlink()
    assert routing_options.load(path).via_cost_mm == 8.0


def test_verworfener_lauf_nennt_ausgeschlossene_netze():
    """@relation(RK-043, scope=function)"""
    result = RouteSummary(nets=["A", "VCC"], end="cancelled", discarded=3, excluded=["VCC"])
    assert route_messages.route_summary(result) == (
        "Routen abgebrochen. Es wurde nichts verlegt, die Platine ist wie vor dem Routen. "
        "VCC gehört zu einer Netzklasse, die in den Einstellungen vom Routen ausgeschlossen ist."
    )


def test_winkel_je_netzklasse_und_netz():
    """@relation(RK-002, scope=function)"""
    options = RoutingOptions.from_json(
        {
            "angles": "any",
            "class_angles": {"HS": "90", "Alt": "45", "Kaputt": "30"},
            "net_angles": {"CLK": "45", "X": ["any"]},
        }
    )
    assert (options.angles, options.class_angles, options.net_angles) == (
        "any",
        {"HS": "90", "Alt": "45"},
        {"CLK": "45"},
    )
    core = options.to_core(["F.Cu"], ["Default", "HS"])
    assert (core["angles"], core["class_angles"], core["net_angles"]) == ("any", {"HS": "90"}, {"CLK": "45"})
    assert RoutingOptions.from_json({"angles": "30"}).angles == "45"
    assert RoutingOptions.from_json(options.to_json()) == options


def test_kostenfaktor_fuer_fremde_kupferflaechen(tmp_path):
    """@relation(RK-033, scope=function)"""
    # RK-033: default, per net of the zone and per zone, as factor or obstacle.
    options = RoutingOptions(zone_cost=3.0, zone_net_costs={"GND": "obstacle"}, zone_costs={"z-1": 1.0, "z-2": 12.5})
    assert options.to_core()["zones"] == {
        "cost": 3.0,
        "nets": {"GND": "obstacle"},
        "areas": {"z-1": 1.0, "z-2": 12.5},
    }
    path = tmp_path / "demo.diggerrouter.json"
    routing_options.save(path, options)
    assert routing_options.load(path) == options

    # What does not fit is dropped or brought within the limits.
    loaded = RoutingOptions.from_json(
        {
            "zone_cost": "Hindernis",
            "zone_net_costs": {"GND": 0.2, "VCC": 500, "X": None, "Y": True},
            "zone_costs": {"z-1": "obstacle", "z-2": float("nan"), "z-3": [1]},
        }
    )
    assert loaded.zone_cost == 1.0
    assert loaded.zone_net_costs == {"GND": 1.0, "VCC": 100.0}
    assert loaded.zone_costs == {"z-1": "obstacle"}
    assert RoutingOptions.from_json({"zone_cost": "obstacle"}).zone_cost == "obstacle"


def test_hinweis_zum_kostenfaktor_der_flaechen():
    """@relation(RK-033, scope=function)"""
    assert "wie überall" in option_hints.zone_cost_hint(1.0)
    assert "zählt wie 2,5 mm" in option_hints.zone_cost_hint(2.5)
    assert "kein Via" in option_hints.zone_cost_hint("obstacle")



def test_eingriffstiefe_fuer_den_kern():
    """@relation(RTE-030, RTE-033, RK-054, RK-055, scope=function)"""
    assert RoutingOptions().level == "shove"
    options = RoutingOptions(level="none", shove_depth=5, fixed_classes=["Power", "Alt"])
    core = options.to_core(["F.Cu"], ["Default", "Power"])
    assert (core["level"], core["shove_depth"], core["fixed_classes"]) == ("none", 5, ["Power"])
    assert RoutingOptions.from_json(options.to_json()) == options


def test_eingriffstiefe_aus_kaputter_datei():
    """@relation(RTE-051, RTE-033, scope=function)"""
    options = RoutingOptions.from_json({"level": "ripup", "shove_depth": 99, "fixed_classes": ["A", 3]})
    assert (options.level, options.shove_depth, options.fixed_classes) == ("shove", 9, ["A"])
    assert RoutingOptions.from_json({"shove_depth": 0}).shove_depth == 1
    for value, _ in routing_options.LEVELS:
        assert option_hints.level_hint(value)


def test_ohne_projekt_gelten_die_vorgaben_des_plugins():
    """@relation(RTE-033, scope=function)"""
    # RTE-033: also without stored settings the level is "shove".
    model = {"layers": [{"name": "F.Cu"}], "classes": [{"name": "Default"}]}
    assert actions.core_options(object(), model) == RoutingOptions().to_core(["F.Cu"], ["Default"])


def test_stufe_aufloesen():
    """@relation(RTE-030, scope=function)"""
    # RTE-030: three levels.
    assert [value for value, _ in routing_options.LEVELS] == ["none", "shove", "dissolve"]
    options = RoutingOptions.from_json({"level": "dissolve"})
    assert options.to_core()["level"] == "dissolve"


def test_schleifen_ueber_kupferflaechen_je_netzklasse():
    """@relation(RK-036, scope=function)"""
    options = RoutingOptions(loop_classes=["Power", "Alt"])
    assert options.to_core(["F.Cu"], ["Default", "Power"])["loop_classes"] == ["Power"]
    assert RoutingOptions.from_json({"loop_classes": ["Power", 3]}).loop_classes == ["Power"]
    assert RoutingOptions().loop_classes == []


def test_routen_nimmt_fertige_netze_mit_schleifen_mit():
    """@relation(RK-036, scope=function)"""
    model = {"nets": [{"name": "GND", "class": "Power"}, {"name": "A", "class": None}], "zones": [{"net": "GND"}]}
    status = [
        {"name": "GND", "state": "routed", "endpoints": 3, "min_length": 5},
        {"name": "A", "state": "unrouted", "endpoints": 2, "min_length": 1},
    ]
    asked = []

    def solve(model, todo, options):
        asked.extend(todo)
        return {"tracks": [], "vias": [], "nets": [], "end": "complete"}

    # The names come as an iterator: it is run through only once.
    actions.route(
        object(),
        iter(["GND", "A"]),
        read=lambda board: model,
        status=lambda model: status,
        solve=solve,
        options=lambda board, model: {"loop_classes": ["Power"]},
    )
    assert asked == ["A", "GND"]
    # Without the setting the finished net is left out.
    asked.clear()
    actions.route(
        object(),
        ["GND", "A"],
        read=lambda board: model,
        status=lambda model: status,
        solve=solve,
        options=lambda board, model: {"loop_classes": []},
    )
    assert asked == ["A"]
