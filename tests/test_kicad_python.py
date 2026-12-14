"""Tests, die das echte kicad-python brauchen.

Sie prüfen, was das Plugin an die IPC-API von KiCad übergibt und von ihr
erwartet: die Objekte für neue Leiterbahnen und Vias, die Namen der Lagen und
die Zahlenwerte der API. Ein laufendes KiCad brauchen sie nicht.

Ohne kicad-python werden sie übersprungen. Im Workflow dürfen sie nicht still
ausfallen: Dort ist ``DIGGERROUTER_REQUIRE_KIPY`` gesetzt.
"""

from __future__ import annotations

import os
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

if os.environ.get("DIGGERROUTER_REQUIRE_KIPY"):
    import kipy
else:
    kipy = pytest.importorskip("kipy")

from kipy.board_types import BoardLayer, Net, Track, Via, ViaType  # noqa: E402

from diggerrouter import actions, kicad_backend, kicad_board  # noqa: E402


class Board:
    """Platzhalter für ``kipy.board.Board``: Netze und eingeschaltete Lagen."""

    def __init__(self, nets=("A", "B"), layers=(BoardLayer.BL_F_Cu, BoardLayer.BL_B_Cu)):
        self.nets = []
        for name in nets:
            net = Net()
            net.name = name
            self.nets.append(net)
        self.layers = list(layers)

    def get_nets(self):
        return list(self.nets)

    def get_enabled_layers(self):
        # KiCad nennt auch Lagen ohne Kupfer, und nicht in der Reihenfolge des Aufbaus.
        return [BoardLayer.BL_F_SilkS, *reversed(self.layers), BoardLayer.BL_Edge_Cuts]


FOUR_LAYERS = (BoardLayer.BL_F_Cu, BoardLayer.BL_In1_Cu, BoardLayer.BL_In2_Cu, BoardLayer.BL_B_Cu)


def xy(vector):
    return (vector.x, vector.y)


def test_leiterbahnen_des_kerns_als_objekte_der_api():
    """@relation(ARCH-001, RTE-001, scope=function)"""
    result = {
        "tracks": [
            {"net": "A", "layer": "F.Cu", "width": 250_000,
             "start": [1_000_000, 2_000_000], "end": [3_000_000, 2_000_000]},
            {"net": "B", "layer": "B.Cu", "start": [-5, 7], "end": [-5, 900_001], "width": 800_001},
        ],
        "vias": [],
    }
    first, second = actions.build_items(Board(), result)
    assert isinstance(first, Track) and isinstance(second, Track)
    assert (xy(first.start), xy(first.end)) == ((1_000_000, 2_000_000), (3_000_000, 2_000_000))
    assert (first.width, first.layer, first.net.name) == (250_000, BoardLayer.BL_F_Cu, "A")
    assert (xy(second.start), xy(second.end)) == ((-5, 7), (-5, 900_001))
    assert (second.width, second.layer, second.net.name) == (800_001, BoardLayer.BL_B_Cu, "B")
    # Neue Elemente sind nicht gesperrt.
    assert not first.locked and not second.locked


def test_vias_des_kerns_als_objekte_der_api():
    """@relation(ARCH-001, RK-020, scope=function)"""
    via = {"net": "B", "position": [4_000_000, -1_000_000], "diameter": 600_000, "drill": 300_000}
    result = {
        "tracks": [{"net": "A", "layer": "In1.Cu", "start": [0, 0], "end": [1, 1], "width": 250_000}],
        "vias": [
            {**via, "kind": "through", "layers": ["F.Cu", "B.Cu"]},
            {**via, "kind": "blind", "layers": ["In1.Cu", "In2.Cu"], "net": "A"},
            {**via, "kind": "micro", "layers": ["F.Cu", "In1.Cu"], "diameter": 300_000, "drill": 100_000},
            # Ein älterer Kern nennt den Typ nicht: durchgehend.
            via,
        ],
    }
    track, through, blind, micro, plain = actions.build_items(Board(layers=FOUR_LAYERS), result)
    # Erst die Leiterbahnen, dann die Vias.
    assert isinstance(track, Track) and track.layer == BoardLayer.BL_In1_Cu
    assert all(isinstance(item, Via) for item in (through, blind, micro, plain))

    def layers(item):
        drill = item.padstack.drill
        return (drill.start_layer, drill.end_layer)

    assert through.type == ViaType.VT_THROUGH and plain.type == ViaType.VT_THROUGH
    assert layers(through) == layers(plain) == (BoardLayer.BL_F_Cu, BoardLayer.BL_B_Cu)
    assert xy(through.position) == (4_000_000, -1_000_000)
    assert (through.diameter, through.drill_diameter) == (600_000, 300_000)
    assert through.net.name == "B"
    # RK-020: Typ und Lagen der anderen Vias kommen in KiCad an.
    assert blind.type == ViaType.VT_BLIND_BURIED
    assert layers(blind) == (BoardLayer.BL_In1_Cu, BoardLayer.BL_In2_Cu)
    assert blind.net.name == "A"
    assert micro.type == ViaType.VT_MICRO
    assert layers(micro) == (BoardLayer.BL_F_Cu, BoardLayer.BL_In1_Cu)
    assert (micro.diameter, micro.drill_diameter) == (300_000, 100_000)


def test_ergebnis_ohne_kupfer_und_unbekanntes_netz():
    """@relation(ARCH-001, scope=function)"""
    assert actions.build_items(Board(), {"tracks": [], "vias": []}) == []
    unknown = {"net": "fehlt", "layer": "F.Cu", "start": [0, 0], "end": [1, 1], "width": 250_000}
    with pytest.raises(KeyError):
        actions.build_items(Board(), {"tracks": [unknown], "vias": []})
    inner = {**unknown, "net": "A", "layer": "In1.Cu"}
    # Die Lage gibt es auf dieser Platine nicht.
    with pytest.raises(KeyError):
        actions.build_items(Board(), {"tracks": [inner], "vias": []})


def test_neues_kupfer_liest_das_plugin_wieder_wie_der_kern_es_nannte():
    """Was ``build_items`` anlegt, versteht ``read_board`` beim nächsten Lauf.

    @relation(ARCH-001, RK-020, scope=function)
    """
    via = {"net": "A", "position": [4_000_000, -1_000_000], "diameter": 600_000, "drill": 300_000}
    result = {
        "tracks": [{"net": "A", "layer": "In2.Cu", "start": [0, 0], "end": [2_000_000, 0], "width": 250_000}],
        "vias": [
            {**via, "kind": "through", "layers": ["F.Cu", "B.Cu"]},
            {**via, "kind": "blind", "layers": ["In1.Cu", "B.Cu"]},
        ],
    }
    board = Board(layers=FOUR_LAYERS)
    items = actions.build_items(board, result)
    names = dict(kicad_board.copper_layers(board))
    track = items[0]
    assert {
        "net": track.net.name, "layer": names[track.layer], "start": list(xy(track.start)),
        "end": list(xy(track.end)), "width": track.width,
    } == result["tracks"][0]
    for item, model in zip(items[1:], result["vias"]):
        drill = item.padstack.drill
        assert [names[drill.start_layer], names[drill.end_layer]] == model["layers"]
        assert (list(xy(item.position)), item.diameter, item.drill_diameter, item.net.name) == (
            model["position"], model["diameter"], model["drill"], model["net"],
        )


def test_alle_32_kupferlagen_in_der_reihenfolge_der_platine():
    """@relation(RK-092, scope=function)"""
    # RK-092: F.Cu, In1.Cu bis In30.Cu, B.Cu.
    from kipy.util.board_layer import is_copper_layer

    class AllLayers:
        def get_enabled_layers(self):
            # KiCad nennt die Lagen nicht in der Reihenfolge des Aufbaus.
            return sorted(BoardLayer.values(), reverse=True)

    names = [name for _, name in kicad_board.copper_layers(AllLayers())]
    assert names == ["F.Cu", *(f"In{i}.Cu" for i in range(1, 31)), "B.Cu"]
    assert all(is_copper_layer(layer) for layer, _ in kicad_board.copper_layers(AllLayers()))


def test_werte_der_anschlussart_stimmen_mit_der_ipc_api():
    """@relation(RK-035, scope=function)"""
    from kipy.proto.board import board_types_pb2 as types

    names = {"ZCS_NONE": "none", "ZCS_THERMAL": "thermal", "ZCS_FULL": "solid", "ZCS_PTH_THERMAL": "thermal"}
    assert {getattr(types, name): value for name, value in names.items()} == kicad_board.ZONE_CONNECTIONS


def test_fehlerklassen_von_kicad_python():
    """@relation(ARCH-001, scope=function)"""
    from kipy import errors
    from kipy.proto.common import ApiStatusCode

    api_error, connection_error, busy = kicad_backend._kipy_errors()
    assert api_error is errors.ApiError and connection_error is errors.ConnectionError
    assert issubclass(api_error, Exception) and issubclass(connection_error, Exception)
    assert set(busy) == {ApiStatusCode.AS_BUSY, ApiStatusCode.AS_NOT_READY, ApiStatusCode.AS_TIMEOUT}
    assert len(set(busy)) == 3
    # So meldet kicad-python den Code: Das Backend erkennt ihn daran.
    assert errors.ApiError("beschäftigt", code=ApiStatusCode.AS_BUSY).code in busy
