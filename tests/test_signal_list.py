"""Tests für die Logik der Signalliste, das Auflösen und den Zugriff auf KiCad.

Die Tests brauchen weder wxPython noch KiCad.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

from diggerrouter import actions, kicad_backend, kicad_theme, signal_list  # noqa: E402
from diggerrouter.signal_list import Row  # noqa: E402


def row(name, connected=0, endpoints=2, state="unrouted", **kwargs):
    return Row(name, endpoints, connected, state, kwargs.pop("min_length", 0), kwargs.pop("routed_length", 0), **kwargs)


class FakeBoard:
    """Platzhalter für ``kipy.board.Board`` mit Leiterbahnen, Vias und Commits."""

    def __init__(self, tracks=(), vias=()):
        self.tracks = list(tracks)
        self.vias = list(vias)
        self.log = []
        self.fail_remove = False
        self.fail_push = False

    @staticmethod
    def item(net, locked=False):
        return SimpleNamespace(net=SimpleNamespace(name=net), locked=locked)

    def get_tracks(self):
        return list(self.tracks)

    def get_vias(self):
        return list(self.vias)

    def begin_commit(self):
        self.log.append("begin")
        return "commit"

    def remove_items(self, items):
        if self.fail_remove:
            raise RuntimeError("kaputt")
        self.log.append(("remove", len(items)))
        self.tracks = [t for t in self.tracks if all(t is not i for i in items)]
        self.vias = [v for v in self.vias if all(v is not i for i in items)]

    def push_commit(self, commit, message):
        if self.fail_push:
            raise RuntimeError("kaputt")
        self.log.append(("push", commit, message))

    def drop_commit(self, commit):
        self.log.append(("drop", commit))


def sample_board():
    item = FakeBoard.item
    return FakeBoard(
        tracks=[item("GND"), item("GND", locked=True), item("VCC"), item("D1")],
        vias=[item("GND"), item("VCC", locked=True)],
    )


# -- Zeilen ---------------------------------------------------------------


def test_zeilen_aus_der_antwort_des_kerns():
    rows = signal_list.rows_from_status(
        [
            {
                "name": "GND",
                "endpoints": 3,
                "connected": 2,
                "state": "partial",
                "min_length": 5_000_000,
                "routed_length": 2_500_000,
                "tracks": 4,
                "vias": 1,
                "locked": 1,
            }
        ]
    )
    assert rows == [Row("GND", 3, 2, "partial", 5_000_000, 2_500_000, 4, 1, 1)]
    assert rows[0].progress_label == "2/3"
    assert rows[0].fraction == pytest.approx(2 / 3)
    assert rows[0].can_route and rows[0].can_dissolve


def test_netz_ohne_leiterbahnen_laesst_sich_nicht_aufloesen():
    assert not row("A").can_dissolve
    assert row("A", vias=1).can_dissolve
    assert not row("A", connected=2, state="routed").can_route


def test_namen_sortieren_natuerlich():
    names = ["D10", "D2", "d1", "/CPU/A12", "/CPU/A2", "GND"]
    assert sorted(names, key=signal_list.name_key) == ["/CPU/A2", "/CPU/A12", "d1", "D2", "D10", "GND"]


def test_vollstaendigkeit_sortiert_einzelne_ans_ende():
    rows = [
        row("fertig", 2, 2, "routed"),
        row("einzeln", 1, 1, "single"),
        row("halb", 2, 4, "partial"),
        row("b"),
        row("a"),
    ]
    ordered = sorted(rows, key=signal_list.completeness_key)
    assert [r.name for r in ordered] == ["a", "b", "halb", "fertig", "einzeln"]


def test_suche_ignoriert_gross_und_klein():
    assert signal_list.matches(row("/CPU/Data3"), " data ")
    assert signal_list.matches(row("GND"), "")
    assert not signal_list.matches(row("GND"), "vcc")


def test_laengen_mit_komma():
    assert signal_list.format_length(12_345_678) == "12,35"
    assert signal_list.format_length(0) == "0,00"


def test_ueberblick():
    rows = [row("a"), row("b", 2, 2, "routed"), row("c", 1, 1, "single")]
    assert signal_list.summary(rows) == "3 Netze: 1 vollständig, 0 teilweise, 1 nicht geroutet, 1 mit nur einem Endpunkt"


def test_rueckfrage_nur_bei_gesperrten_elementen():
    assert signal_list.locked_question([row("a", tracks=2)]) is None
    one = signal_list.locked_question([row("GND", tracks=2, locked=1)])
    assert "GND" in one and "eine gesperrte" in one
    many = signal_list.locked_question([row(f"N{i}", tracks=2, locked=2) for i in range(7)])
    assert "14 gesperrte" in many and "2 weitere" in many


# -- Auflösen ---------------------------------------------------------------


def test_aufloesen_sammelt_auch_gesperrte_elemente():
    routing = actions.collect_routing(sample_board(), ["GND", "VCC"])
    assert routing.per_net == {"GND": 3, "VCC": 2}
    assert routing.locked_per_net == {"GND": 1, "VCC": 1}
    assert routing.locked == 2


def test_aufloesen_ist_ein_undo_schritt():
    board = sample_board()
    result = actions.dissolve(board, actions.collect_routing(board, ["GND"]))
    assert (result.removed, result.locked, result.nets) == (3, 1, ["GND"])
    assert board.log == ["begin", ("remove", 3), ("push", "commit", "DiggerRouter: GND auflösen")]
    assert [t.net.name for t in board.tracks] == ["VCC", "D1"]


def test_aufloesen_ohne_elemente_legt_keinen_undo_schritt_an():
    board = sample_board()
    result = actions.dissolve(board, actions.collect_routing(board, ["unbekannt"]))
    assert result.removed == 0
    assert board.log == []


def test_fehler_beim_loeschen_verwirft_den_commit():
    board = sample_board()
    board.fail_remove = True
    with pytest.raises(RuntimeError):
        actions.dissolve(board, actions.collect_routing(board, ["GND"]))
    assert board.log == ["begin", ("drop", "commit")]


def test_fehler_beim_abschluss_verwirft_den_commit():
    board = sample_board()
    board.fail_push = True
    with pytest.raises(RuntimeError):
        actions.dissolve(board, actions.collect_routing(board, ["GND"]))
    assert board.log == ["begin", ("remove", 3), ("drop", "commit")]


def test_text_des_undo_schritts():
    assert actions.commit_message("auflösen", ["A", "B"]) == "DiggerRouter: 2 Netze auflösen"


# -- Zugriff auf KiCad ------------------------------------------------------


def backend_for(board):
    kicad = SimpleNamespace(get_board=lambda: board)
    return kicad_backend.KiCadBackend(connect=lambda: kicad)


def test_backend_fragt_vor_gesperrten_elementen_nach():
    board = sample_board()
    backend = backend_for(board)
    assert backend.dissolve(["GND"], allow_locked=0) == 1
    assert board.log == []
    result = backend.dissolve(["GND"], allow_locked=1)
    assert result.removed == 3


def test_backend_loest_ohne_rueckfrage_auf_wenn_nichts_gesperrt_ist():
    board = sample_board()
    assert backend_for(board).dissolve(["D1"], allow_locked=0).removed == 1


class FakeApiError(Exception):
    def __init__(self, message, code=0):
        super().__init__(message)
        self.code = code


class FakeConnectionError(Exception):
    pass


BUSY = 7


@pytest.fixture
def kipy_errors(monkeypatch):
    """Platzhalter für die Fehlerklassen von kicad-python."""
    monkeypatch.setattr(kicad_backend, "_kipy_errors", lambda: (FakeApiError, FakeConnectionError, (BUSY,)))


def test_backend_meldet_fehlende_verbindung_und_verbindet_neu(kipy_errors):
    attempts = []

    def connect():
        attempts.append(1)
        if len(attempts) == 1:
            raise FakeConnectionError("weg")
        return SimpleNamespace(get_board=sample_board)

    backend = kicad_backend.KiCadBackend(connect=connect)
    with pytest.raises(kicad_backend.BackendUnavailable):
        backend.dissolve(["D1"], 0)
    assert backend.dissolve(["D1"], 0).removed == 1


def test_backend_unterscheidet_beschaeftigt_und_keine_platine(kipy_errors):
    def failing(error):
        def get_board():
            raise error

        return kicad_backend.KiCadBackend(connect=lambda: SimpleNamespace(get_board=get_board))

    with pytest.raises(kicad_backend.BackendBusy):
        failing(FakeApiError("busy", code=BUSY)).dissolve(["A"], 0)
    with pytest.raises(kicad_backend.BackendNoBoard):
        failing(FakeApiError("Expected to be able to retrieve at least one board")).dissolve(["A"], 0)
    with pytest.raises(FakeApiError):
        failing(FakeApiError("anderes")).dissolve(["A"], 0)


def test_fehlerklassen_von_kicad_python():
    pytest.importorskip("kipy")
    api_error, connection_error, busy = kicad_backend._kipy_errors()
    assert issubclass(api_error, Exception) and issubclass(connection_error, Exception)
    assert len(busy) == 3


def test_backend_merkt_sich_die_platine():
    board = sample_board()
    board.name = "a.kicad_pcb"
    backend = backend_for(board)
    backend.dissolve(["unbekannt"], 0)
    assert backend.board_name == "a.kicad_pcb"


# -- Farbschema ---------------------------------------------------------------


def test_farben_lesen():
    assert kicad_theme.parse_color("rgb(200, 52, 52)") == (200, 52, 52)
    assert kicad_theme.parse_color("rgba(0, 16, 35, 1.000)") == (0, 16, 35)
    assert kicad_theme.parse_color("unsinn") is None
    assert kicad_theme.parse_color(None) is None


def test_farbschema_des_nutzers(tmp_path):
    (tmp_path / "colors").mkdir()
    (tmp_path / "pcbnew.json").write_text(json.dumps({"appearance": {"color_theme": "mein"}}))
    (tmp_path / "colors" / "mein.json").write_text(
        json.dumps({"board": {"background": "rgb(250, 250, 250)", "copper": {"f": "rgb(10, 20, 30)"}}})
    )
    theme = kicad_theme.load_theme(tmp_path)
    assert theme.background == (250, 250, 250)
    assert theme.copper_front == (10, 20, 30)
    assert theme.copper_back == kicad_theme.Theme().copper_back
    assert theme.text == (0, 0, 0)


def test_farbschema_fehlt_oder_ist_kaputt(tmp_path):
    assert kicad_theme.load_theme(None) == kicad_theme.Theme()
    (tmp_path / "pcbnew.json").write_text("{kaputt")
    assert kicad_theme.load_theme(tmp_path) == kicad_theme.Theme()


def test_einstellungsverzeichnis_aus_pluginpfad():
    path = kicad_theme.config_dir_from_settings_path("/home/x/.config/kicad/10.0/plugins/com.example")
    assert path == Path("/home/x/.config/kicad/10.0")
    assert kicad_theme.config_dir_from_settings_path("/irgendwo/anders") is None
    assert kicad_theme.config_dir_from_settings_path(None) is None


def test_namen_wie_kicad_sie_anzeigt():
    assert signal_list.display_name("/VPP{slash}MCLR") == "/VPP/MCLR"
    assert signal_list.display_name("GND") == "GND"
    assert signal_list.matches(row("/VPP{slash}MCLR"), "vpp/m")


# -- Sichtbare Zeilen ---------------------------------------------------------


def table_with(*rows):
    table = signal_list.NetTable()
    table.set_rows(rows)
    return table


def sample_rows():
    return [
        row("GND", 3, 3, "routed", tracks=4, min_length=3, routed_length=9),
        row("D10", 0, 2, "unrouted", min_length=2),
        row("D2", 1, 2, "partial", tracks=1, min_length=5, routed_length=1),
        row("NC1", 1, 1, "single", min_length=0),
    ]


def test_tabelle_sortiert_nach_name_und_dreht_um():
    table = table_with(*sample_rows())
    assert table.visible_names() == ["D2", "D10", "GND", "NC1"]
    assert table.sort_by(signal_list.SORT_NAME)
    assert (table.ascending, table.visible_names()) == (False, ["NC1", "GND", "D10", "D2"])


def test_tabelle_haelt_einzelne_netze_in_beiden_richtungen_am_ende():
    table = table_with(*sample_rows())
    table.sort_by(signal_list.SORT_PROGRESS)
    assert table.visible_names() == ["D10", "D2", "GND", "NC1"]
    table.sort_by(signal_list.SORT_PROGRESS)
    assert table.visible_names() == ["GND", "D2", "D10", "NC1"]


def test_tabelle_sortiert_nach_laengen_und_haekchen():
    table = table_with(*sample_rows())
    table.sort_by(signal_list.SORT_MIN_LENGTH)
    assert table.visible_names() == ["NC1", "D10", "GND", "D2"]
    table.sort_by(signal_list.SORT_ROUTED_LENGTH, ascending=False)
    assert table.visible_names()[:2] == ["GND", "D2"]
    table.sort_by(signal_list.SORT_CHECK)
    table.set_checked(["GND"], True)
    assert table.visible_names() == ["GND", "D2", "D10", "NC1"]


def test_tabelle_filtert_und_meldet_aenderungen():
    table = table_with(*sample_rows())
    assert table.set_search("d1")
    assert table.visible_names() == ["D10"]
    assert not table.set_search("D1 ")
    assert len(table.rows()) == 4


def test_haekchen_bleiben_am_netz():
    table = table_with(*sample_rows())
    table.set_checked(["GND", "gibt es nicht"], True)
    assert table.checked_names() == ["GND"] and table.is_checked("GND")
    table.set_rows(sample_rows()[:2])
    assert [r.name for r in table.checked_rows()] == ["GND"]
    table.set_rows(sample_rows()[1:])
    assert table.checked_names() == []
    table.set_checked(["D2", "D10"], True)
    table.clear_checked()
    assert table.checked_names() == []


# -- wxPython vorhanden? ------------------------------------------------------


def test_hinweis_wenn_wxpython_fehlt(monkeypatch, capsys):
    from diggerrouter import wx_check

    monkeypatch.setitem(sys.modules, "wx", None)
    monkeypatch.setitem(sys.modules, "tkinter", None)
    problem = wx_check.wx_problem()
    assert problem and "wx" in problem
    assert wx_check.wx_summary().startswith("fehlt")
    monkeypatch.setattr(sys, "platform", "linux")
    wx_check.explain_missing_wx(problem)
    text = capsys.readouterr().err
    assert "python3-wxgtk4.0" in text and "Recreate Plugin Environment" in text and sys.executable in text
    monkeypatch.setattr(sys, "platform", "win32")
    assert "apt install" not in wx_check.missing_wx_text(problem)
