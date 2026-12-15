"""Tests for reading the board and calling the core.

The tests need no KiCad. Objects of the IPC API are replaced by simple
placeholders. The comparison with a running KiCad instance is in
``tools/compare_connectivity.py``.
"""

from __future__ import annotations

import math
import os
import shutil
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

from diggerrouter import core, kicad_board  # noqa: E402

MM = 1_000_000


def point(x, y):
    return SimpleNamespace(x=x, y=y)


def node(x, y):
    return SimpleNamespace(has_arc=False, point=point(x, y))


def arc_node(start, mid, end):
    return SimpleNamespace(
        has_arc=True, arc=SimpleNamespace(start=point(*start), mid=point(*mid), end=point(*end))
    )


def polyline(*nodes):
    return SimpleNamespace(nodes=list(nodes))


def test_bogen_laeuft_ueber_den_mittleren_punkt():
    """@relation(ARCH-019, scope=function)"""
    r = MM
    points = kicad_board.flatten_arc([-r, 0], [0, r], [r, 0])
    assert points[0] == [-r, 0] and points[-1] == [r, 0]
    assert all(y >= 0 for _, y in points)
    assert all(abs(math.hypot(x, y) - r) < 2 for x, y in points)
    # The chords deviate from the arc by at most the allowed error.
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        assert r - math.hypot((x0 + x1) / 2, (y0 + y1) / 2) <= kicad_board.ARC_ERROR_NM + 1
    reverse = kicad_board.flatten_arc([r, 0], [0, r], [-r, 0])
    assert all(y >= 0 for _, y in reverse)


def test_drei_punkte_auf_einer_geraden_sind_kein_bogen():
    """@relation(ARCH-019, scope=function)"""
    assert kicad_board.flatten_arc([0, 0], [5, 0], [10, 0]) == [[0, 0], [10, 0]]


def test_polygon_mit_bogen_und_loch():
    """@relation(ARCH-019, scope=function)"""
    outline = polyline(
        node(0, 0), node(10 * MM, 0), arc_node((10 * MM, 0), (11 * MM, MM), (10 * MM, 2 * MM)),
        node(0, 2 * MM), node(0, 0),
    )
    hole = polyline(node(MM, MM / 2), node(2 * MM, MM / 2), node(2 * MM, MM))
    model = kicad_board.polygon_to_model(SimpleNamespace(outline=outline, holes=[hole, polyline()]))
    assert model["outline"][0] == [0, 0]
    assert model["outline"][-1] == [0, 2 * MM], "der wiederholte Startpunkt entfällt"
    assert max(x for x, _ in model["outline"]) == 11 * MM
    assert len(model["outline"]) > 6, "der Bogen besteht aus mehreren Sehnen"
    assert model["holes"] == [[[MM, MM // 2], [2 * MM, MM // 2], [2 * MM, MM]]]


def test_polygon_ohne_flaeche_entfaellt():
    """@relation(ARCH-019, scope=function)"""
    assert kicad_board.polygon_to_model(SimpleNamespace(outline=polyline(node(0, 0)), holes=[])) is None


def test_netze_je_routing_stand():
    """@relation(PCB-007, scope=function)"""
    nets = [{"state": "routed"}, {"state": "routed"}, {"state": "partial"}, {"state": "single"}]
    assert kicad_board.summarize(nets) == {"single": 1, "unrouted": 0, "partial": 1, "routed": 2}


def built_core() -> Path | None:
    """The core built with ``cargo build``, if available."""
    override = os.environ.get(core.ENV_OVERRIDE)
    if override and Path(override).is_file():
        return Path(override)
    name = core.executable_name()
    for profile in ("debug", "release"):
        path = ROOT / "target" / profile / name
        if path.is_file():
            return path
    found = shutil.which("digger-core")
    return Path(found) if found else None


@pytest.fixture
def core_path():
    path = built_core()
    if path is None:
        if os.environ.get("CI"):
            pytest.fail("the routing core is not built, in the workflow it has to be available")
        pytest.skip("the routing core is not built (cargo build)")
    return path


def square_pad(pad_id: str, x: int) -> dict:
    half = MM // 2
    return {
        "id": pad_id, "net": "N", "component": "R1", "number": pad_id, "position": [x, 0],
        "shapes": [{"layer": "F.Cu", "polygons": [
            {"outline": [[x - half, -half], [x + half, -half], [x + half, half], [x - half, half]]}
        ]}],
    }


def test_kern_berechnet_den_routing_stand(core_path):
    """@relation(ARCH-014, RTE-013, scope=function)"""
    board = {
        "layers": [{"name": "F.Cu"}, {"name": "B.Cu"}],
        "pads": [square_pad("a", 0), square_pad("b", 10 * MM), square_pad("c", 20 * MM)],
        "tracks": [
            {"id": "t", "net": "N", "layer": "F.Cu", "start": [0, 0], "end": [10 * MM, 0], "width": MM // 4}
        ],
    }
    (net,) = core.board_status(board, detail=True, path=core_path)
    assert (net["connected"], net["endpoints"], net["state"]) == (2, 3, "partial")
    assert net["min_length"] == 20 * MM and net["routed_length"] == 10 * MM
    assert net["islands"] == [["a", "b"], ["c"]]


def test_fehler_des_kerns_wird_zur_ausnahme(core_path):
    """@relation(UR-011, scope=function)"""
    with pytest.raises(core.CoreError) as error:
        core.run_core("tanzen", path=core_path)
    assert error.value.code == "unknown_command"
    with pytest.raises(core.CoreError) as error:
        core.board_status({"layers": [], "tracks": [
            {"id": "t", "net": "N", "layer": "F.Cu", "start": [0, 0], "end": [1, 0], "width": 1}
        ]}, path=core_path)
    assert error.value.code == "invalid_board"


def test_vorgaben_der_platine_aus_der_projektdatei():
    """@relation(RTE-005, scope=function)"""
    project = {"board": {"design_settings": {"rules": {
        "min_clearance": 0.15, "min_copper_edge_clearance": 0.3, "min_hole_to_hole": "kaputt", "min_via_diameter": -1,
    }}}}
    rules = kicad_board.rules_from_project(project)
    assert rules["min_clearance"] == 150_000
    assert rules["min_copper_edge_clearance"] == 300_000
    # Missing and unusable values fall back to the defaults of KiCad.
    assert rules["min_hole_to_hole"] == kicad_board.DEFAULT_RULES["min_hole_to_hole"]
    assert rules["min_via_diameter"] == kicad_board.DEFAULT_RULES["min_via_diameter"]
    assert kicad_board.rules_from_project(None) == kicad_board.DEFAULT_RULES
    assert kicad_board.rules_from_project({"board": None}) == kicad_board.DEFAULT_RULES


def board_with_project(directory, classes=()):
    project = SimpleNamespace(path=str(directory), name="demo", get_net_classes=lambda: list(classes))
    return SimpleNamespace(get_project=lambda: project)


def test_vorgaben_aus_der_datei_des_projekts(tmp_path):
    """@relation(RTE-005, scope=function)"""
    board = board_with_project(tmp_path)
    # Without a project file the defaults of KiCad apply.
    assert kicad_board.read_rules(board) == kicad_board.DEFAULT_RULES
    (tmp_path / "demo.kicad_pro").write_text('{"board": {"design_settings": {"rules": {"min_clearance": 0.3}}}}')
    assert kicad_board.read_rules(board)["min_clearance"] == 300_000


def test_kaputte_projektdatei_ist_ein_fehler(tmp_path):
    """@relation(UR-011, scope=function)"""
    # Otherwise the plugin would route with weaker constraints than set.
    (tmp_path / "demo.kicad_pro").write_text("{kaputt")
    with pytest.raises(kicad_board.ProjectFileError):
        kicad_board.read_rules(board_with_project(tmp_path))


def test_netzklassen_des_projekts():
    """@relation(RTE-005, scope=function)"""
    default = SimpleNamespace(name="Default")
    assert kicad_board.project_classes(board_with_project(".", [default])) == [default]
    broken = SimpleNamespace(get_project=lambda: (_ for _ in ()).throw(RuntimeError("alt")))
    assert kicad_board.project_classes(broken) == []


def test_vorgaben_der_netzklasse():
    """@relation(RTE-005, scope=function)"""
    netclass = SimpleNamespace(name="Power", clearance=200_000, track_width=500_000, via_diameter=None, via_drill=0)
    assert kicad_board.netclass_to_model(netclass) == {
        "name": "Power", "clearance": 200_000, "track_width": 500_000, "via_diameter": None, "via_drill": None,
        "microvia_diameter": None, "microvia_drill": None,
    }
    # RK-020: dimensions of the microvia.
    netclass.microvia_diameter, netclass.microvia_drill = 300_000, 100_000
    model = kicad_board.netclass_to_model(netclass)
    assert (model["microvia_diameter"], model["microvia_drill"]) == (300_000, 100_000)


def test_erlaubte_via_typen_aus_der_projektdatei():
    """@relation(RK-020, scope=function)"""
    rules = kicad_board.rules_from_project(None)
    assert (rules["allow_blind_buried_vias"], rules["allow_microvias"]) == (False, False)
    project = {"board": {"design_settings": {"rules": {
        "allow_blind_buried_vias": True, "allow_microvias": "ja", "min_microvia_diameter": 0.2,
    }}}}
    rules = kicad_board.rules_from_project(project)
    assert rules["allow_blind_buried_vias"] is True
    # What is not a boolean allows nothing.
    assert rules["allow_microvias"] is False
    assert rules["min_microvia_diameter"] == 200_000
    # The dimensions of the microvias are only in the project file.
    project = {"net_settings": {"classes": [
        {"name": "Default", "microvia_diameter": 0.3, "microvia_drill": 0.1},
        {"name": "Power", "microvia_diameter": 0, "microvia_drill": "x"},
        {"microvia_diameter": 0.3},
    ]}}
    assert kicad_board.microvias_from_project(project) == {
        "Default": {"microvia_diameter": 300_000, "microvia_drill": 100_000},
    }
    assert kicad_board.microvias_from_project(None) == {}


def test_text_auf_kupfer_wird_zum_hindernis():
    """@relation(ARCH-019, scope=function)"""
    def text(name, layer):
        return SimpleNamespace(id=SimpleNamespace(value=name), layer=layer, locked=False)

    class Board:
        def get_text(self):
            return [text("oben", 3), text("druck", 37), text("ohne", 3)]

        def get_item_bounding_box(self, items):
            box = SimpleNamespace(pos=point(MM, 2 * MM), size=point(4 * MM, MM))
            if isinstance(items, list):
                return [box]  # KiCad leaves out entries without a rectangle
            return box if items.id.value == "oben" else None

    (model,) = kicad_board.text_models(Board(), {3: "F.Cu"})
    assert (model["id"], model["net"], model["layer"]) == ("oben", "", "F.Cu")
    assert model["polygons"][0]["outline"] == [[MM, 2 * MM], [5 * MM, 2 * MM], [5 * MM, 3 * MM], [MM, 3 * MM]]


def test_kern_versteht_die_einstellungen_der_kupferflaechen(core_path):
    """@relation(RK-033, scope=function)"""
    # RK-033: the names of the fields of the plugin match those of the core.
    from diggerrouter.routing_options import RoutingOptions

    def square(x, half):
        return {"outline": [[x - half, -half], [x + half, -half], [x + half, half], [x - half, half]]}

    def pad(ref, x):
        return {
            "id": ref, "net": "A", "component": ref, "number": "1", "position": [x, 0],
            "shapes": [{"layer": "F.Cu", "polygons": [square(x, MM // 2)]}],
        }

    board = {
        "layers": [{"name": "F.Cu"}],
        "classes": [{"name": "Default", "clearance": 200_000, "track_width": 300_000}],
        "nets": [{"name": "A", "class": "Default"}, {"name": "B", "class": "Default"}],
        "pads": [pad("R1", 0), pad("R2", 10 * MM)],
        "zones": [{"id": "z1", "net": "B", "fills": [{"layer": "F.Cu", "polygons": [square(5 * MM, MM)]}]}],
    }

    def crossed(**settings):
        result = core.route(board, ["A"], options=RoutingOptions(**settings).to_core(), path=core_path)
        assert result["nets"][0]["complete"] is True
        return result["crossed_zones"]

    assert crossed() == ["B"]
    assert crossed(zone_cost="obstacle") == []
    assert crossed(zone_net_costs={"B": 20.0}) == []
    # The value at the zone takes precedence over net and default.
    assert crossed(zone_cost="obstacle", zone_net_costs={"B": 20.0}, zone_costs={"z1": 1.0}) == ["B"]


def test_kern_routet_ein_netz(core_path):
    """@relation(ARCH-014, RTE-001, scope=function)"""
    def pad(ref, x):
        return {
            "id": ref, "net": "A", "component": ref, "number": "1", "position": [x, 0],
            "shapes": [{"layer": "F.Cu", "polygons": [{"outline": [
                [x - MM // 2, -MM // 2], [x + MM // 2, -MM // 2], [x + MM // 2, MM // 2], [x - MM // 2, MM // 2]
            ]}]}],
        }

    board = {
        "layers": [{"name": "F.Cu"}],
        "classes": [{"name": "Default", "clearance": 200_000, "track_width": 300_000}],
        "nets": [{"name": "A", "class": "Default"}],
        "pads": [pad("R1", 0), pad("R2", 10 * MM)],
    }
    result = core.route(board, ["A"], path=core_path)
    assert (result["end"], result["passes"]) == ("complete", 1)
    assert result["nets"] == [
        {"name": "A", "found": True, "complete": True, "search_limit": False, "tracks": 1, "vias": 0, "open": [],
             "excluded": False}
    ]
    assert result["tracks"] == [
        {"net": "A", "layer": "F.Cu", "start": [0, 0], "end": [10 * MM, 0], "width": 300_000}
    ]


def many_nets(count: int) -> dict:
    """Per net two pads at a distance of 4 mm, the nets in a grid."""
    pads, nets = [], []
    for i in range(count):
        x, y = (i % 20) * 8 * MM, (i // 20) * 3 * MM
        name = f"N{i:03}"
        nets.append({"name": name, "class": "Default"})
        for pin, px in (("1", x), ("2", x + 4 * MM)):
            pads.append({
                "id": f"R{i}.{pin}", "net": name, "component": f"R{i}", "number": pin, "position": [px, y],
                "shapes": [{"layer": "F.Cu", "polygons": [{"outline": [
                    [px - MM // 2, y - MM // 2], [px + MM // 2, y - MM // 2],
                    [px + MM // 2, y + MM // 2], [px - MM // 2, y + MM // 2],
                ]}]}],
            })
    return {
        "layers": [{"name": "F.Cu"}],
        "classes": [{"name": "Default", "clearance": 200_000, "track_width": 300_000}],
        "nets": nets,
        "pads": pads,
    }


def test_kern_meldet_seinen_stand(core_path):
    """@relation(SIG-006, scope=function)"""
    board = many_nets(3)
    events = []
    result = core.route(board, ["N002", "N000", "N001"], on_progress=events.append, path=core_path)
    assert [(e["event"], e["net"], e["index"], e["count"]) for e in events] == [
        ("progress", "N000", 1, 3), ("progress", "N001", 2, 3), ("progress", "N002", 3, 3)
    ]
    assert (result["end"], result["passes"], result["active"]) == ("complete", 1, None)
    assert len(result["tracks"]) == 3


def test_kern_bricht_auf_zuruf_ab(core_path):
    """@relation(RTE-041, scope=function)"""
    import threading

    board = many_nets(600)
    names = [net["name"] for net in board["nets"]]
    cancel = threading.Event()
    events = []

    def on_progress(event):
        events.append(event)
        if event["index"] == 5:
            cancel.set()

    result = core.route(board, names, on_progress=on_progress, cancel=cancel, path=core_path)
    assert result["end"] == "cancelled"
    done = [net for net in result["nets"] if net["complete"]]
    # What was laid up to the cancellation comes back (RTE-041).
    assert 4 <= len(done) < len(names)
    assert len(result["tracks"]) == len(done)


def test_kern_haelt_das_zeitlimit_ein(core_path):
    """@relation(RK-070, scope=function)"""
    result = core.route(many_nets(3), ["N000"], options={"time_limit_ms": 0}, path=core_path)
    assert result["end"] == "time_limit" and result["tracks"] == []


def test_fehler_des_kerns_beim_routen(core_path):
    """@relation(UR-011, scope=function)"""
    with pytest.raises(core.CoreError) as error:
        core.route({"layers": [{"name": "F.Cu"}], "pads": [{"id": "x", "net": "A", "position": [0, 0],
                    "shapes": [{"layer": "fehlt", "polygons": []}]}], "nets": [{"name": "A"}]}, ["A"], path=core_path)
    assert error.value.code == "invalid_board"


def test_allgemeiner_aufruf_ueberspringt_die_meldungen(core_path):
    """@relation(ARCH-014, scope=function)"""
    result = core.run_core("route", {"board": many_nets(3), "nets": ["N000", "N001"]}, path=core_path)
    assert result["end"] == "complete" and len(result["tracks"]) == 2


def test_zeitlimit_in_sekunden(core_path):
    """@relation(RK-070, scope=function)"""
    assert core.route(many_nets(3), ["N000"], timeout=0, path=core_path)["end"] == "time_limit"


@pytest.mark.skipif(os.name == "nt", reason="braucht ein Shell-Skript als Kern")
def test_aelterer_kern_wird_abgelehnt(tmp_path):
    """@relation(ARCH-016, scope=function)"""
    # A core before this level would wait for the end of the input.
    old = tmp_path / "digger-core"
    old.write_text('#!/bin/sh\necho \'{"name":"digger-core","version":"0.0.0"}\'\n', encoding="utf-8")
    old.chmod(0o755)
    with pytest.raises(core.CoreError) as error:
        core.route(many_nets(1), ["N000"], path=old)
    assert error.value.code == "incompatible_core"


def test_kern_nennt_den_stand_des_ablaufs(core_path):
    """@relation(ARCH-016, scope=function)"""
    assert core.core_version(core_path)["protocol"] == core.STREAM_PROTOCOL
    protocol = (ROOT / "core" / "src" / "protocol.rs").read_text(encoding="utf-8")
    assert f"pub const PROTOCOL: u32 = {core.STREAM_PROTOCOL};" in protocol


def test_schema_von_plugin_und_kern_stimmt_ueberein():
    """@relation(ARCH-016, scope=function)"""
    model = (ROOT / "core" / "src" / "model.rs").read_text(encoding="utf-8")
    assert f"pub const SCHEMA: u32 = {core.SCHEMA};" in model
    assert kicad_board.SCHEMA == core.SCHEMA


def rule_area(tracks, vias, layers=("F.Cu", "Edge.Cuts")):
    settings = SimpleNamespace(keepout_tracks=tracks, keepout_vias=vias)
    outline = polyline(node(0, 0), node(10, 0), node(10, 10), node(0, 10))
    return SimpleNamespace(
        id=SimpleNamespace(value="k1"),
        proto=SimpleNamespace(rule_area_settings=settings),
        layers=list(layers),
        outline=SimpleNamespace(outline=outline, holes=[]),
    )


def test_sperrflaeche_nennt_was_sie_verbietet():
    """@relation(RK-030, scope=function)"""
    # RK-030: only copper layers, separated by tracks and vias.
    names = {"F.Cu": "F.Cu", "B.Cu": "B.Cu"}
    model = kicad_board.keepout_to_model(rule_area(True, False), names)
    assert model["layers"] == ["F.Cu"]
    assert (model["tracks"], model["vias"]) == (True, False)
    assert model["polygons"][0]["outline"] == [[0, 0], [10, 0], [10, 10], [0, 10]]


def test_sperrflaeche_ohne_verbot_fuer_kupfer_entfaellt():
    """@relation(RK-030, scope=function)"""
    names = {"F.Cu": "F.Cu"}
    assert kicad_board.keepout_to_model(rule_area(False, False), names) is None
    assert kicad_board.keepout_to_model(rule_area(True, True, layers=("F.SilkS",)), names) is None


def test_alle_32_kupferlagen_in_der_reihenfolge_der_platine():
    """@relation(RK-092, scope=function)"""
    # RK-092: F.Cu, In1.Cu to In30.Cu, B.Cu.
    pytest.importorskip("kipy")
    from kipy.board_types import BoardLayer
    from kipy.util.board_layer import is_copper_layer

    class Board:
        def get_enabled_layers(self):
            # KiCad does not name the layers in the order of the stackup.
            return sorted(BoardLayer.values(), reverse=True)

    names = [name for _, name in kicad_board.copper_layers(Board())]
    assert names == ["F.Cu", *(f"In{i}.Cu" for i in range(1, 31)), "B.Cu"]
    assert all(is_copper_layer(layer) for layer, _ in kicad_board.copper_layers(Board()))


def test_anschlussart_an_kupferflaechen():
    """@relation(RK-035, scope=function)"""

    def style(value):
        return kicad_board.zone_connection(SimpleNamespace(zone_connection=value))

    # The numbers are the values of ZoneConnectionStyle of the IPC API.
    assert style(2) == "none"
    assert style(3) == "thermal"
    assert style(5) == "thermal"
    assert style(4) == "solid"
    # Unknown and inherited: at the pad the value of the zone applies.
    assert style(0) is None and style(1) is None
    assert kicad_board.zone_connection(None) is None


def test_werte_der_anschlussart_stimmen_mit_der_ipc_api():
    """@relation(RK-035, scope=function)"""
    types = pytest.importorskip("kipy.proto.board.board_types_pb2")
    names = {"ZCS_NONE": "none", "ZCS_THERMAL": "thermal", "ZCS_FULL": "solid", "ZCS_PTH_THERMAL": "thermal"}
    assert {getattr(types, name): value for name, value in names.items()} == kicad_board.ZONE_CONNECTIONS


def test_fertige_netze_mit_schleifen_ueber_flaechen():
    """@relation(RK-036, scope=function)"""
    from diggerrouter import actions

    model = {
        "nets": [
            {"name": "GND", "class": "Power"},
            {"name": "VCC", "class": "Power"},
            {"name": "+5V", "class": "Power"},
            {"name": "SIG", "class": "Default"},
        ],
        "zones": [{"net": "GND"}, {"net": "+5V"}, {"net": "SIG"}],
    }
    status = [
        {"name": "GND", "state": "routed", "endpoints": 4},
        {"name": "VCC", "state": "routed", "endpoints": 3},
        {"name": "+5V", "state": "partial", "endpoints": 3},
        {"name": "SIG", "state": "routed", "endpoints": 2},
    ]
    options = {"loop_classes": ["Power"]}
    # Only finished nets of the class with a copper zone of their own: the
    # unfinished ones get their turn anyway.
    assert actions.loop_nets(model, status, None, options) == ["GND"]
    assert actions.loop_nets(model, status, ["VCC", "SIG"], options) == []
    assert actions.loop_nets(model, status, None, {"loop_classes": []}) == []
    assert actions.loop_nets(model, status, None, None) == []
    # A net without a value belongs to the class "Default".
    plain = {"nets": [{"name": "GND", "class": None}], "zones": [{"net": "GND"}]}
    assert actions.loop_nets(plain, status, None, {"loop_classes": ["Default"]}) == ["GND"]
    # The names may come as an iterator.
    assert actions.loop_nets(model, status, iter(["GND"]), options) == ["GND"]


def test_eigener_abstand_von_pad_und_bauteil():
    """@relation(RK-074, scope=function)"""
    assert kicad_board.pad_clearance(SimpleNamespace(copper_clearance_override=None), None) is None
    assert kicad_board.pad_clearance(SimpleNamespace(copper_clearance_override=None), 250_000) == 250_000
    # The value at the pad takes precedence over that at the component, also
    # with 0.
    assert kicad_board.pad_clearance(SimpleNamespace(copper_clearance_override=100_000), 250_000) == 100_000
    assert kicad_board.pad_clearance(SimpleNamespace(copper_clearance_override=0), 250_000) == 0
    # Older versions of the IPC API do not know the value.
    assert kicad_board.pad_clearance(SimpleNamespace(), None) is None
