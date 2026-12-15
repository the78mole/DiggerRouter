"""Runs the queries and actions of the signal list in the background, so that
the window stays responsive while KiCad or the routing core work.

@relation(SIG-006, scope=file)
"""

from __future__ import annotations

import queue
import threading
import time
from dataclasses import dataclass
from typing import TYPE_CHECKING, Callable, Protocol

import wx

from . import actions, signal_list
from .actions import DissolveResult, RouteSummary
from .i18n import tr
from .kicad_backend import BackendBusy, BackendNoBoard, BackendUnavailable

if TYPE_CHECKING:
    from .signal_window import SignalListWindow


class Backend(Protocol):
    """Access to the board. Runs in the worker thread."""

    def status(self) -> list[dict]:
        """Routing state per net as the core delivers it."""

    def route(
        self,
        nets: list[str],
        board_name: str | None = None,
        *,
        progress: Callable[[dict], None] | None = None,
        cancel: threading.Event | None = None,
        decide: Callable[[actions.CancelledState], str] | None = None,
        unlock: Callable[[int], bool] | None = None,
    ) -> RouteSummary:
        """Adds the missing connections of the nets on the named board.

        ``progress`` receives the state before every net, ``cancel`` cancels,
        ``decide`` asks after a cancellation what happens to what was laid.
        ``unlock`` asks whether locked items may give way (RTE-035).

        @relation(RTE-035, scope=function)
        """

    def dissolve(self, nets: list[str], allow_locked: int) -> DissolveResult | int:
        """Rips up the nets.

        ``allow_locked`` is the number of locked items whose deletion the user
        has confirmed. If more are affected, the function deletes nothing and
        returns the current number (RTE-007).

        @relation(RTE-007, scope=function)
        """


@dataclass
class Failure:
    message: str
    #: KiCad cannot be reached (as opposed to busy or error).
    unavailable: bool = False
    #: KiCad is running but has no board open.
    no_board: bool = False


def failure_from(error: Exception) -> Failure:
    if isinstance(error, BackendUnavailable):
        return Failure(tr("KiCad is not reachable."), unavailable=True)
    if isinstance(error, BackendNoBoard):
        return Failure(tr("No board is open in KiCad."), no_board=True)
    if isinstance(error, BackendBusy):
        return Failure(tr("KiCad is busy."))
    return Failure(str(error) or type(error).__name__)


class WindowWorker:
    """Runs queries and actions one after the other in a thread of its own.

    Results go back to the window with ``wx.CallAfter``.
    """

    def __init__(self, backend: Backend, window: "SignalListWindow"):
        self._backend = backend
        self._window = window
        self._jobs: queue.Queue = queue.Queue()
        self._refresh_pending = False
        self._stopped = False
        self._thread = threading.Thread(target=self._run, name="diggerrouter-kicad", daemon=True)
        self._thread.start()

    def refresh(self) -> None:
        if not self._refresh_pending:
            self._refresh_pending = True
            self._jobs.put(self._refresh)

    def dissolve(self, nets: list[str], allow_locked: int) -> None:
        self._jobs.put(lambda: self._dissolve(list(nets), allow_locked))

    def route(self, nets: list[str], board: object = None, cancel: threading.Event | None = None) -> None:
        self._jobs.put(lambda: self._route(list(nets), board, cancel))

    def context(self, board: object = None, deliver: Callable | None = None) -> None:
        """Fetches layers, net classes and settings of the board and passes them to
        ``deliver``."""
        self._jobs.put(lambda: self._context(board, deliver or self._window.on_context))

    def stop(self) -> None:
        """Waits until the running task has ended and ends the thread."""
        self._stopped = True
        self._jobs.put(None)
        self._thread.join()

    def _run(self) -> None:
        while True:
            job = self._jobs.get()
            if job is None:
                return
            if not self._stopped:
                job()

    def _deliver(self, function: Callable, *args) -> None:
        if not self._stopped:
            wx.CallAfter(self._call, function, *args)

    def _call(self, function: Callable, *args) -> None:
        if not self._stopped:
            function(*args)

    def _refresh(self) -> None:
        self._refresh_pending = False
        started = time.monotonic()
        try:
            rows = signal_list.rows_from_status(self._backend.status())
        except Exception as error:  # noqa: BLE001 - every cause is displayed
            self._deliver(self._window.on_refresh_failed, failure_from(error))
            return
        board = getattr(self._backend, "board_name", None)
        self._deliver(self._window.on_refreshed, rows, time.monotonic() - started, board)

    def _context(self, board: object, deliver: Callable) -> None:
        try:
            context = self._backend.settings_context()
            # The settings belong to the board that the list shows.
            if board is not None and getattr(self._backend, "board_name", board) != board:
                raise actions.BoardChanged(
                    tr("A different board is open in KiCad in the meantime. Please open the settings again.")
                )
        except Exception as error:  # noqa: BLE001
            self._deliver(self._window.on_context_failed, failure_from(error))
            return
        self._deliver(deliver, context)

    def _dissolve(self, nets: list[str], allow_locked: int) -> None:
        try:
            result = self._backend.dissolve(nets, allow_locked)
        except Exception as error:  # noqa: BLE001
            self._deliver(self._window.on_action_failed, failure_from(error), "dissolve")
            return
        if isinstance(result, int):
            self._deliver(self._window.on_confirmation_needed, nets, result)
        else:
            self._deliver(self._window.on_dissolved, result)

    def _decide(self, state: actions.CancelledState) -> str:
        """Lets the window ask and waits for the answer (RTE-042).

        @relation(RTE-042, scope=function)
        """
        # Once the window is closed it can no longer ask: then everything
        # stays.
        return self._ask_window(self._window.on_cancel_decision, state, actions.KEEP)

    def _unlock(self, count: int) -> bool:
        """Asks whether locked items may give way (RTE-035). Without an answer: no.

        @relation(RTE-035, scope=function)
        """
        return self._ask_window(self._window.on_locked_in_way, count, False)

    def _ask_window(self, ask: Callable, subject: object, default):
        reply: queue.Queue = queue.Queue()
        self._deliver(ask, subject, reply.put)
        while not self._stopped:
            try:
                return reply.get(timeout=0.2)
            except queue.Empty:
                continue
        return default

    def _route(self, nets: list[str], board: object, cancel: threading.Event | None) -> None:
        try:
            result = self._backend.route(
                nets,
                board,
                progress=lambda event: self._deliver(self._window.on_route_progress, event),
                cancel=cancel,
                decide=self._decide,
                unlock=self._unlock,
            )
        except Exception as error:  # noqa: BLE001
            self._deliver(self._window.on_action_failed, failure_from(error), "route")
            return
        self._deliver(self._window.on_routed, result)
