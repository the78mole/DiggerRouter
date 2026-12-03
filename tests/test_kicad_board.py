"""Tests für das Auslesen der Platine und den Aufruf des Kerns.

Die Tests brauchen kein KiCad. Objekte der IPC-API sind durch einfache
Platzhalter ersetzt. Der Abgleich mit einer laufenden KiCad-Instanz steht in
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
    r = MM
    points = kicad_board.flatten_arc([-r, 0], [0, r], [r, 0])
    assert points[0] == [-r, 0] and points[-1] == [r, 0]
    assert all(y >= 0 for _, y in points)
    assert all(abs(math.hypot(x, y) - r) < 2 for x, y in points)
    # Die Sehnen weichen höchstens um den erlaubten Fehler vom Bogen ab.
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        assert r - math.hypot((x0 + x1) / 2, (y0 + y1) / 2) <= kicad_board.ARC_ERROR_NM + 1
    reverse = kicad_board.flatten_arc([r, 0], [0, r], [-r, 0])
    assert all(y >= 0 for _, y in reverse)


def test_drei_punkte_auf_einer_geraden_sind_kein_bogen():
    assert kicad_board.flatten_arc([0, 0], [5, 0], [10, 0]) == [[0, 0], [10, 0]]


def test_polygon_mit_bogen_und_loch():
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
    assert kicad_board.polygon_to_model(SimpleNamespace(outline=polyline(node(0, 0)), holes=[])) is None


def test_netze_je_routing_stand():
    nets = [{"state": "routed"}, {"state": "routed"}, {"state": "partial"}, {"state": "single"}]
    assert kicad_board.summarize(nets) == {"single": 1, "unrouted": 0, "partial": 1, "routed": 2}


def built_core() -> Path | None:
    """Der mit ``cargo build`` gebaute Kern, falls vorhanden."""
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
            pytest.fail("Routing-Kern ist nicht gebaut, im Workflow muss er vorhanden sein")
        pytest.skip("Routing-Kern ist nicht gebaut (cargo build)")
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
    with pytest.raises(core.CoreError) as error:
        core.run_core("tanzen", path=core_path)
    assert error.value.code == "unknown_command"
    with pytest.raises(core.CoreError) as error:
        core.board_status({"layers": [], "tracks": [
            {"id": "t", "net": "N", "layer": "F.Cu", "start": [0, 0], "end": [1, 0], "width": 1}
        ]}, path=core_path)
    assert error.value.code == "invalid_board"


def test_schema_von_plugin_und_kern_stimmt_ueberein():
    model = (ROOT / "core" / "src" / "model.rs").read_text(encoding="utf-8")
    assert f"pub const SCHEMA: u32 = {core.SCHEMA};" in model
    assert kicad_board.SCHEMA == core.SCHEMA
