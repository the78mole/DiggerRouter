"""Tests für das Fenster der Signalliste. Qt läuft ohne Bildschirm."""

from __future__ import annotations

import os
import sys
import time
from pathlib import Path

import pytest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

if os.environ.get("CI"):
    # Im Workflow dürfen die Tests des Fensters nicht still ausfallen.
    from PySide6 import QtCore, QtWidgets
else:
    QtCore = pytest.importorskip("PySide6.QtCore")
    QtWidgets = pytest.importorskip("PySide6.QtWidgets")
Qt = QtCore.Qt

from diggerrouter import signal_window  # noqa: E402
from diggerrouter.actions import DissolveResult  # noqa: E402
from diggerrouter.kicad_backend import BackendBusy, BackendNoBoard, BackendUnavailable  # noqa: E402
from diggerrouter.signal_list import Row  # noqa: E402
from diggerrouter.signal_window import CHECK, NAME, PROGRESS, NetSortFilterProxy, NetTableModel, SignalListWindow  # noqa: E402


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
        self.error = None
        self.board_name = "a.kicad_pcb"

    def status(self):
        if self.error:
            raise self.error
        return [dict(n) for n in self.nets]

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
    return QtWidgets.QApplication.instance() or QtWidgets.QApplication([])


def wait_for(app, condition, timeout=5.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        app.processEvents()
        if condition():
            return
        time.sleep(0.01)
    raise AssertionError("Bedingung nicht erfüllt")


@pytest.fixture
def window(app):
    backend = FakeBackend()
    win = SignalListWindow(backend)
    win.backend = backend
    wait_for(app, lambda: win.model.rowCount() == len(NETS))
    yield win
    win.close()


def names(win):
    return win.proxy.visible_names()


def rows(*specs):
    return [Row(name, 2, connected, state, 0, 0) for name, connected, state in specs]


def test_modell_behaelt_haekchen_beim_aktualisieren(app):
    model = NetTableModel()
    model.set_rows(rows(("A", 0, "unrouted"), ("B", 0, "unrouted")))
    model.set_checked(["A", "gibt es nicht"], True)
    assert model.checked_names() == ["A"]
    model.set_rows(rows(("A", 2, "routed"), ("B", 0, "unrouted")))
    assert model.checked_names() == ["A"]
    model.set_rows(rows(("B", 0, "unrouted"), ("C", 0, "unrouted")))
    assert model.checked_names() == []


def test_haekchen_per_klick(app):
    model = NetTableModel()
    model.set_rows(rows(("A", 0, "unrouted")))
    index = model.index(0, CHECK)
    assert model.setData(index, Qt.CheckState.Checked.value, Qt.ItemDataRole.CheckStateRole)
    assert model.checked_names() == ["A"]
    assert model.data(model.index(0, PROGRESS)) == "0/2"


def test_sortieren_und_filtern(app, window):
    assert names(window) == ["D2", "D10", "GND", "NC1"]
    window.table.sortByColumn(PROGRESS, Qt.SortOrder.AscendingOrder)
    assert names(window) == ["D10", "D2", "GND", "NC1"]
    window.table.sortByColumn(PROGRESS, Qt.SortOrder.DescendingOrder)
    assert names(window) == ["GND", "D2", "D10", "NC1"]
    window.table.sortByColumn(NAME, Qt.SortOrder.DescendingOrder)
    assert names(window) == ["NC1", "GND", "D10", "D2"]
    window.search.setText("d")
    assert names(window) == ["GND", "D10", "D2"]
    window.search.setText("d1")
    assert names(window) == ["D10"]


def test_alle_auswaehlen_nimmt_nur_sichtbare(app, window):
    window.search.setText("D")
    window.select_all.click()
    assert sorted(window.model.checked_names()) == ["D10", "D2", "GND"]
    window.search.setText("D1")
    window.select_none.click()
    assert window.model.checked_names() == []
    assert not window.dissolve_checked.isEnabled()
    assert not window.route_checked.isEnabled()


def test_aufloesen_aktualisiert_die_liste(app, window):
    window.model.set_checked(["GND"], True)
    assert window.dissolve_checked.isEnabled()
    window.dissolve_checked.click()
    wait_for(app, lambda: "aufgelöst" in window.message.text())
    assert window.backend.calls == [(["GND"], 0)]
    assert "4 Elemente" in window.message.text()
    wait_for(app, lambda: not window.model.rows()[0].can_dissolve)
    assert not window.dissolve_checked.isEnabled()


def test_gesperrte_elemente_erst_nach_rueckfrage(app, window, monkeypatch):
    answers = []
    monkeypatch.setattr(window, "_ask", lambda question: answers.append(question) or False)
    window.dissolve(["D2"])
    app.processEvents()
    assert window.backend.calls == []
    assert "D2" in answers[0]

    monkeypatch.setattr(window, "_ask", lambda question: True)
    window.dissolve(["D2"])
    wait_for(app, lambda: "aufgelöst" in window.message.text())
    assert window.backend.calls == [(["D2"], 1)]


def test_rueckfrage_wenn_sperre_seit_der_letzten_abfrage_dazukam(app, window, monkeypatch):
    for n in window.backend.nets:
        if n["name"] == "GND":
            n["locked"] = 2
    asked = []
    monkeypatch.setattr(window, "_ask", lambda question: asked.append(question) or True)
    window.dissolve(["GND"])
    wait_for(app, lambda: "aufgelöst" in window.message.text())
    assert window.backend.calls == [(["GND"], 0), (["GND"], 2)]
    assert "2 gesperrte Elemente" in asked[0]


def test_liste_bleibt_stehen_wenn_kicad_beschaeftigt_ist(app, window):
    window.backend.error = BackendBusy("busy")
    window._request_refresh.emit()
    wait_for(app, lambda: "beschäftigt" in window.status.text())
    assert window.model.rowCount() == len(NETS)


def test_fenster_schliesst_wenn_kicad_weg_bleibt(app, monkeypatch):
    monkeypatch.setattr(signal_window, "GIVE_UP_AFTER_S", 0.05)
    monkeypatch.setattr(signal_window, "MIN_POLL_MS", 20)
    backend = FakeBackend()
    backend.error = BackendUnavailable("weg")
    win = SignalListWindow(backend)
    win.show()
    wait_for(app, lambda: not win.isVisible())


def test_proxy_ohne_fenster(app):
    model = NetTableModel()
    proxy = NetSortFilterProxy()
    proxy.setSourceModel(model)
    model.set_rows(rows(("b", 0, "unrouted"), ("A", 2, "routed")))
    proxy.sort(NAME)
    assert proxy.visible_names() == ["A", "b"]


def test_bestaetigung_gilt_nur_fuer_die_genannte_zahl(app, window, monkeypatch):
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
    wait_for(app, lambda: "aufgelöst" in window.message.text())
    assert window.backend.calls == [(["D2"], 1), (["D2"], 3)]
    assert len(asked) == 2 and "3 gesperrte Elemente" in asked[1]


def test_andere_platine_loescht_die_haekchen(app, window):
    window.model.set_checked(["GND"], True)
    window._request_refresh.emit()
    wait_for(app, lambda: window._timer.isActive())
    assert window.model.checked_names() == ["GND"]
    window.backend.board_name = "b.kicad_pcb"
    window._request_refresh.emit()
    wait_for(app, lambda: window.model.checked_names() == [])


def test_ohne_platine_bleibt_das_fenster_offen(app, window, monkeypatch):
    monkeypatch.setattr(signal_window, "GIVE_UP_AFTER_S", 0.0)
    window.show()
    window.backend.error = BackendNoBoard("keine")
    window._request_refresh.emit()
    wait_for(app, lambda: "keine Platine" in window.status.text())
    assert window.model.rowCount() == 0 and window.isVisible()
    window.backend.error = None
    window._request_refresh.emit()
    wait_for(app, lambda: window.model.rowCount() == len(NETS))
