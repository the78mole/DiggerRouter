"""Tests for the logic of the signal list, the rip-up and the access to KiCad.

The tests need neither wxPython nor KiCad.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

from diggerrouter import actions, route_messages, kicad_backend, kicad_theme, signal_list  # noqa: E402
from diggerrouter.signal_list import Row  # noqa: E402


def row(name, connected=0, endpoints=2, state="unrouted", **kwargs):
    return Row(name, endpoints, connected, state, kwargs.pop("min_length", 0), kwargs.pop("routed_length", 0), **kwargs)


class FakeBoard:
    """Placeholder for ``kipy.board.Board`` with tracks, vias and commits."""

    def __init__(self, tracks=(), vias=()):
        self.tracks = list(tracks)
        self.vias = list(vias)
        self.log = []
        self.fail_remove = False
        self.fail_push = False

    @staticmethod
    def item(net, locked=False, uid=""):
        return SimpleNamespace(net=SimpleNamespace(name=net), locked=locked, id=SimpleNamespace(value=uid))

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

    def create_items(self, items):
        if self.fail_remove:
            raise RuntimeError("kaputt")
        self.log.append(("create", len(items)))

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


# -- Rows -----------------------------------------------------------------


def test_zeilen_aus_der_antwort_des_kerns():
    """@relation(SIG-010, scope=function)"""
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
    """@relation(SIG-022, scope=function)"""
    assert not row("A").can_dissolve
    assert row("A", vias=1).can_dissolve
    assert not row("A", connected=2, state="routed").can_route


def test_namen_sortieren_natuerlich():
    """@relation(SIG-030, scope=function)"""
    names = ["D10", "D2", "d1", "/CPU/A12", "/CPU/A2", "GND"]
    assert sorted(names, key=signal_list.name_key) == ["/CPU/A2", "/CPU/A12", "d1", "D2", "D10", "GND"]


def test_vollstaendigkeit_sortiert_einzelne_ans_ende():
    """@relation(SIG-031, scope=function)"""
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
    """@relation(SIG-032, scope=function)"""
    assert signal_list.matches(row("/CPU/Data3"), " data ")
    assert signal_list.matches(row("GND"), "")
    assert not signal_list.matches(row("GND"), "vcc")


def test_laengen_mit_komma():
    """@relation(SIG-019, SIG-020, scope=function)"""
    assert signal_list.format_length(12_345_678) == "12,35"
    assert signal_list.format_length(0) == "0,00"


def test_ueberblick():
    """@relation(UR-006, scope=function)"""
    rows = [row("a"), row("b", 2, 2, "routed"), row("c", 1, 1, "single")]
    assert signal_list.summary(rows) == "3 Netze: 1 vollständig, 0 teilweise, 1 nicht geroutet, 1 mit nur einem Endpunkt"


def test_rueckfrage_nur_bei_gesperrten_elementen():
    """@relation(RTE-007, scope=function)"""
    assert signal_list.locked_question([row("a", tracks=2)]) is None
    one = signal_list.locked_question([row("GND", tracks=2, locked=1)])
    assert "GND" in one and "eine gesperrte" in one
    many = signal_list.locked_question([row(f"N{i}", tracks=2, locked=2) for i in range(7)])
    assert "14 gesperrte" in many and "2 weitere" in many


# -- Rip up -----------------------------------------------------------------


def test_aufloesen_sammelt_auch_gesperrte_elemente():
    """@relation(RTE-004, scope=function)"""
    routing = actions.collect_copper(sample_board(), ["GND", "VCC"])
    assert routing.per_net == {"GND": 3, "VCC": 2}
    assert routing.locked_per_net == {"GND": 1, "VCC": 1}
    assert routing.locked == 2


def test_aufloesen_ist_ein_undo_schritt():
    """@relation(RTE-040, scope=function)"""
    board = sample_board()
    result = actions.dissolve(board, actions.collect_copper(board, ["GND"]))
    assert (result.removed, result.locked, result.nets) == (3, 1, ["GND"])
    assert board.log == ["begin", ("remove", 3), ("push", "commit", "DiggerRouter: GND auflösen")]
    assert [t.net.name for t in board.tracks] == ["VCC", "D1"]


def test_aufloesen_ohne_elemente_legt_keinen_undo_schritt_an():
    """@relation(RTE-040, scope=function)"""
    board = sample_board()
    result = actions.dissolve(board, actions.collect_copper(board, ["unbekannt"]))
    assert result.removed == 0
    assert board.log == []


def test_fehler_beim_loeschen_verwirft_den_commit():
    """@relation(RTE-040, scope=function)"""
    board = sample_board()
    board.fail_remove = True
    with pytest.raises(RuntimeError):
        actions.dissolve(board, actions.collect_copper(board, ["GND"]))
    assert board.log == ["begin", ("drop", "commit")]


def test_fehler_beim_abschluss_verwirft_den_commit():
    """@relation(RTE-040, scope=function)"""
    board = sample_board()
    board.fail_push = True
    with pytest.raises(RuntimeError):
        actions.dissolve(board, actions.collect_copper(board, ["GND"]))
    assert board.log == ["begin", ("remove", 3), ("drop", "commit")]


def test_text_des_undo_schritts():
    """@relation(RTE-040, scope=function)"""
    assert actions.commit_message("dissolve", ["A", "B"]) == "DiggerRouter: 2 Netze auflösen"


# -- Route ------------------------------------------------------------------


def net_status(name, state, min_length=0):
    return {"name": name, "state": state, "min_length": min_length}


STATUS = [
    net_status("LANG", "unrouted", 50),
    net_status("FERTIG", "routed", 5),
    net_status("KURZ", "partial", 10),
    net_status("EINZELN", "single"),
]


def solved(tracks=2, vias=1, open_nets=()):
    return {
        "tracks": [{}] * tracks,
        "vias": [{}] * vias,
        "nets": [
            {"name": name, "complete": False, "open": [connection("R1", "1", "R2", "2")]}
            for name in open_nets
        ]
        + [{"name": "KURZ", "complete": True, "open": []}],
    }


def connection(a, pin_a, b, pin_b):
    return {
        "from": {"pad": "x", "component": a, "pin": pin_a},
        "to": {"pad": "y", "component": b, "pin": pin_b},
    }


def route(board, nets, result, calls=None, read=None):
    def solve(model, todo):
        if calls is not None:
            calls.append(list(todo))
        return result

    return actions.route(
        board,
        nets,
        read=read or (lambda board: {"model": True}),
        status=lambda model: STATUS,
        solve=solve,
        options=lambda board, model: None,
        build=lambda board, solved: ["item"] * (len(solved["tracks"]) + len(solved["vias"])),
    )


def cancelled(active="LANG"):
    """Result of the core after a cancellation: KURZ finished, LANG in
    progress."""
    return {
        "tracks": [{"net": "KURZ"}, {"net": "LANG"}, {"net": "LANG"}],
        "vias": [{"net": "LANG"}],
        "nets": [
            {"name": "LANG", "complete": False, "tracks": 2, "vias": 1, "open": [connection("R1", "1", "R2", "2")]},
            {"name": "KURZ", "complete": True, "tracks": 1, "vias": 0, "open": []},
        ],
        "end": "cancelled",
        "passes": 1,
        "active": active,
    }


def route_cancelled(choice, result=None, asked=None):
    import threading

    board = FakeBoard()
    signal = threading.Event()

    def decide(state):
        if asked is not None:
            asked.append(state)
        return choice

    def solve(model, todo, on_progress, cancel):
        on_progress({"pass": 1, "net": "KURZ", "index": 1, "count": 2, "complete": 0, "total": 2})
        assert cancel is signal
        return result or cancelled()

    seen = []
    outcome = actions.route(
        board,
        ["LANG", "KURZ"],
        read=lambda board: {"model": True},
        status=lambda model: STATUS,
        solve=solve,
        options=lambda board, model: None,
        build=lambda board, solved: [item["net"] for item in [*solved["tracks"], *solved["vias"]]],
        progress=seen.append,
        cancel=signal,
        decide=decide,
    )
    assert [event["net"] for event in seen] == ["KURZ"]
    return board, outcome


def test_abbruch_fragt_was_bleiben_soll():
    """@relation(RTE-042, scope=function)"""
    asked = []
    board, result = route_cancelled(actions.KEEP, asked=asked)
    assert asked == [actions.CancelledState(tracks=3, vias=1, nets=2, active="LANG", active_items=3)]
    assert board.log == ["begin", ("create", 4), ("push", "commit", "DiggerRouter: 2 Netze routen")]
    assert (result.end, result.tracks, result.vias, result.discarded) == ("cancelled", 3, 1, 0)
    assert route_messages.route_summary(result) == (
        "Routen abgebrochen. 1 von 2 Netzen vollständig geroutet: 3 Leiterbahnen und 1 Via verlegt. "
        "Rückgängig mit Strg+Z im PCB-Editor."
    )


def test_abbruch_loescht_nur_das_unfertige_netz():
    """@relation(RTE-042, scope=function)"""
    board, result = route_cancelled(actions.DROP_ACTIVE)
    assert board.log == ["begin", ("create", 1), ("push", "commit", "DiggerRouter: 2 Netze routen")]
    assert (result.tracks, result.vias, result.discarded) == (1, 0, 3)
    # The message about the net tells what stayed.
    assert [(net["name"], net["tracks"], net["vias"]) for net in result.incomplete] == [("LANG", 0, 0)]
    assert "3 Elemente verworfen." in route_messages.route_summary(result)


def test_abbruch_stellt_den_zustand_vor_dem_routen_wieder_her():
    """@relation(RTE-042, scope=function)"""
    board, result = route_cancelled(actions.RESTORE)
    assert board.log == [], "kein Undo-Schritt"
    assert (result.tracks, result.vias, result.discarded) == (0, 0, 4)
    assert route_messages.route_summary(result) == (
        "Routen abgebrochen. Es wurde nichts verlegt, die Platine ist wie vor dem Routen."
    )


def test_abbruch_ohne_verlegtes_fragt_nicht():
    """@relation(RTE-042, scope=function)"""
    empty = {**cancelled(), "tracks": [], "vias": []}
    board, result = route_cancelled("darf nicht gefragt werden", result=empty, asked=(asked := []))
    assert asked == [] and board.log == []
    assert result.end == "cancelled"


def test_rueckfrage_nach_abbruch_nennt_den_stand():
    """@relation(RTE-042, scope=function)"""
    state = actions.cancelled_state(cancelled())
    text = route_messages.cancel_question(state, signal_list.display_name)
    assert "3 Leiterbahnen und 1 Via in 2 Netzen verlegt" in text
    assert "Das Netz LANG war noch in Arbeit (3 Elemente)." in text
    # Nothing has been laid yet for the net in progress: no choice "delete".
    state = actions.cancelled_state(cancelled(active="FEHLT"))
    assert state.active is None and "in Arbeit" not in route_messages.cancel_question(state)
    # The core was between two nets.
    assert actions.cancelled_state(cancelled(active=None)).active is None


def test_stand_des_laufenden_routens():
    """@relation(RK-057, RK-059, scope=function)"""
    event = {"pass": 1, "net": "/A{slash}B", "index": 3, "count": 12, "complete": 2, "total": 12}
    # RK-059: the core repeats the routing with a fallback strategy.
    assert route_messages.progress_text({**event, "attempt": 1}) == route_messages.progress_text(event)
    assert (
        route_messages.progress_text({**event, "attempt": 3, "pass": 2})
        == "Route /A{slash}B (2 von 12 Netzen fertig), Durchgang 2, Wiederholung 2 …"
    )
    assert route_messages.progress_text(event, signal_list.display_name) == "Route /A/B (2 von 12 Netzen fertig) …"
    assert route_messages.progress_text({**event, "pass": 2}) == "Route /A{slash}B (2 von 12 Netzen fertig), Durchgang 2 …"
    assert route_messages.progress_text({"pass": 1, "net": "GND", "complete": 0, "total": 1}) == "Route GND …"
    # RK-057: after routing the core improves the result.
    assert route_messages.progress_text({**event, "optimizing": True}) == "Verbessere /A{slash}B (2 von 12 Netzen fertig) …"


def test_zeitlimit_steht_in_der_rueckmeldung():
    """@relation(RK-070, RTE-006, scope=function)"""
    result = actions.RouteSummary(nets=["A", "B"], tracks=2, incomplete=[{"name": "B", "open": []}], end="time_limit")
    assert route_messages.route_summary(result).startswith("Zeitlimit erreicht. 1 von 2 Netzen vollständig geroutet")


def test_unfertige_netze_kurze_zuerst():
    """@relation(RK-051, scope=function)"""
    assert actions.unfinished_nets(STATUS) == ["KURZ", "LANG"]
    assert actions.unfinished_nets(STATUS, ["LANG", "FERTIG", "fehlt"]) == ["LANG"]


def test_routen_ist_ein_undo_schritt():
    """@relation(RTE-040, scope=function)"""
    board, calls = FakeBoard(), []
    result = route(board, ["LANG", "KURZ", "FERTIG"], solved(), calls)
    assert calls == [["KURZ", "LANG"]]
    assert (result.nets, result.tracks, result.vias, result.incomplete) == (["KURZ", "LANG"], 2, 1, [])
    assert board.log == ["begin", ("create", 3), ("push", "commit", "DiggerRouter: 2 Netze routen")]


def test_routen_ohne_unfertiges_netz_ruft_den_kern_nicht():
    """@relation(RTE-002, scope=function)"""
    board, calls = FakeBoard(), []
    result = route(board, ["FERTIG", "EINZELN"], solved(), calls)
    assert calls == [] and board.log == []
    assert result.nets == []
    assert route_messages.route_summary(result) == "Es gab nichts zu routen."


def test_routen_ohne_ergebnis_legt_keinen_undo_schritt_an():
    """@relation(RTE-040, scope=function)"""
    board = FakeBoard()
    result = route(board, ["LANG"], solved(tracks=0, vias=0, open_nets=["LANG"]))
    assert board.log == []
    assert [net["name"] for net in result.incomplete] == ["LANG"]
    assert route_messages.route_summary(result) == "LANG ist unvollständig geblieben: 0 Leiterbahnen verlegt."


def test_unvollstaendiges_netz_behaelt_die_verlegten_teile():
    """@relation(RTE-006, scope=function)"""
    board = FakeBoard()
    result = route(board, ["LANG", "KURZ"], solved(tracks=1, vias=0, open_nets=["LANG"]))
    assert board.log[1] == ("create", 1)
    assert route_messages.route_summary(result) == (
        "1 von 2 Netzen vollständig geroutet: 1 Leiterbahn verlegt. Rückgängig mit Strg+Z im PCB-Editor."
    )
    assert route_messages.open_connections(result.incomplete) == "LANG: R1.1 – R2.2"


def test_fehler_beim_eintragen_verwirft_den_commit():
    """@relation(RTE-040, scope=function)"""
    board = FakeBoard()
    board.fail_remove = True
    with pytest.raises(RuntimeError):
        route(board, ["LANG"], solved())
    assert board.log == ["begin", ("drop", "commit")]


def test_rueckmeldung_nach_dem_routen():
    """@relation(RTE-006, scope=function)"""
    result = actions.RouteSummary(nets=["/A{slash}B"], tracks=3, vias=2)
    assert route_messages.route_summary(result, signal_list.display_name) == (
        "/A/B geroutet: 3 Leiterbahnen und 2 Vias verlegt. Rückgängig mit Strg+Z im PCB-Editor."
    )


def test_hinweis_auf_durchquerte_kupferflaechen():
    """@relation(RK-033, scope=function)"""
    assert route_messages.zone_hint(actions.RouteSummary()) == ""
    result = route(FakeBoard(), ["LANG"], {**solved(), "crossed_zones": ["GND"]})
    assert result.crossed_zones == ["GND"]
    assert route_messages.zone_hint(result).startswith("Neue Leiterbahnen laufen durch die Kupferfläche von GND. Bitte")
    many = actions.RouteSummary(crossed_zones=[f"Z{i}" for i in range(7)])
    assert "Kupferflächen von Z0, Z1, Z2, Z3, Z4 …" in route_messages.zone_hint(many)


def test_offene_verbindungen_bleiben_lesbar():
    """@relation(RTE-006, RK-072, scope=function)"""
    many = [{"name": f"N{i}", "open": [connection("U1", str(n), "", "") for n in range(6)]} for i in range(10)]
    text = route_messages.open_connections(many).splitlines()
    assert text[0] == "N0: U1.0 – ?.?, U1.1 – ?.?, U1.2 – ?.?, U1.3 – ?.?, …"
    assert len(text) == 9 and text[-1] == "… und 2 weitere Netze"


def test_netze_der_auswahl():
    """@relation(PCB-001, scope=function)"""
    item = FakeBoard.item
    footprint = SimpleNamespace(definition=SimpleNamespace(pads=[item("B"), item("C"), item("")]))
    assert actions.nets_of_selection([]) == []
    assert actions.nets_of_selection([item("B"), item("A"), item(""), item("A")]) == ["A", "B"]
    assert actions.nets_of_selection([footprint]) == ["B", "C"]
    assert actions.nets_of_selection([footprint, item("A")]) == ["A", "B", "C"]


def test_backend_routet_und_liest_die_auswahl(monkeypatch):
    """@relation(PCB-001, scope=function)"""
    board = sample_board()
    board.name = "a.kicad_pcb"
    board.get_selection = lambda: [FakeBoard.item("VCC"), FakeBoard.item("")]
    backend = backend_for(board)
    assert backend.selection() == (2, ["VCC"])
    seen = []
    monkeypatch.setattr(actions, "route", lambda board, nets: seen.append(nets) or actions.RouteSummary(nets=nets))
    assert backend.route(["VCC"]).nets == ["VCC"]
    assert backend.route(["VCC"], "a.kicad_pcb").nets == ["VCC"]
    assert seen == [["VCC"], ["VCC"]]


def test_backend_routet_nicht_auf_einer_anderen_platine(monkeypatch):
    """@relation(RTE-043, scope=function)"""
    board = sample_board()
    board.name = "b.kicad_pcb"
    monkeypatch.setattr(actions, "route", lambda board, nets: pytest.fail("darf nicht routen"))
    with pytest.raises(actions.BoardChanged):
        backend_for(board).route(["VCC"], "a.kicad_pcb")


def test_aenderung_waehrend_des_routens_verwirft_das_ergebnis():
    """@relation(RTE-043, scope=function)"""
    # A second routing or the user has changed something in the meantime, even
    # if the number of tracks stayed the same.
    board = FakeBoard()
    reads = iter([{"tracks": [{"id": "a", "end": [1, 0]}]}, {"tracks": [{"id": "a", "end": [2, 0]}]}])
    with pytest.raises(actions.BoardChanged):
        route(board, ["LANG"], solved(), read=lambda board: next(reads))
    assert board.log == []


def test_abbruch_vor_dem_kern_routet_nicht():
    """@relation(RTE-041, scope=function)"""
    import threading

    cancel = threading.Event()
    cancel.set()
    result = actions.route(
        FakeBoard(),
        ["LANG"],
        read=lambda board: {},
        status=lambda model: STATUS,
        solve=lambda *args, **kwargs: pytest.fail("must not start the core"),
        cancel=cancel,
    )
    assert (result.end, result.tracks, result.passes) == ("cancelled", 0, 0)
    assert route_messages.route_summary(result).startswith("Routen abgebrochen.")


def test_abgebrochene_suche_wird_genannt():
    """@relation(RTE-041, scope=function)"""
    report = {"name": "N", "search_limit": True, "open": [connection("R1", "1", "R2", "2")]}
    assert route_messages.open_connections([report]) == "N: R1.1 – R2.2 (Suche an ihrer Grenze abgebrochen)"


# -- Access to KiCad --------------------------------------------------------


def backend_for(board):
    kicad = SimpleNamespace(get_board=lambda: board)
    return kicad_backend.KiCadBackend(connect=lambda: kicad)


def test_backend_fragt_vor_gesperrten_elementen_nach():
    """@relation(RTE-007, scope=function)"""
    board = sample_board()
    backend = backend_for(board)
    assert backend.dissolve(["GND"], allow_locked=0) == 1
    assert board.log == []
    result = backend.dissolve(["GND"], allow_locked=1)
    assert result.removed == 3


def test_backend_loest_ohne_rueckfrage_auf_wenn_nichts_gesperrt_ist():
    """@relation(RTE-007, scope=function)"""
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
    """Placeholder for the error classes of kicad-python."""
    monkeypatch.setattr(kicad_backend, "_kipy_errors", lambda: (FakeApiError, FakeConnectionError, (BUSY,)))


def test_backend_meldet_fehlende_verbindung_und_verbindet_neu(kipy_errors):
    """@relation(ARCH-001, UR-011, scope=function)"""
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
    """@relation(ARCH-001, UR-011, scope=function)"""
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


def test_backend_merkt_sich_die_platine():
    """@relation(ARCH-001, scope=function)"""
    board = sample_board()
    board.name = "a.kicad_pcb"
    backend = backend_for(board)
    backend.dissolve(["unbekannt"], 0)
    assert backend.board_name == "a.kicad_pcb"


def test_items_of_the_board_by_id():
    """@relation(RTE-031, scope=function)"""
    tracks = [FakeBoard.item("A", uid="t1"), FakeBoard.item("B", uid="t2")]
    vias = [FakeBoard.item("A", uid="v1"), FakeBoard.item("B", uid="v2")]
    board = FakeBoard(tracks, vias)
    assert actions.find_items(board, ["t2", "v1", "missing"]) == [tracks[1], vias[0]]
    # The ids may come as an iterator and may repeat.
    assert actions.find_items(board, iter(["v2", "v2"])) == [vias[1]]
    # Without ids the function does not ask the board at all.
    assert actions.find_items(None, []) == []


# -- Colour theme -------------------------------------------------------------


def test_farben_lesen():
    """@relation(SIG-017, scope=function)"""
    assert kicad_theme.parse_color("rgb(200, 52, 52)") == (200, 52, 52)
    assert kicad_theme.parse_color("rgba(0, 16, 35, 1.000)") == (0, 16, 35)
    assert kicad_theme.parse_color("unsinn") is None
    assert kicad_theme.parse_color(None) is None


def test_farbschema_des_nutzers(tmp_path):
    """@relation(SIG-017, scope=function)"""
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
    """@relation(SIG-017, scope=function)"""
    assert kicad_theme.load_theme(None) == kicad_theme.Theme()
    (tmp_path / "pcbnew.json").write_text("{kaputt")
    assert kicad_theme.load_theme(tmp_path) == kicad_theme.Theme()


def test_einstellungsverzeichnis_aus_pluginpfad():
    """@relation(SIG-017, scope=function)"""
    path = kicad_theme.config_dir_from_settings_path("/home/x/.config/kicad/10.0/plugins/com.example")
    assert path == Path("/home/x/.config/kicad/10.0")
    assert kicad_theme.config_dir_from_settings_path("/irgendwo/anders") is None
    assert kicad_theme.config_dir_from_settings_path(None) is None


def test_namen_wie_kicad_sie_anzeigt():
    """@relation(SIG-013, scope=function)"""
    assert signal_list.display_name("/VPP{slash}MCLR") == "/VPP/MCLR"
    assert signal_list.display_name("GND") == "GND"
    assert signal_list.matches(row("/VPP{slash}MCLR"), "vpp/m")


# -- Visible rows -------------------------------------------------------------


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
    """@relation(SIG-030, scope=function)"""
    table = table_with(*sample_rows())
    assert table.visible_names() == ["D2", "D10", "GND", "NC1"]
    assert table.sort_by(signal_list.SORT_NAME)
    assert (table.ascending, table.visible_names()) == (False, ["NC1", "GND", "D10", "D2"])


def test_tabelle_haelt_einzelne_netze_in_beiden_richtungen_am_ende():
    """@relation(SIG-031, scope=function)"""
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
    """@relation(SIG-032, scope=function)"""
    table = table_with(*sample_rows())
    assert table.set_search("d1")
    assert table.visible_names() == ["D10"]
    assert not table.set_search("D1 ")
    assert len(table.rows()) == 4


def test_haekchen_bleiben_am_netz():
    """@relation(SIG-012, scope=function)"""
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


# -- wxPython available? ------------------------------------------------------


def test_hinweis_wenn_wxpython_fehlt(monkeypatch, capsys):
    """@relation(ARCH-018, scope=function)"""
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


def test_abgetrennte_pads_einer_flaeche_stehen_im_hinweis():
    """@relation(RK-034, scope=function)"""
    assert route_messages.cut_hint(actions.RouteSummary()) == ""
    assert route_messages.violation_hint(actions.RouteSummary()) == ""
    pads = [{"pad": "p1", "component": "C1", "pin": "2"}, {"pad": "p2", "component": "U3", "pin": "7"}]
    result = actions.RouteSummary(
        crossed_zones=["GND"],
        cut_zones=[{"net": "GND", "zone": "", "layer": "F.Cu", "pads": pads}],
    )
    assert "GND auf F.Cu: C1.2, U3.7" in route_messages.cut_hint(result)
    hint = route_messages.zone_hint(result)
    assert hint.startswith("Neue Leiterbahnen laufen durch")
    assert hint.endswith("GND auf F.Cu: C1.2, U3.7")
    # The warning appears also without a crossed zone.
    result.crossed_zones = []
    assert route_messages.zone_hint(result).startswith("Achtung: Nach dem Füllen")


def test_verworfenes_routing_meldet_keine_flaechen():
    """@relation(RK-033, scope=function)"""
    solved = {
        "tracks": [{"net": "A"}],
        "vias": [],
        "nets": [{"name": "A", "tracks": 1, "vias": 0}],
        "crossed_zones": ["GND"],
        "cut_zones": [{"net": "GND", "zone": "", "layer": "F.Cu", "pads": []}],
    }
    assert actions.apply_choice(solved, actions.RESTORE) == 1
    assert solved["crossed_zones"] == [] and solved["cut_zones"] == []


def shoved(**extra):
    """Result of the core for which copper of FERTIG gave way."""
    result = solved(tracks=4, vias=0)
    result.update({"removed_tracks": ["t1"], "removed_vias": ["v1"], "shoved": ["FERTIG"], "locked_in_way": []})
    result.update(extra)
    return result


def shove_board():
    return FakeBoard(
        tracks=[FakeBoard.item("FERTIG", uid="t1"), FakeBoard.item("FERTIG", uid="t2")],
        vias=[FakeBoard.item("FERTIG", uid="v1")],
    )


def test_schieben_entfernt_und_verlegt_in_einem_undo_schritt():
    """@relation(RTE-031, RTE-040, scope=function)"""
    board = shove_board()
    result = route(board, ["KURZ"], shoved())
    assert board.log == ["begin", ("remove", 2), ("create", 4), ("push", "commit", "DiggerRouter: KURZ routen")]
    assert [item.id.value for item in board.tracks] == ["t2"] and board.vias == []
    assert (result.moved, result.shoved) == (2, ["FERTIG"])
    assert route_messages.route_summary(result) == (
        "KURZ geroutet: 4 Leiterbahnen verlegt. Dafür 2 vorhandene Elemente von FERTIG neu verlegt. "
        "Rückgängig mit Strg+Z im PCB-Editor."
    )


def test_schieben_ohne_das_element_der_platine_verlegt_nichts():
    """@relation(RTE-031, scope=function)"""
    board = shove_board()
    with pytest.raises(actions.BoardChanged):
        route(board, ["KURZ"], shoved(removed_tracks=["weg"]))
    assert board.log == []


def route_locked(answer, asked):
    """Routes with a core that has a locked item in its way without permission."""
    seen = []

    def solve(model, todo, options):
        seen.append(options)
        if options.get("shove_locked"):
            return shoved(removed_tracks=["t1"], removed_vias=[])
        result = solved(tracks=1, vias=0, open_nets=["KURZ"])
        result["nets"] = result["nets"][:1]
        result["locked_in_way"] = ["t1"]
        return result

    def unlock(count):
        asked.append(count)
        return answer

    board = shove_board()
    result = actions.route(
        board,
        ["KURZ"],
        read=lambda board: {"model": True},
        status=lambda model: STATUS,
        solve=solve,
        build=lambda board, solved: ["item"] * len(solved["tracks"]),
        options=lambda board, model: {"level": "shove"},
        unlock=unlock,
    )
    return board, result, seen


def test_gesperrtes_weicht_erst_nach_der_rueckfrage():
    """@relation(RTE-035, scope=function)"""
    asked = []
    board, result, seen = route_locked(True, asked)
    assert asked == [1]
    assert seen == [{"level": "shove"}, {"level": "shove", "shove_locked": True}]
    assert ("remove", 1) in board.log
    assert result.incomplete == [] and result.locked_in_way == 0


def test_gesperrtes_bleibt_ohne_zustimmung_liegen():
    """@relation(RTE-035, scope=function)"""
    asked = []
    board, result, seen = route_locked(False, asked)
    assert asked == [1] and len(seen) == 1
    assert board.log == ["begin", ("create", 1), ("push", "commit", "DiggerRouter: KURZ routen")]
    assert result.locked_in_way == 1
    assert "1 gesperrtes Element ist im Weg und blieb liegen." in route_messages.route_summary(result)
    assert "gesperrte" in route_messages.locked_question(1) and "3 gesperrte" in route_messages.locked_question(3)


def test_abbruch_nach_dem_schieben_kennt_kein_einzelnes_netz():
    """@relation(RTE-042, scope=function)"""
    # RTE-042: if copper gave way, the nets depend on each other.
    state = cancelled()
    state.update({"removed_tracks": ["t1"], "removed_vias": [], "shoved": ["FERTIG"]})
    assert actions.cancelled_state(state).active is None
    assert actions.apply_choice(state, actions.DROP_ACTIVE) == 0
    assert actions.apply_choice(state, actions.RESTORE) == 4
    assert (state["removed_tracks"], state["shoved"]) == ([], [])


def dissolved():
    """Result of the core: FERTIG was not chosen, was ripped up and stays open."""
    result = shoved(dissolved=["FERTIG"])
    result["nets"].append({"name": "FERTIG", "complete": False, "open": [connection("U1", "3", "U2", "4")]})
    return result


def test_aufgeloestes_netz_steht_in_der_rueckmeldung():
    """@relation(RTE-032, RTE-034, scope=function)"""
    result = route(shove_board(), ["KURZ"], dissolved())
    assert result.incomplete == []
    assert [net["name"] for net in result.reopened] == ["FERTIG"]
    text = route_messages.route_summary(result)
    assert text.startswith("KURZ geroutet: 4 Leiterbahnen verlegt.")
    # The text does not claim that the ripped-up copper is in place again.
    assert "Dafür 2 vorhandene Elemente von FERTIG entfernt und die Netze neu geroutet." in text
    assert "neu verlegt" not in text
    assert "neu geroutet. Aufgelöst und nicht wieder vollständig verbunden: FERTIG." in text
    assert "U1.3 – U2.4" in route_messages.open_connections([*result.incomplete, *result.reopened])


def test_zustand_vor_dem_routen_nach_dem_aufloesen():
    """@relation(RTE-042, scope=function)"""
    # RTE-042: what was ripped up then also stays where it was.
    state = dissolved()
    state["extra"] = ["FERTIG"]
    actions.apply_choice(state, actions.RESTORE)
    assert state["dissolved"] == [] and [net["name"] for net in state["nets"]] == ["KURZ"]


def test_rueckfrage_behaelt_die_stufe_aufloesen():
    """@relation(RTE-035, scope=function)"""
    # RTE-035: after the yes the routing runs once more with the same level.
    seen = []

    def solve(model, todo, options):
        seen.append(options)
        result = solved(tracks=1, vias=0)
        result["locked_in_way"] = [] if options.get("shove_locked") else ["t1"]
        return result

    actions.route(
        FakeBoard(),
        ["KURZ"],
        read=lambda board: {"model": True},
        status=lambda model: STATUS,
        solve=solve,
        build=lambda board, solved: ["item"],
        options=lambda board, model: {"level": "dissolve"},
        unlock=lambda count: True,
    )
    assert seen[1] == {"level": "dissolve", "shove_locked": True}


def test_einstellungsverzeichnis_auch_mit_kicad_9():
    """@relation(ARCH-007, scope=function)"""
    # ARCH-007: KiCad 9 rejects the identifier with dots and accepts only
    # names without a dot. The directory then follows from the neighbour.
    from diggerrouter.kicad_backend import settings_path_from

    def kicad_10(identifier):
        return f"/home/u/.config/kicad/10.0/plugins/{identifier}"

    def kicad_9(identifier):
        if "." in identifier:
            raise RuntimeError("plugin identifier is invalid")
        return f"/home/u/.config/kicad/9.0/plugins/{identifier}"

    def offline(identifier):
        raise RuntimeError("keine Verbindung")

    assert settings_path_from(kicad_10, "com.example.plugin") == "/home/u/.config/kicad/10.0/plugins/com.example.plugin"
    assert settings_path_from(kicad_9, "com.example.plugin") == "/home/u/.config/kicad/9.0/plugins/com.example.plugin"
    assert settings_path_from(offline, "com.example.plugin") is None
    # If KiCad does not answer, the plugin does not ask a second time.
    asked = []

    def silent(identifier):
        asked.append(identifier)
        raise TimeoutError("timed out")

    assert settings_path_from(silent, "com.example.plugin") is None
    assert asked == ["com.example.plugin"]


def test_ausgaben_zeigt_kicad_erst_ab_10_0_1():
    """@relation(ARCH-007, scope=function)"""
    # ARCH-007: before that a window of its own is needed.
    from diggerrouter.kicad_backend import shows_plugin_output

    assert not shows_plugin_output((9, 0, 9))
    assert not shows_plugin_output((10, 0, 0))
    assert shows_plugin_output((10, 0, 1))
    assert shows_plugin_output((11, 0, 0))
    assert not shows_plugin_output(None)


def test_hinweis_auf_vorhandene_regelverletzungen():
    """@relation(RK-074, scope=function)"""
    violation = {
        "kind": "clearance",
        "a": {"kind": "pad", "id": "R1.1", "net": "/A{slash}B"},
        "b": {"kind": "track", "id": "0815", "net": "GND"},
        "layer": "F.Cu",
        "clearance": 200_000,
    }
    solved = {
        "tracks": [],
        "vias": [],
        "nets": [{"name": "X", "complete": True, "open": []}],
        "end": "complete",
        "existing_violations": [violation],
    }
    result = actions.route(
        object(),
        ["X"],
        read=lambda board: {},
        status=lambda model: [{"name": "X", "state": "unrouted", "min_length": 1}],
        solve=lambda model, todo, options: solved,
    )
    assert result.existing_violations == [violation]
    hint = route_messages.violation_hint(result, signal_list.display_name)
    assert "schon vor dem Routen 1 Stelle, an der" in hint
    assert "Pad R1.1 (/A/B) und Leiterbahn (GND) auf F.Cu, verlangt sind 0,2 mm" in hint
    # The hint is with the other hints after routing.
    assert route_messages.zone_hint(result, signal_list.display_name) == hint
    result.crossed_zones = ["GND"]
    assert route_messages.zone_hint(result).endswith(route_messages.violation_hint(result))
    edge = {"kind": "edge", "a": {"kind": "via", "id": "4711", "net": "GND"}, "b": None, "layer": "F.Cu", "clearance": 500_000}
    hint = route_messages.violation_hint(actions.RouteSummary(existing_violations=[edge]))
    assert "Via (GND) und Platinenrand auf F.Cu, verlangt sind 0,5 mm" in hint
    # Equal lines appear once, every place is counted.
    same = route_messages.violation_hint(actions.RouteSummary(existing_violations=[violation] * 7))
    assert "7 Stellen, an denen" in same and same.count("Pad R1.1") == 1 and not same.endswith("…")
    varied = [{**violation, "layer": f"In{i}.Cu"} for i in range(7)]
    hint = route_messages.violation_hint(actions.RouteSummary(existing_violations=varied))
    assert hint.endswith("…") and hint.count("Pad R1.1") == 5
    # Without a required clearance the copper touches: a short circuit.
    short = route_messages.violation_hint(actions.RouteSummary(existing_violations=[{**violation, "clearance": 0}]))
    assert "auf F.Cu, das Kupfer berührt sich" in short


def test_tooltip_mit_den_bauteilen_des_netzes():
    """@relation(SIG-023, SIG-025, SIG-026, scope=function)"""
    status = {
        "name": "GND",
        "endpoints": 5,
        "connected": 0,
        "state": "unrouted",
        "min_length": 1,
        "routed_length": 0,
        "pads": [["U1", "7"], ["R10", "1"], ["U1", "10"], ["R2", "2"], ["U1", "3"]],
    }
    (row,) = signal_list.rows_from_status([status])
    # SIG-025: every component once, with the numbers of its pads, numbers by their
    # value.
    assert signal_list.component_tooltip(row) == "R2 (2)\nR10 (1)\nU1 (3, 7, 10)"
    # Pads with letters (BGA) and a pad without a component.
    (bga,) = signal_list.rows_from_status([{**status, "pads": [["U2", "B10"], ["U2", "A2"], ["U2", "B2"], ["", "1"]]}])
    assert signal_list.component_tooltip(bga) == "? (1)\nU2 (A2, B2, B10)"
    # If two pads of a component carry the same number, it appears once.
    (twice,) = signal_list.rows_from_status([{**status, "pads": [["SW1", "2"], ["SW1", "2"], ["SW1", "1"]]}])
    assert signal_list.component_tooltip(twice) == "SW1 (1, 2)"
    # SIG-026: of more than 20 components the first 20 and the number of the remaining
    # ones. The board delivers them in another order: sorting comes first, then
    # truncation.
    many = [[f"C{i}", "1"] for i in range(77, 0, -1)]
    (big,) = signal_list.rows_from_status([{**status, "pads": many}])
    lines = signal_list.component_tooltip(big).split("\n")
    assert lines[:2] == ["C1 (1)", "C2 (1)"] and lines[19] == "C20 (1)"
    assert lines[20:] == ["… und 57 weitere"]
    (exact,) = signal_list.rows_from_status([{**status, "pads": many[:20]}])
    assert len(signal_list.component_tooltip(exact).split("\n")) == 20
    # An older state without the value yields no tooltip.
    (old,) = signal_list.rows_from_status([{k: v for k, v in status.items() if k != "pads"}])
    assert signal_list.component_tooltip(old) == ""


def test_tooltip_mit_den_lagen_des_netzes():
    """@relation(SIG-028, SIG-029, scope=function)"""
    status = {
        "name": "GND",
        "endpoints": 2,
        "connected": 2,
        "state": "routed",
        "min_length": 1,
        "routed_length": 16_150_000,
        "layers": [
            {"name": "F.Cu", "length": 12_400_000},
            {"name": "In2.Cu", "length": 3_050_000},
            {"name": "B.Cu", "length": 700_000},
        ],
    }
    (row,) = signal_list.rows_from_status([status])
    # SIG-029: name of the layer and length, in the order of the stackup.
    assert signal_list.layer_tooltip(row) == "F.Cu: 12,40 mm\nIn2.Cu: 3,05 mm\nB.Cu: 0,70 mm"
    assert sum(length for _, length in row.layers) == row.routed_length
    # Without a track there is no tooltip.
    (empty,) = signal_list.rows_from_status([{**status, "layers": [], "routed_length": 0}])
    assert signal_list.layer_tooltip(empty) == ""
