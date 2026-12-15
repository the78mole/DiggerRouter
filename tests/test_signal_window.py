"""Tests für das Fenster der Signalliste.

Sie brauchen wxPython und einen Bildschirm (im Workflow ``xvfb-run``). Für
Linux gibt es wxPython nicht auf PyPI, die Tests laufen dort mit dem Python
und dem wxPython der Distribution.
"""

from __future__ import annotations

import os
import sys
import threading
import time
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

if os.environ.get("DIGGERROUTER_REQUIRE_WX"):
    # Im Workflow dürfen die Tests des Fensters nicht still ausfallen.
    import wx
    import wx.dataview
else:
    wx = pytest.importorskip("wx")
    if sys.platform.startswith("linux") and not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        pytest.skip("kein Bildschirm", allow_module_level=True)

from diggerrouter import actions, i18n, signal_window  # noqa: E402
from diggerrouter.actions import Cancelled, DissolveResult, RouteResult  # noqa: E402
from diggerrouter.kicad_backend import BackendBusy, BackendNoBoard, BackendUnavailable  # noqa: E402
from diggerrouter.signal_list import SORT_NAME, SORT_PROGRESS  # noqa: E402
from diggerrouter.signal_window import (  # noqa: E402
    CHECK,
    DISSOLVE,
    MIN_LENGTH,
    NAME,
    PROGRESS,
    ROUTE,
    ROUTED_LENGTH,
    Settings,
    SignalListWindow,
)


def net(name, connected, endpoints, state, tracks=0, locked=0):
    return {
        "name": name,
        "endpoints": endpoints,
        "connected": connected,
        "state": state,
        "min_length": 1_000_000 * endpoints,
        "routed_length": 500_000 * tracks,
        "tracks": tracks,
        "vias": 0,
        "locked": locked,
        "pads": [["U1", "7"], ["R10", "1"], ["U1", "3"]][:endpoints],
        "layers": [{"name": "F.Cu", "length": 500_000 * tracks}] if tracks else [],
    }


NETS = [
    net("GND", 3, 3, "routed", tracks=4),
    net("D10", 0, 2, "unrouted"),
    net("D2", 1, 2, "partial", tracks=1, locked=1),
    net("NC1", 1, 1, "single"),
]


class FakeBackend:
    def __init__(self, nets=NETS):
        self.nets = [dict(n) for n in nets]
        self.calls = []
        self.routed = []
        self.route_boards = []
        self.blocked = set()
        self.crossed = []
        self.error = None
        self.board_name = "a.kicad_pcb"
        #: Gesetzt, wartet ``route`` nach der ersten Meldung auf den Abbruch.
        self.wait_for_cancel = False
        self.started = threading.Event()
        self.asked = []

    def status(self):
        if self.error:
            raise self.error
        return [dict(n) for n in self.nets]

    def route(self, nets, board_name=None, *, progress=None, cancel=None, decide=None, unlock=None):
        self.routed.append(list(nets))
        self.route_boards.append(board_name)
        if progress is not None:
            progress({"pass": 1, "net": nets[0], "index": 1, "count": len(nets), "complete": 0, "total": len(nets)})
        if self.wait_for_cancel:
            self.started.set()
            assert cancel.wait(5.0), "kein Abbruch"
            state = Cancelled(tracks=3, vias=0, nets=2, active=nets[0], active_items=2)
            self.asked.append(state)
            choice = decide(state)
            kept = {actions.KEEP: 3, actions.DROP_ACTIVE: 1, actions.RESTORE: 0}[choice]
            return RouteResult(nets=list(nets), tracks=kept, end="cancelled", discarded=3 - kept,
                               incomplete=[{"name": nets[0], "open": []}])
        incomplete = []
        for n in self.nets:
            if n["name"] in nets:
                if n["name"] in self.blocked:
                    incomplete.append({"name": n["name"], "open": [
                        {"from": {"pad": "a", "component": "R1", "pin": "1"},
                         "to": {"pad": "b", "component": "R2", "pin": "2"}}]})
                else:
                    n.update(tracks=n["tracks"] + 2, connected=n["endpoints"], state="routed")
        tracks = 2 * (len(nets) - len(incomplete))
        return RouteResult(nets=list(nets), tracks=tracks, vias=0, incomplete=incomplete, crossed_zones=self.crossed)

    def dissolve(self, nets, allow_locked):
        self.calls.append((list(nets), allow_locked))
        locked = sum(n["locked"] for n in self.nets if n["name"] in nets)
        if locked > allow_locked:
            return locked
        removed = 0
        for n in self.nets:
            if n["name"] in nets:
                removed += n["tracks"]
                n.update(tracks=0, locked=0, routed_length=0, connected=0, state="unrouted")
        return DissolveResult(removed=removed, locked=locked, nets=sorted(nets))


@pytest.fixture(scope="module")
def app():
    app = wx.App(False)
    yield app
    app.Destroy()


def pump(app):
    app.ProcessPendingEvents()
    loop = wx.GUIEventLoop()
    active = wx.EventLoopActivator(loop)
    while loop.Pending():
        loop.Dispatch()
    loop.ProcessIdle()
    del active
    app.ProcessPendingEvents()


def wait_for(app, condition, timeout=5.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        pump(app)
        if condition():
            return
        time.sleep(0.01)
    raise AssertionError("Bedingung nicht erfüllt")


def close(app, window):
    if window:
        window.Close()
        pump(app)


@pytest.fixture
def window(app, monkeypatch):
    backend = FakeBackend()
    win = SignalListWindow(backend)
    win.backend = backend
    monkeypatch.setattr(win, "_show_error", lambda title, message: None)
    monkeypatch.setattr(win, "_show_info", lambda title, message: None)
    wait_for(app, lambda: len(win.table.visible) == len(NETS))
    yield win
    close(app, win)


def names(win):
    return win.table.visible_names()


def test_liste_zeigt_die_netze(app, window):
    """@relation(SIG-010, scope=function)"""
    model = window.model
    assert model.GetCount() == 4
    assert names(window) == ["D2", "D10", "GND", "NC1"]
    assert model.GetValueByRow(0, NAME).GetText() == "D2"
    assert model.GetValueByRow(0, PROGRESS) == "1/2/0"
    assert model.GetValueByRow(3, PROGRESS) == "1/1/1"
    assert model.GetValueByRow(2, signal_window.MIN_LENGTH) == "3,00"
    assert model.GetValueByRow(2, signal_window.ROUTED_LENGTH) == "2,00"
    assert "4 Netze" in window.status.GetLabel()


def test_knoepfe_je_zeile(app, window):
    """@relation(SIG-021, scope=function)"""
    model = window.model
    # "routen" nur, wo Verbindungen fehlen (SIG-021).
    assert [model.GetValueByRow(i, ROUTE) for i in range(4)] == ["1", "1", "0", "0"]
    # "auflösen" nur, wo es Leiterbahnen gibt.
    assert [model.GetValueByRow(i, DISSOLVE) for i in range(4)] == ["1", "0", "1", "0"]


def test_routen_aktualisiert_die_liste(app, window):
    """@relation(SIG-035, SIG-004, scope=function)"""
    window.check(["GND", "D10", "D2"], True)
    assert window.route_checked.IsEnabled()
    window.route(window.table.checked_names())
    assert not window.route_checked.IsEnabled(), "während der Aktion gesperrt"
    wait_for(app, lambda: "geroutet" in window.message.GetLabel())
    # Fertige Netze gehen nicht an den Kern.
    assert sorted(window.backend.routed[0]) == ["D10", "D2"]
    assert "2 Netze geroutet: 4 Leiterbahnen" in window.message.GetLabel()
    wait_for(app, lambda: not any(row.can_route for row in window.table.rows()))
    assert not window.route_checked.IsEnabled()
    assert [window.model.GetValueByRow(i, ROUTE) for i in range(4)] == ["0"] * 4


def test_routen_einer_zeile(app, window):
    """@relation(SIG-021, scope=function)"""
    window._on_row_route(1)
    wait_for(app, lambda: window.backend.routed == [["D10"]])
    # Die Netze gelten für die Platine, die die Liste zeigt.
    assert window.backend.route_boards == ["a.kicad_pcb"]
    wait_for(app, lambda: "D10 geroutet" in window.message.GetLabel())


def test_hinweis_auf_kupferflaechen_steht_in_der_meldung(app, window, monkeypatch):
    """@relation(RK-033, scope=function)"""
    shown = []
    monkeypatch.setattr(window, "_show_info", lambda title, message: shown.append(message))
    window.backend.crossed = ["GND"]
    window.route(["D10"])
    wait_for(app, lambda: "D10 geroutet" in window.message.GetLabel())
    assert "Kupferfläche von GND" in window.last_message
    assert shown == [], "kein Dialog, solange alles verbunden ist"


def test_unvollstaendiges_netz_wird_gemeldet(app, window, monkeypatch):
    """@relation(RTE-006, scope=function)"""
    shown = []
    monkeypatch.setattr(window, "_show_info", lambda title, message: shown.append(message))
    window.backend.blocked = {"D10"}
    window.route(["D10"])
    wait_for(app, lambda: len(shown) == 1)
    assert "D10 ist unvollständig geblieben" in window.message.GetLabel()
    assert "D10: R1.1 – R2.2" in shown[0]
    assert window.model.GetValueByRow(1, ROUTE) == "1"


def test_fehler_beim_routen_wird_gemeldet(app, window, monkeypatch):
    """@relation(UR-011, scope=function)"""
    shown = []
    monkeypatch.setattr(window, "_show_error", lambda title, message: shown.append((title, message)))
    monkeypatch.setattr(window.backend, "route", lambda nets, board, **kw: (_ for _ in ()).throw(RuntimeError("kaputt")))
    window.route(["D10"])
    wait_for(app, lambda: shown == [("Routen fehlgeschlagen", "kaputt")])
    assert window.model.GetValueByRow(1, ROUTE) == "1"


def start_routing(app, window, names=("D10", "D2")):
    window.backend.wait_for_cancel = True
    window.route(list(names))
    wait_for(app, lambda: window.backend.started.is_set() and window.model.active == names[0])


def test_laufendes_routen_zeigt_das_netz(app, window):
    """@relation(SIG-006, scope=function)"""
    # SIG-006: Das Fenster zeigt, welches Netz gerade geroutet wird.
    assert not window.cancel_button.IsShown()
    start_routing(app, window)
    assert window.message.GetLabel() == "Route D10 (0 von 2 Netzen fertig) …"
    assert window.model.GetValueByRow(1, NAME).GetText() == "▶ D10"
    assert window.cancel_button.IsShown() and window.cancel_button.IsEnabled()
    # Die Liste bleibt bedienbar, Aktionen sind gesperrt.
    window.search.SetValue("gnd")
    pump(app)
    assert names(window) == ["GND"]
    window.search.SetValue("")
    assert window.model.GetValueByRow(2, ROUTE) == "0"
    monkeypatch_answer(window, actions.KEEP)
    window.cancel_routing()
    wait_for(app, lambda: "abgebrochen" in window.message.GetLabel())
    assert window.model.GetValueByRow(1, NAME).GetText() == "D10"
    assert not window.cancel_button.IsShown()


def monkeypatch_answer(window, choice, asked=None):
    def ask(state):
        if asked is not None:
            asked.append(state)
        return choice

    window._ask_cancel = ask


@pytest.mark.parametrize(
    ("choice", "expected"),
    [
        (actions.KEEP, "3 Leiterbahnen verlegt."),
        (actions.DROP_ACTIVE, "1 Leiterbahn verlegt. 2 Elemente verworfen."),
        (actions.RESTORE, "Es wurde nichts verlegt, die Platine ist wie vor dem Routen."),
    ],
)
def test_abbruch_fragt_was_bleiben_soll(app, window, monkeypatch, choice, expected):
    """@relation(RTE-041, RTE-042, scope=function)"""
    shown = []
    monkeypatch.setattr(window, "_show_info", lambda title, message: shown.append(message))
    asked = []
    monkeypatch_answer(window, choice, asked)
    start_routing(app, window)
    window.cancel_routing()
    assert window.message.GetLabel() == "Breche das Routen ab …"
    assert not window.cancel_button.IsEnabled()
    wait_for(app, lambda: window.message.GetLabel().startswith("Routen abgebrochen."))
    assert asked == window.backend.asked and asked[0].active == "D10"
    assert expected in window.message.GetLabel()
    assert shown == [], "nach einem Abbruch kein Dialog mit offenen Verbindungen"
    assert window.route_checked.IsEnabled() or not window.table.checked_names()


def test_schliessen_bricht_das_routen_ab(app, monkeypatch):
    """@relation(RTE-041, scope=function)"""
    backend = FakeBackend()
    win = SignalListWindow(backend)
    wait_for(app, lambda: len(win.table.visible) == len(NETS))
    backend.wait_for_cancel = True
    asked = []
    monkeypatch_answer(win, actions.RESTORE, asked)
    win.route(["D10"])
    wait_for(app, lambda: backend.started.is_set())
    win.Close()
    assert win._cancel.is_set() and not win._closing, "erst die Rückfrage, dann schließen"
    wait_for(app, lambda: len(asked) == 1 and not win)


def test_haekchen_ueber_die_liste(app, window):
    """@relation(SIG-012, scope=function)"""
    assert window.model.SetValueByRow(True, 0, CHECK)
    assert window.table.checked_names() == ["D2"]
    assert window.model.GetValueByRow(0, CHECK) is True
    assert window.dissolve_checked.IsEnabled() and window.select_none.IsEnabled()
    assert not window.model.SetValueByRow(True, 0, NAME)


def test_sortieren_und_filtern(app, window):
    """@relation(SIG-030, SIG-032, scope=function)"""
    window.sort_by(SORT_PROGRESS)
    assert names(window) == ["D10", "D2", "GND", "NC1"]
    window.sort_by(SORT_PROGRESS)
    assert names(window) == ["GND", "D2", "D10", "NC1"]
    assert window._columns[PROGRESS].GetTitle().endswith("▼")
    window.sort_by(SORT_NAME, ascending=False)
    assert names(window) == ["NC1", "GND", "D10", "D2"]
    window.search.SetValue("d")
    wait_for(app, lambda: names(window) == ["GND", "D10", "D2"])
    window.search.SetValue("d1")
    wait_for(app, lambda: names(window) == ["D10"])
    assert window.model.GetCount() == 1


def test_alle_auswaehlen_nimmt_nur_sichtbare(app, window):
    """@relation(SIG-033, scope=function)"""
    window.search.SetValue("D")
    wait_for(app, lambda: len(names(window)) == 3)
    window.check(window.table.visible_names(), True)
    assert sorted(window.table.checked_names()) == ["D10", "D2", "GND"]
    window.search.SetValue("D1")
    wait_for(app, lambda: len(names(window)) == 1)
    window.check(window.table.checked_names(), False)
    assert window.table.checked_names() == []
    assert not window.dissolve_checked.IsEnabled()


def test_aufloesen_aktualisiert_die_liste(app, window):
    """@relation(SIG-036, SIG-004, scope=function)"""
    window.check(["GND"], True)
    assert window.dissolve_checked.IsEnabled()
    window.dissolve(window.table.checked_names())
    wait_for(app, lambda: "aufgelöst" in window.message.GetLabel())
    assert window.backend.calls == [(["GND"], 0)]
    assert "4 Elemente" in window.message.GetLabel()
    wait_for(app, lambda: not window.table.rows()[0].can_dissolve)
    assert not window.dissolve_checked.IsEnabled()


def test_gesperrte_elemente_erst_nach_rueckfrage(app, window, monkeypatch):
    """@relation(RTE-007, scope=function)"""
    answers = []
    monkeypatch.setattr(window, "_ask", lambda question: answers.append(question) or False)
    window.dissolve(["D2"])
    pump(app)
    assert window.backend.calls == []
    assert "D2" in answers[0]

    monkeypatch.setattr(window, "_ask", lambda question: True)
    window.dissolve(["D2"])
    wait_for(app, lambda: "aufgelöst" in window.message.GetLabel())
    assert window.backend.calls == [(["D2"], 1)]


def test_rueckfrage_wenn_sperre_seit_der_letzten_abfrage_dazukam(app, window, monkeypatch):
    """@relation(RTE-007, scope=function)"""
    for n in window.backend.nets:
        if n["name"] == "GND":
            n["locked"] = 2
    asked = []
    monkeypatch.setattr(window, "_ask", lambda question: asked.append(question) or True)
    window.dissolve(["GND"])
    wait_for(app, lambda: "aufgelöst" in window.message.GetLabel())
    assert window.backend.calls == [(["GND"], 0), (["GND"], 2)]
    assert "2 gesperrte Elemente" in asked[0]


def test_bestaetigung_gilt_nur_fuer_die_genannte_zahl(app, window, monkeypatch):
    """@relation(RTE-007, scope=function)"""
    asked = []

    def ask(question):
        asked.append(question)
        if len(asked) == 1:
            # Während der Rückfrage sperrt der Nutzer ein weiteres Element.
            for n in window.backend.nets:
                if n["name"] == "D2":
                    n["locked"] = 3
        return True

    monkeypatch.setattr(window, "_ask", ask)
    window.dissolve(["D2"])
    wait_for(app, lambda: "aufgelöst" in window.message.GetLabel())
    assert window.backend.calls == [(["D2"], 1), (["D2"], 3)]
    assert len(asked) == 2 and "3 gesperrte Elemente" in asked[1]


def test_fehler_beim_aufloesen_wird_gemeldet(app, window, monkeypatch):
    """@relation(UR-011, scope=function)"""
    shown = []
    monkeypatch.setattr(window, "_show_error", lambda title, message: shown.append(message))
    monkeypatch.setattr(window.backend, "dissolve", lambda nets, allow: (_ for _ in ()).throw(RuntimeError("kaputt")))
    window.dissolve(["GND"])
    wait_for(app, lambda: shown == ["kaputt"])
    assert "fehlgeschlagen" in window.message.GetLabel()
    assert window.model.GetValueByRow(2, DISSOLVE) == "1"


def test_andere_platine_loescht_die_haekchen(app, window):
    """@relation(SIG-012, scope=function)"""
    window.check(["GND"], True)
    window._worker.refresh()
    wait_for(app, lambda: window._timer.IsRunning())
    assert window.table.checked_names() == ["GND"]
    window.backend.board_name = "b.kicad_pcb"
    window._worker.refresh()
    wait_for(app, lambda: window.table.checked_names() == [])


def test_liste_bleibt_stehen_wenn_kicad_beschaeftigt_ist(app, window):
    """@relation(SIG-004, scope=function)"""
    window.backend.error = BackendBusy("busy")
    window._worker.refresh()
    wait_for(app, lambda: "beschäftigt" in window.status.GetLabel())
    assert "letzten bekannten Stand" in window.status.GetLabel()
    assert window.model.GetCount() == len(NETS)


def test_ohne_platine_bleibt_das_fenster_offen(app, window, monkeypatch):
    """@relation(SIG-002, scope=function)"""
    monkeypatch.setattr(signal_window, "GIVE_UP_AFTER_S", 0.0)
    window.Show()
    window.backend.error = BackendNoBoard("keine")
    window._worker.refresh()
    wait_for(app, lambda: "keine Platine" in window.status.GetLabel())
    assert window.model.GetCount() == 0 and window.IsShown()
    window.backend.error = None
    window._worker.refresh()
    wait_for(app, lambda: window.model.GetCount() == len(NETS))


def test_fenster_schliesst_wenn_kicad_weg_bleibt(app, monkeypatch):
    """@relation(ARCH-005, scope=function)"""
    monkeypatch.setattr(signal_window, "GIVE_UP_AFTER_S", 0.05)
    monkeypatch.setattr(signal_window, "MIN_POLL_MS", 20)
    backend = FakeBackend()
    backend.error = BackendUnavailable("weg")
    win = SignalListWindow(backend)
    win.Show()
    wait_for(app, lambda: not win)


def test_einstellungen_bleiben_erhalten(app, tmp_path):
    """@relation(SIG-008, scope=function)"""
    path = tmp_path / "unter" / "signalliste.json"
    win = SignalListWindow(FakeBackend(), settings=Settings(path))
    assert win.on_top.GetValue() and win.HasFlag(wx.STAY_ON_TOP)
    win.on_top.SetValue(False)
    win._apply_on_top(False)
    assert not win.HasFlag(wx.STAY_ON_TOP)
    win.SetSize(wx.Rect(40, 50, 700, 400))
    close(app, win)
    saved = Settings(path)
    assert saved.get("on_top") is False
    assert saved.get("geometry")[2:] == [700, 400]
    again = SignalListWindow(FakeBackend(), settings=saved)
    assert not again.on_top.GetValue() and not again.HasFlag(wx.STAY_ON_TOP)
    assert tuple(again.GetSize()) == (700, 400)
    close(app, again)


def test_kaputte_einstellungen_stoeren_nicht(app, tmp_path):
    """@relation(SIG-008, scope=function)"""
    path = tmp_path / "signalliste.json"
    path.write_text("{kaputt")
    assert Settings(path).get("on_top", True) is True


# -- Einstellungen ------------------------------------------------------


def test_fenster_einstellungen_zeigt_und_liefert_die_eingaben(app):
    """@relation(RK-056, RK-057, RK-091, RK-002, RK-022, RK-042, RK-036, RK-059, scope=function)"""
    from diggerrouter import routing_options
    from diggerrouter.routing_options import LayerOption, RoutingOptions
    from diggerrouter.settings_dialog import SettingsDialog

    before = RoutingOptions(
        layers={"In1.Cu": LayerOption("avoid", "vertical"), "In5.Cu": LayerOption("exclude")},
        via_cost_mm=8.0,
        via_cost_blind_mm=3.5,
        via_cost_micro_mm=2.0,
        priority_rip_cost_mm=250,
        level="dissolve",
        exclude_classes=["Alt", "Power"],
        priority_classes=["HS"],
        loose_classes=["Alt", "HS"],
        loop_classes=["Alt", "Power"],
        optimize_passes=2,
        max_passes=6,
        angles="any",
        class_angles={"HS": "90", "Alt": "45"},
        net_angles={"CLK": "45"},
    )
    dialog = SettingsDialog(None, before, ["F.Cu", "In1.Cu", "B.Cu"], ["Default", "HS", "Power"])
    try:
        assert dialog.usage["In1.Cu"].GetStringSelection() == "meiden"
        assert dialog.direction["In1.Cu"].GetStringSelection() == "senkrecht"
        assert dialog.usage["F.Cu"].GetStringSelection() == "normal"
        assert dialog.exclude["Power"].GetValue() and dialog.priority["HS"].GetValue()
        # RK-056: Straffen je Netzklasse, RK-057: Durchgänge der Nachoptimierung.
        assert not dialog.tighten["HS"].GetValue() and dialog.tighten["Default"].GetValue()
        assert dialog.optimize.GetValue() == 2
        # RK-091: Der Hinweis nennt die Wirkung des eingegebenen Werts.
        assert "Ein Via zählt wie 8 mm Leiterbahn." in dialog.via_hint.GetLabel().replace("\n", " ")
        # Ohne Änderung kommen dieselben Einstellungen zurück, auch die für
        # Lagen und Klassen, die diese Platine nicht kennt.
        assert dialog.options() == before
        # RK-036: Schleifen über Kupferflächen je Netzklasse.
        assert dialog.loops["Power"].GetValue() and not dialog.loops["HS"].GetValue()
        dialog.loops["HS"].SetValue(True)
        assert dialog.options().loop_classes == ["Alt", "HS", "Power"]
        dialog.show(before)
        # RK-022: Kosten je Via-Typ, RK-042: Kosten für das Auflösen mit Vorrang.
        assert dialog.via_cost_blind.GetValue() == 3.5 and dialog.via_cost_micro.GetValue() == 2.0
        assert dialog.priority_rip_cost.GetValue() == 250 and dialog.priority_rip_cost.IsEnabled()
        dialog.via_cost_micro.SetValue(1.5)
        dialog.priority_rip_cost.SetValue(400)
        assert dialog.options().via_cost_micro_mm == 1.5
        assert dialog.options().priority_rip_cost_mm == 400
        dialog.show(before)

        # RK-002: Vorgabe, Wahl je Netzklasse und der Hinweis auf Netze mit eigener Wahl.
        assert dialog.angles.GetStringSelection() == "beliebig"
        assert dialog.class_angles["HS"].GetStringSelection() == "nur 90°"
        assert dialog.class_angles["Power"].GetStringSelection() == "wie Vorgabe"
        assert "CLK (45°)" in dialog.net_angles.GetLabel()
        dialog.angles.SetStringSelection("nur 90°")
        dialog.class_angles["HS"].SetStringSelection("wie Vorgabe")
        dialog.class_angles["Power"].SetStringSelection("beliebig")
        changed = dialog.options()
        assert changed.angles == "90"
        assert changed.class_angles == {"Alt": "45", "Power": "any"}
        assert changed.net_angles == {"CLK": "45"}
        dialog.show(before)

        dialog.usage["F.Cu"].SetStringSelection("bevorzugen")
        dialog.direction["B.Cu"].SetStringSelection("waagrecht")
        dialog.usage["In1.Cu"].SetStringSelection("normal")
        dialog.direction["In1.Cu"].SetStringSelection("keine")
        dialog.vias_allowed.SetValue(False)
        dialog.exclude["HS"].SetValue(True)
        dialog.max_passes.SetValue(2)
        dialog.tighten["HS"].SetValue(True)
        dialog.tighten["Default"].SetValue(False)
        dialog.optimize.SetValue(0)
        assert dialog.fallbacks.GetValue() == routing_options.FALLBACK_RUNS_MAX
        dialog.fallbacks.SetValue(1)
        after = dialog.options()
        assert after.fallback_runs == 1
        assert after.loose_classes == ["Alt", "Default"]
        assert after.optimize_passes == 0
        assert after.layers == {
            "In5.Cu": LayerOption("exclude"),
            "F.Cu": LayerOption("prefer"),
            "B.Cu": LayerOption("normal", "horizontal"),
        }
        assert after.vias_allowed is False
        assert after.exclude_classes == ["Alt", "HS", "Power"]
        # Eine ausgeschlossene Klasse hat keinen Vorrang.
        assert after.priority_classes == []
        assert after.max_passes == 2

        # "Vorgaben" setzt auch zurück, was diese Platine nicht kennt.
        dialog.reset()
        assert dialog.options() == RoutingOptions()

        dialog.show(RoutingOptions(time_limit_min=0.1))
        assert dialog.options().time_limit_min == 0.1
    finally:
        dialog.Destroy()


def test_einstellungen_fuer_fremde_kupferflaechen(app):
    """@relation(RK-033, scope=function)"""
    # RK-033: Kostenfaktor als Vorgabe, je Netz und je Fläche, oder Hindernis.
    from diggerrouter.kicad_backend import ZoneInfo
    from diggerrouter.routing_options import RoutingOptions
    from diggerrouter.settings_dialog import SettingsDialog

    zones = [
        ZoneInfo("z-gnd-b", "GND", "", ["B.Cu"]),
        ZoneInfo("z-gnd-f", "GND", "Schirm", ["F.Cu", "In1.Cu"]),
        ZoneInfo("z-vcc", "VCC", "", ["In2.Cu"]),
    ]
    assert zones[1].label == "GND auf F.Cu, In1.Cu (Schirm)"
    before = RoutingOptions(
        zone_cost=3.0,
        zone_net_costs={"GND": "obstacle", "ALT": 7.0},
        zone_costs={"z-gnd-f": 1.5, "z-weg": "obstacle"},
    )
    dialog = SettingsDialog(None, before, ["F.Cu", "B.Cu"], ["Default"], zones)
    try:
        rows = dialog.zone_rows
        assert list(rows) == [("", ""), ("net", "GND"), ("zone", "z-gnd-b"), ("zone", "z-gnd-f"), ("net", "VCC"), ("zone", "z-vcc")]
        shown = {key: (mode.GetStringSelection(), factor.GetValue(), factor.IsEnabled()) for key, (mode, factor) in rows.items()}
        assert shown[("", "")] == ("Kostenfaktor", 3.0, True)
        assert shown[("net", "GND")] == ("Hindernis", 1.0, False)
        assert shown[("zone", "z-gnd-b")] == ("wie alle von GND", 1.0, False)
        assert shown[("zone", "z-gnd-f")] == ("Kostenfaktor", 1.5, True)
        assert shown[("net", "VCC")] == ("wie Vorgabe", 1.0, False)
        assert "zählt wie 3 mm" in dialog.zone_hint.GetLabel().replace("\n", " ")
        # Ohne Änderung kommt dasselbe zurück, auch für Flächen und Netze,
        # die diese Platine nicht kennt.
        assert dialog.options() == before

        mode, factor = rows[("", "")]
        mode.SetStringSelection("Hindernis")
        mode, factor = rows[("net", "GND")]
        mode.SetStringSelection("wie Vorgabe")
        mode, factor = rows[("zone", "z-vcc")]
        mode.SetStringSelection("Kostenfaktor")
        factor.SetValue(12.5)
        dialog._enable()
        dialog._show_hint()
        assert factor.IsEnabled() and not rows[("", "")][1].IsEnabled()
        assert "kein Via" in dialog.zone_hint.GetLabel().replace("\n", " ")
        after = dialog.options()
        assert after.zone_cost == "obstacle"
        assert after.zone_net_costs == {"ALT": 7.0}
        assert after.zone_costs == {"z-weg": "obstacle", "z-gnd-f": 1.5, "z-vcc": 12.5}

        dialog.reset()
        assert dialog.options() == RoutingOptions()
    finally:
        dialog.Destroy()

    # Ohne Kupferflächen bleibt nur die Vorgabe.
    dialog = SettingsDialog(None, RoutingOptions(), ["F.Cu"], ["Default"])
    try:
        assert list(dialog.zone_rows) == [("", "")]
    finally:
        dialog.Destroy()


def test_knopf_einstellungen_speichert_neben_dem_projekt(app, window, monkeypatch, tmp_path):
    """@relation(RTE-050, scope=function)"""
    from diggerrouter.kicad_backend import RoutingContext
    from diggerrouter.routing_options import LayerOption, RoutingOptions, load

    path = tmp_path / "demo.diggerrouter.json"
    context = RoutingContext(path, ["F.Cu", "B.Cu"], ["Default"], RoutingOptions())
    window.backend.routing_context = lambda: context
    window._has_settings = True
    window._update_buttons()
    assert window.settings_button.IsEnabled()
    shown = []

    def edit(context):
        shown.append(context)
        return RoutingOptions(layers={"B.Cu": LayerOption("avoid")})

    monkeypatch.setattr(window, "_edit_options", edit)
    window.open_settings()
    wait_for(app, lambda: bool(shown) and path.exists())
    assert load(path).layers == {"B.Cu": LayerOption("avoid")}
    assert "Einstellungen gespeichert in demo.diggerrouter.json" in window.last_message
    assert window.settings_button.IsEnabled()

    # Zeigt KiCad inzwischen eine andere Platine, öffnet sich nichts.
    failed = []
    monkeypatch.setattr(window, "_show_error", lambda title, message: failed.append(message))
    window.backend.board_name = "b.kicad_pcb"
    window.open_settings()
    wait_for(app, lambda: bool(failed))
    assert "andere Platine" in failed[0] and len(shown) == 1
    window.backend.board_name = "a.kicad_pcb"

    # "Abbrechen" ändert die Datei nicht.
    monkeypatch.setattr(window, "_edit_options", lambda context: shown.append(context))
    window.open_settings()
    wait_for(app, lambda: len(shown) == 2)
    assert load(path).layers == {"B.Cu": LayerOption("avoid")}


def test_einstellungen_brauchen_ein_gespeichertes_projekt(app, window, monkeypatch):
    """@relation(RTE-050, scope=function)"""
    from diggerrouter.kicad_backend import RoutingContext

    window.backend.routing_context = lambda: RoutingContext(None)
    window._has_settings = True
    told = []
    monkeypatch.setattr(window, "_show_info", lambda title, message: told.append(message))
    monkeypatch.setattr(window, "_edit_options", lambda context: pytest.fail("darf nicht fragen"))
    window.open_settings()
    wait_for(app, lambda: bool(told))
    assert "keinem gespeicherten Projekt" in told[0]


def test_winkel_je_netz_ueber_das_kontextmenue(app, window, monkeypatch, tmp_path):
    """@relation(RK-002, scope=function)"""
    # RK-002: Der Nutzer überschreibt die Winkel für einzelne Netze.
    from diggerrouter.kicad_backend import RoutingContext
    from diggerrouter.routing_options import RoutingOptions, load, save

    path = tmp_path / "demo.diggerrouter.json"
    save(path, RoutingOptions(net_angles={"D2": "90"}, via_cost_mm=8.0))
    window.backend.routing_context = lambda: RoutingContext(path, ["F.Cu"], ["Default"], load(path))
    window._has_settings = True
    asked = []

    def ask(names, current):
        asked.append((names, current))
        return answers.pop(0)

    monkeypatch.setattr(window, "_ask_angles", ask)
    answers = ["any"]
    window.open_angle_menu(["D10", "D2"])
    wait_for(app, lambda: load(path).net_angles == {"D2": "any", "D10": "any"})
    # Die Netze hatten verschiedene Einstellungen.
    assert asked == [(["D10", "D2"], "")]
    assert "2 Netze" in window.last_message and "beliebig" in window.last_message
    # Der Rest der Einstellungen bleibt.
    assert load(path).via_cost_mm == 8.0

    answers = [None]
    window.open_angle_menu(["D2"])
    wait_for(app, lambda: load(path).net_angles == {"D10": "any"})
    assert asked[-1] == (["D2"], "any")
    assert "wie die Netzklasse" in window.last_message

    # Ohne Wahl im Menü ändert sich nichts.
    answers = [""]
    window.open_angle_menu(["D10"])
    wait_for(app, lambda: len(asked) == 3)
    assert load(path).net_angles == {"D10": "any"}


def choose_in_menu(window, monkeypatch, label, seen=None):
    """Ersetzt das Aufklappen des Menüs: wählt den Eintrag mit dem Text ``label``."""

    def popup(menu):
        entries = {entry.GetItemLabelText(): entry for entry in menu.GetMenuItems()}
        if seen is not None:
            seen.append({text: entry.IsChecked() for text, entry in entries.items() if entry.IsCheckable()})
        menu.ProcessEvent(wx.CommandEvent(wx.wxEVT_MENU, entries[label].GetId()))
        return True

    monkeypatch.setattr(window, "PopupMenu", popup)


class ContextMenuEvent:
    def __init__(self, item):
        self._item = item

    def GetItem(self):  # noqa: N802
        return self._item


def test_kontextmenue_gilt_fuer_die_auswahl(app, window, monkeypatch, tmp_path):
    """@relation(RK-002, scope=function)"""
    # RK-002: Rechtsklick auf eine Zeile der Auswahl stellt alle gewählten Netze ein.
    from diggerrouter.kicad_backend import RoutingContext
    from diggerrouter.routing_options import RoutingOptions, load, save

    path = tmp_path / "demo.diggerrouter.json"
    save(path, RoutingOptions(net_angles={names(window)[0]: "90"}))
    window.backend.routing_context = lambda: RoutingContext(path, ["F.Cu"], ["Default"], load(path))
    window._has_settings = True
    first, second, third = names(window)[:3]
    seen = []

    # Die Zeile gehört zur Auswahl: Das Menü gilt für beide Netze.
    window.list.UnselectAll()
    window.list.Select(window.model.GetItem(0))
    window.list.Select(window.model.GetItem(1))
    choose_in_menu(window, monkeypatch, "beliebig", seen)
    window._on_context_menu(ContextMenuEvent(window.model.GetItem(1)))
    wait_for(app, lambda: load(path).net_angles == {first: "any", second: "any"})
    # Die Netze waren verschieden eingestellt: Keine Wahl ist angehakt.
    assert seen[-1] == {"wie Netzklasse": False, "45°": False, "nur 90°": False, "beliebig": False, "verschieden": True}

    # Die Zeile gehört nicht zur Auswahl: Das Menü gilt nur für sie.
    choose_in_menu(window, monkeypatch, "nur 90°", seen)
    window._on_context_menu(ContextMenuEvent(window.model.GetItem(2)))
    wait_for(app, lambda: load(path).net_angles == {first: "any", second: "any", third: "90"})
    assert seen[-1] == {"wie Netzklasse": True, "45°": False, "nur 90°": False, "beliebig": False}

    # Ein Klick neben die Zeilen öffnet kein Menü.
    monkeypatch.setattr(window, "PopupMenu", lambda menu: pytest.fail("kein Menü erwartet"))
    window._on_context_menu(ContextMenuEvent(wx.dataview.DataViewItem()))
    pump(app)
    assert not window._settings_pending


def test_winkel_je_netz_kommt_in_den_aktuellen_stand(app, window, monkeypatch, tmp_path):
    """@relation(RK-002, scope=function)"""
    # Was sich ändert, während das Menü offen ist, bleibt erhalten.
    from diggerrouter.kicad_backend import RoutingContext
    from diggerrouter.routing_options import RoutingOptions, load, save

    path = tmp_path / "demo.diggerrouter.json"
    save(path, RoutingOptions())
    window.backend.routing_context = lambda: RoutingContext(path, ["F.Cu"], ["Default"], load(path))
    window._has_settings = True

    def ask(chosen, current):
        save(path, RoutingOptions(net_angles={"GND": "90"}, via_cost_mm=12.0))
        return "any"

    monkeypatch.setattr(window, "_ask_angles", ask)
    window.open_angle_menu(["D10"])
    wait_for(app, lambda: load(path).net_angles == {"GND": "90", "D10": "any"})
    assert load(path).via_cost_mm == 12.0


def test_winkel_je_netz_nicht_in_ein_anderes_projekt(app, window, monkeypatch, tmp_path):
    """@relation(RTE-050, scope=function)"""
    # Wechselt die Platine, während das Menü offen ist, wird nichts gespeichert.
    from diggerrouter.kicad_backend import RoutingContext
    from diggerrouter.routing_options import RoutingOptions, load, save

    old, new = tmp_path / "alt.diggerrouter.json", tmp_path / "neu.diggerrouter.json"
    save(old, RoutingOptions())
    save(new, RoutingOptions())
    current = [old]
    window.backend.routing_context = lambda: RoutingContext(current[0], ["F.Cu"], ["Default"], load(current[0]))
    window._has_settings = True
    told = []
    monkeypatch.setattr(window, "_show_info", lambda title, message: told.append(message))

    def ask(chosen, current_choice):
        current[0] = new
        return "any"

    monkeypatch.setattr(window, "_ask_angles", ask)
    window.open_angle_menu(["D10"])
    wait_for(app, lambda: bool(told))
    assert "gewechselt" in told[0]
    assert load(old).net_angles == {} and load(new).net_angles == {}
    assert not window._settings_pending


def test_einstellungen_nicht_in_ein_anderes_projekt(app, window, monkeypatch, tmp_path):
    """@relation(RTE-050, scope=function)"""
    # Wechselt die Platine, während das Fenster offen ist, wird nichts gespeichert.
    from diggerrouter.kicad_backend import RoutingContext
    from diggerrouter.routing_options import RoutingOptions, load, save

    old, new = tmp_path / "alt.diggerrouter.json", tmp_path / "neu.diggerrouter.json"
    save(old, RoutingOptions())
    save(new, RoutingOptions())
    current = [old]
    window.backend.routing_context = lambda: RoutingContext(current[0], ["F.Cu"], ["Default"], load(current[0]))
    window._has_settings = True
    told = []
    monkeypatch.setattr(window, "_show_info", lambda title, message: told.append(message))

    def edit(context):
        current[0] = new
        return RoutingOptions(zone_cost=5.0)

    monkeypatch.setattr(window, "_edit_options", edit)
    window.open_settings()
    wait_for(app, lambda: bool(told))
    assert "gewechselt" in told[0]
    assert load(old).zone_cost == 1.0 and load(new).zone_cost == 1.0
    assert not window._settings_pending


def test_einstellungen_mit_32_lagen(app):
    """@relation(RK-092, scope=function)"""
    # RK-092: Alle 32 Kupferlagen sind einstellbar, das Fenster bleibt klein.
    from diggerrouter.routing_options import LayerOption, RoutingOptions
    from diggerrouter.settings_dialog import SettingsDialog

    layers = ["F.Cu", *(f"In{i}.Cu" for i in range(1, 31)), "B.Cu"]
    before = RoutingOptions(layers={"In30.Cu": LayerOption("avoid", "vertical"), "B.Cu": LayerOption("exclude")})
    dialog = SettingsDialog(None, before, layers, ["Default"])
    small = SettingsDialog(None, before, layers[:1] + layers[-1:], ["Default"])
    try:
        assert list(dialog.usage) == layers
        assert dialog.usage["In30.Cu"].GetStringSelection() == "meiden"
        assert dialog.direction["In30.Cu"].GetStringSelection() == "senkrecht"
        dialog.usage["In17.Cu"].SetStringSelection("bevorzugen")
        after = dialog.options()
        assert after.layers == {**before.layers, "In17.Cu": LayerOption("prefer")}
        assert after.to_core(layers)["layers"] == [
            {"name": "In17.Cu", "usage": "prefer", "direction": "none"},
            {"name": "In30.Cu", "usage": "avoid", "direction": "vertical"},
            {"name": "B.Cu", "usage": "exclude", "direction": "none"},
        ]
        # Die Liste rollt: Auch die letzte Lage ist erreichbar.
        panel = dialog.layer_panel
        assert isinstance(panel, wx.ScrolledWindow)
        last = dialog.usage["B.Cu"]
        assert panel.GetVirtualSize().height >= last.GetPosition().y + last.GetSize().height
        assert panel.GetVirtualSize().height > 3 * panel.GetClientSize().height
        panel.Scroll(0, panel.GetScrollRange(wx.VERTICAL))
        pump(app)
        _, top = panel.CalcUnscrolledPosition(0, 0)
        assert top + panel.GetClientSize().height >= panel.GetVirtualSize().height - 1
        # Die Höhe gibt die rechte Spalte vor, nicht die Zahl der Lagen. Mit
        # der Zeile für die Wiederholungen (RK-059) ist sie je nach Schrift
        # gut 900 Pixel hoch und passt weiter auf einen Bildschirm mit 1080.
        assert dialog.GetSize().height < 950
        assert dialog.GetSize().height < small.GetSize().height + 400
    finally:
        dialog.Destroy()
        small.Destroy()


def test_einstellungen_zur_eingriffstiefe(app):
    """@relation(RTE-030, RTE-033, RK-054, RK-055, scope=function)"""
    from diggerrouter.routing_options import RoutingOptions
    from diggerrouter.settings_dialog import SettingsDialog

    dialog = SettingsDialog(None, RoutingOptions(fixed_classes=["Power", "Alt"]), ["F.Cu"], ["Default", "Power"])
    try:
        assert dialog.level.GetStringSelection() == "schieben"
        assert dialog.level.GetStrings() == ["kein Eingriff", "schieben", "auflösen"]
        assert dialog.fixed["Power"].GetValue() and not dialog.fixed["Default"].GetValue()
        assert dialog.shove_depth.GetValue() == 3 and dialog.shove_depth.IsEnabled()
        assert "ausweichen" in dialog.level_hint.GetLabel()
        dialog.fixed["Default"].SetValue(True)
        dialog.shove_depth.SetValue(5)
        after = dialog.options()
        # Was die Platine nicht kennt, bleibt erhalten.
        assert (after.level, after.shove_depth, after.fixed_classes) == ("shove", 5, ["Alt", "Default", "Power"])
        dialog.level.SetSelection(0)
        dialog._enable()
        assert not dialog.shove_depth.IsEnabled() and not dialog.fixed["Power"].IsEnabled()
        assert dialog.options().level == "none"
        dialog.level.SetSelection(2)
        dialog._enable()
        assert dialog.shove_depth.IsEnabled() and dialog.options().level == "dissolve"
        dialog.reset()
        assert dialog.level.GetStringSelection() == "schieben"
    finally:
        dialog.Destroy()


def test_rueckfrage_bei_gesperrten_elementen(app, window):
    """@relation(RTE-035, scope=function)"""
    # RTE-035: Das Fenster fragt und gibt die Antwort an den Lauf zurück.
    asked, replies = [], []
    window._ask_unlock = lambda count: asked.append(count) or True
    window.on_locked_in_way(2, replies.append)
    assert (asked, replies) == ([2], [True])


def cell(win, name, col):
    """Die Mitte einer Zelle der Liste."""
    item = win.model.GetItem(names(win).index(name))
    rect = win.list.GetItemRect(item, win._columns[col])
    return wx.Point(rect.x + rect.width // 2, rect.y + rect.height // 2)


def test_tooltips_ueber_name_und_gerouteter_laenge(app, window, monkeypatch):
    """@relation(SIG-023, SIG-024, SIG-027, SIG-028, scope=function)"""
    window.Show()
    pump(app)
    # SIG-023: über dem Namen stehen die Bauteile des Netzes.
    assert window.tooltip_at(cell(window, "GND", NAME)) == "R10 (1)\nU1 (3, 7)"
    # SIG-028: über der gerouteten Länge stehen die Lagen.
    assert window.tooltip_at(cell(window, "GND", ROUTED_LENGTH)) == "F.Cu: 2,00 mm"
    # Ohne Leiterbahn erscheint dort kein Tooltip (SIG-029).
    assert window.tooltip_at(cell(window, "D10", ROUTED_LENGTH)) == ""
    # SIG-024: über den anderen Spalten erscheint keiner.
    for col in (CHECK, PROGRESS, MIN_LENGTH, ROUTE, DISSOLVE):
        assert window.tooltip_at(cell(window, "GND", col)) == ""
    # Unter den Zeilen ist nichts.
    assert window.tooltip_at(wx.Point(60, window.list.GetSize().height - 5)) == ""
    # Die Liste zeigt den Text an der Stelle des Mauszeigers, sobald er sich bewegt.
    pointer = {"at": cell(window, "GND", NAME)}
    monkeypatch.setattr(wx, "GetMousePosition", lambda: window.list.ClientToScreen(pointer["at"]))

    def move(name, col):
        pointer["at"] = cell(window, name, col)
        window.list.GetEventHandler().ProcessEvent(wx.MouseEvent(wx.wxEVT_MOTION))
        pump(app)

    def shown():
        return window.list.GetToolTipText() if window.list.GetToolTip() else ""

    move("GND", NAME)
    wait_for(app, lambda: shown() == "R10 (1)\nU1 (3, 7)")
    move("GND", PROGRESS)
    assert shown() == ""
    move("GND", ROUTED_LENGTH)
    wait_for(app, lambda: shown() == "F.Cu: 2,00 mm")
    # SIG-027: Nach einer Änderung der Platine zeigt der Tooltip den neuen
    # Stand, auch wenn der Mauszeiger ruht.
    window.backend.nets[0] = {**window.backend.nets[0], "layers": [{"name": "B.Cu", "length": 2_000_000}]}
    window._worker.refresh()
    wait_for(app, lambda: shown() == "B.Cu: 2,00 mm")
    assert window.tooltip_at(cell(window, "GND", ROUTED_LENGTH)) == "B.Cu: 2,00 mm"
    # Verlässt der Mauszeiger die Liste, verschwindet der Tooltip.
    window.list.GetEventHandler().ProcessEvent(wx.MouseEvent(wx.wxEVT_LEAVE_WINDOW))
    assert shown() == ""


def test_sprachwahl_speichert_und_oeffnet_das_fenster_neu(app, monkeypatch, tmp_path):
    """@relation(SIG-042, UR-035, scope=function)"""
    settings = tmp_path / "10.0" / "plugins" / "diggerrouter"
    opened = []
    win = SignalListWindow(FakeBackend(), language_dir=settings, on_language=lambda: opened.append(i18n.language()))
    try:
        wait_for(app, lambda: len(win.table.visible) == len(NETS))
        assert win.language.GetStrings() == ["Sprache: automatisch", "English", "Deutsch"]
        assert win.language.GetSelection() == 0
        assert win.route_checked.GetLabel() == "routen"
        win.choose_language(1)
        assert i18n.load_choice(settings) == "en"
        assert opened == ["en"]
        # Die schon gewählte Sprache öffnet das Fenster nicht neu.
        win.choose_language(1)
        assert opened == ["en"]
    finally:
        close(app, win)
    # Das neue Fenster zeigt die gewählte Sprache und die Auswahl.
    english = SignalListWindow(FakeBackend(), language_dir=settings)
    try:
        wait_for(app, lambda: len(english.table.visible) == len(NETS))
        assert english.language.GetStrings() == ["Language: automatic", "English", "Deutsch"]
        assert english.language.GetSelection() == 1
        assert english.route_checked.GetLabel() == "route"
        assert english.GetTitle() == "DiggerRouter: Signal list"
        # Ohne Rückruf sagt das Fenster, wann die Sprache gilt.
        english.choose_language(2)
        assert i18n.language() == "de"
        assert i18n.load_choice(settings) == "de"
        assert english.last_message == "Das Fenster zeigt die neue Sprache, sobald es wieder geöffnet wird."
    finally:
        close(app, english)
