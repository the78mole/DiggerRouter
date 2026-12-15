"""Window "Signal list": all nets of the board with their routing state.

The plugin runs as a process of its own next to KiCad. The window is thereby
non-modal by itself, stays open and can be moved freely (SIG-001 to SIG-003).
All access to KiCad runs in a thread of its own so that the window stays
usable (SIG-006). The IPC API reports no changes, the window therefore queries
the board anew at short intervals (SIG-004).

The user interface uses wxPython like KiCad itself. What gets by without a
user interface is in ``signal_list.py``.

@relation(SIG-001, SIG-003, SIG-006, SIG-004, ARCH-017, scope=file)
"""

from __future__ import annotations

import json
import queue
import threading
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Callable, Protocol

import wx
import wx.dataview as dv

from . import actions, i18n, routing_options, signal_list
from .actions import DissolveResult, RouteResult
from .i18n import N_, tr
from .kicad_backend import BackendBusy, BackendNoBoard, BackendUnavailable
from .kicad_theme import Theme
from .signal_list import NetTable, Row

CHECK, NAME, PROGRESS, MIN_LENGTH, ROUTED_LENGTH, ROUTE, DISSOLVE = range(7)
#: Column headers. The display translates them with ``tr``.
HEADERS = ["", N_("Net"), N_("Connected"), N_("Minimal [mm]"), N_("Routed [mm]"), "", ""]

#: Columns by which a click on the column header sorts.
SORT_COLUMNS = {
    CHECK: signal_list.SORT_CHECK,
    NAME: signal_list.SORT_NAME,
    PROGRESS: signal_list.SORT_PROGRESS,
    MIN_LENGTH: signal_list.SORT_MIN_LENGTH,
    ROUTED_LENGTH: signal_list.SORT_ROUTED_LENGTH,
}

#: Shortest interval between two queries of the board in milliseconds.
MIN_POLL_MS = 1000
#: The pause is at least this many times as long as the query itself.
POLL_FACTOR = 4
#: After this many seconds without a connection to KiCad the window closes.
GIVE_UP_AFTER_S = 30.0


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
        decide: Callable[[actions.Cancelled], str] | None = None,
        unlock: Callable[[int], bool] | None = None,
    ) -> RouteResult:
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


class Worker:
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
            context = self._backend.routing_context()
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

    def _decide(self, state: actions.Cancelled) -> str:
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


def _colour(color: tuple) -> wx.Colour:
    return wx.Colour(*color)


def state_bitmaps(theme: Theme, size: int = 16) -> dict[str, wx.BitmapBundle]:
    """Symbol per routing state: empty, half and full circle (SIG-018).

    @relation(SIG-018, scope=function)
    """
    outline = wx.SystemSettings.GetColour(wx.SYS_COLOUR_WINDOWTEXT)
    fill = _colour(theme.copper_front)
    bitmaps = {}
    states = ((signal_list.SINGLE, None), (signal_list.UNROUTED, 0), (signal_list.PARTIAL, 1), (signal_list.ROUTED, 2))
    for state, share in states:
        bitmap = wx.Bitmap(size, size, 32)
        bitmap.UseAlpha()
        dc = wx.MemoryDC(bitmap)
        gc = wx.GraphicsContext.Create(dc)
        gc.SetAntialiasMode(wx.ANTIALIAS_DEFAULT)
        if share is not None:
            radius = size / 2 - 2
            centre = size / 2
            if share:
                gc.SetBrush(wx.Brush(fill))
                gc.SetPen(wx.TRANSPARENT_PEN)
                path = gc.CreatePath()
                if share == 2:
                    path.AddCircle(centre, centre, radius)
                else:
                    # Left half filled.
                    path.MoveToPoint(centre, centre - radius)
                    path.AddArc(centre, centre, radius, -1.5708, 1.5708, False)
                    path.CloseSubpath()
                gc.FillPath(path)
            gc.SetBrush(wx.TRANSPARENT_BRUSH)
            gc.SetPen(gc.CreatePen(wx.GraphicsPenInfo(fill if share == 2 else outline).Width(1.5)))
            gc.DrawEllipse(centre - radius, centre - radius, 2 * radius, 2 * radius)
        del gc
        dc.SelectObject(wx.NullBitmap)
        bitmaps[state] = wx.BitmapBundle.FromBitmap(bitmap)
    return bitmaps


class NetListModel(dv.DataViewIndexListModel):
    """Displays the visible rows of a ``NetTable`` in the list."""

    def __init__(self, table: NetTable, bitmaps: dict[str, wx.BitmapBundle], is_busy: Callable[[], bool]):
        """@relation(SIG-006, scope=function)"""
        super().__init__(0)
        self.table = table
        self._bitmaps = bitmaps
        self._is_busy = is_busy
        #: Is called after every change of a checkbox.
        self.on_check: Callable[[], None] = lambda: None
        #: The net that the plugin is routing right now (SIG-006).
        self.active: str | None = None

        self._shown: list[Row] = []
        self._shown_checked: list[bool] = []

    def refresh(self) -> None:
        """Brings the list up to the state of the visible rows.

        If the same nets are there in the same order, only single rows change.
        Selection and position of the list are then kept.
        """
        visible = list(self.table.visible)
        checked = [self.table.is_checked(row.name) for row in visible]
        if [row.name for row in visible] == [row.name for row in self._shown]:
            old = list(zip(self._shown, self._shown_checked))
            self._shown, self._shown_checked = visible, checked
            for index, state in enumerate(zip(visible, checked)):
                if state != old[index]:
                    self.RowChanged(index)
        else:
            self._shown, self._shown_checked = visible, checked
            self.Reset(len(visible))

    def row(self, index: int) -> Row | None:
        return self.table.visible[index] if 0 <= index < len(self.table.visible) else None

    # -- Interface of wxPython --------------------------------------------

    def GetColumnCount(self) -> int:  # noqa: N802
        return len(HEADERS)

    def GetColumnType(self, col: int) -> str:  # noqa: N802
        if col == CHECK:
            return "bool"
        if col == NAME:
            return "wxDataViewIconText"
        return "string"

    def GetCount(self) -> int:  # noqa: N802
        return len(self.table.visible)

    def GetValueByRow(self, index: int, col: int):  # noqa: N802
        row = self.row(index)
        if row is None:
            return False if col == CHECK else (dv.DataViewIconText("") if col == NAME else "")
        if col == CHECK:
            return self.table.is_checked(row.name)
        if col == NAME:
            name = signal_list.display_name(row.name)
            if row.name == self.active:
                name = f"▶ {name}"
            return dv.DataViewIconText(name, self._bitmaps[row.state])
        if col == PROGRESS:
            return f"{row.connected}/{row.endpoints}/{int(row.is_single)}"
        if col == MIN_LENGTH:
            return signal_list.format_length(row.min_length)
        if col == ROUTED_LENGTH:
            return signal_list.format_length(row.routed_length)
        if col == ROUTE:
            return "1" if row.can_route and not self._is_busy() else "0"
        return "1" if row.can_dissolve and not self._is_busy() else "0"

    def SetValueByRow(self, value, index: int, col: int) -> bool:  # noqa: N802
        row = self.row(index)
        if row is None or col != CHECK:
            return False
        self.table.set_checked([row.name], bool(value))
        if index < len(self._shown_checked):
            self._shown_checked[index] = bool(value)
        self.on_check()
        return True

    def GetAttrByRow(self, index: int, col: int, attr: dv.DataViewItemAttr) -> bool:  # noqa: N802
        """@relation(SIG-011, scope=function)"""
        row = self.row(index)
        if row is None:
            return False
        if row.is_single:
            # Nets with only one endpoint are greyed out (SIG-011).
            attr.SetColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
            return True
        if (row.state == signal_list.PARTIAL or row.name == self.active) and col == NAME:
            attr.SetBold(True)
            return True
        return False

    def set_active(self, name: str | None) -> None:
        """Marks the net that is being routed."""
        changed = {self.active, name}
        self.active = name
        for index, row in enumerate(self.table.visible):
            if row.name in changed:
                self.RowChanged(index)


class ProgressRenderer(dv.DataViewCustomRenderer):
    """Small progress bar with the label ``x/y`` (SIG-015 to SIG-017).

    @relation(SIG-015, SIG-016, SIG-017, scope=class)
    """

    def __init__(self, theme: Theme):
        super().__init__("string", dv.DATAVIEW_CELL_INERT, wx.ALIGN_CENTER)
        self._theme = theme
        self._value = "0/0/0"

    def SetValue(self, value) -> bool:  # noqa: N802
        self._value = str(value)
        return True

    def GetValue(self):  # noqa: N802
        return self._value

    def GetSize(self) -> wx.Size:  # noqa: N802
        return wx.Size(110, -1)

    def Render(self, rect: wx.Rect, dc: wx.DC, state: int) -> bool:  # noqa: N802
        try:
            connected, endpoints, single = (int(part) for part in self._value.split("/"))
        except ValueError:
            return True
        fraction = connected / endpoints if endpoints else 0.0
        bar = wx.Rect(rect.x + 2, rect.y + 2, max(rect.width - 4, 1), max(rect.height - 4, 1))
        fill = self._theme.copper_front
        background = self._theme.background
        text = self._theme.text
        if single:
            # Greyed out: blend colours towards the background of the list.
            base = wx.SystemSettings.GetColour(wx.SYS_COLOUR_LISTBOX)
            mix = lambda c: tuple(round(0.35 * a + 0.65 * b) for a, b in zip(c, base.Get()[:3]))  # noqa: E731
            fill, background, text = mix(fill), mix(background), mix(text)
        dc.SetPen(wx.TRANSPARENT_PEN)
        dc.SetBrush(wx.Brush(_colour(background)))
        dc.DrawRectangle(bar)
        # The bar grows from left to right.
        dc.SetBrush(wx.Brush(_colour(fill)))
        dc.DrawRectangle(bar.x, bar.y, round(bar.width * fraction), bar.height)
        dc.SetBrush(wx.TRANSPARENT_BRUSH)
        dc.SetPen(wx.Pen(_colour(fill)))
        dc.DrawRectangle(bar)
        label = f"{connected}/{endpoints}"
        dc.SetFont(dc.GetFont().Bold())
        dc.SetTextForeground(_colour(text))
        width, height = dc.GetTextExtent(label)
        dc.DrawText(label, bar.x + (bar.width - width) // 2, bar.y + (bar.height - height) // 2)
        return True


class ButtonRenderer(dv.DataViewCustomRenderer):
    """A button in every row (SIG-021, SIG-022).

    @relation(SIG-021, SIG-022, scope=class)
    """

    def __init__(self, label: str, on_click: Callable[[int], None], owner: dv.DataViewCtrl):
        super().__init__("string", dv.DATAVIEW_CELL_ACTIVATABLE, wx.ALIGN_CENTER)
        self._label = label
        self._on_click = on_click
        self._owner = owner
        self._enabled = False

    def SetValue(self, value) -> bool:  # noqa: N802
        self._enabled = str(value) == "1"
        return True

    def GetValue(self):  # noqa: N802
        return "1" if self._enabled else "0"

    def GetSize(self) -> wx.Size:  # noqa: N802
        width, height = self._owner.GetTextExtent(self._label)
        return wx.Size(width + 24, height + 8)

    def Render(self, rect: wx.Rect, dc: wx.DC, state: int) -> bool:  # noqa: N802
        button = wx.Rect(rect.x + 1, rect.y + 1, max(rect.width - 2, 1), max(rect.height - 2, 1))
        flags = 0 if self._enabled else wx.CONTROL_DISABLED
        wx.RendererNative.Get().DrawPushButton(self._owner, dc, button, flags)
        colour = wx.SYS_COLOUR_BTNTEXT if self._enabled else wx.SYS_COLOUR_GRAYTEXT
        dc.SetFont(self._owner.GetFont())
        dc.SetTextForeground(wx.SystemSettings.GetColour(colour))
        width, height = dc.GetTextExtent(self._label)
        dc.DrawText(self._label, button.x + (button.width - width) // 2, button.y + (button.height - height) // 2)
        return True

    def ActivateCell(self, cell, model, item, col, mouseEvent) -> bool:  # noqa: N802, N803
        row = model.GetRow(item)
        if model.GetValueByRow(row, col) != "1":
            return False
        # Act only after the event: the action can change the list.
        wx.CallAfter(self._on_click, row)
        return True


class Settings:
    """Size, position and "Keep on top" of the window in a file.

    @relation(SIG-008, scope=class)
    """

    def __init__(self, path: Path | str | None):
        self._path = Path(path) if path else None
        self._data: dict = {}
        if self._path is not None:
            try:
                data = json.loads(self._path.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                data = {}
            self._data = data if isinstance(data, dict) else {}

    def get(self, key: str, default=None):
        return self._data.get(key, default)

    def set(self, key: str, value) -> None:
        self._data[key] = value

    def save(self) -> None:
        if self._path is None:
            return
        try:
            self._path.parent.mkdir(parents=True, exist_ok=True)
            self._path.write_text(json.dumps(self._data, indent=2), encoding="utf-8")
        except OSError:
            pass  # Settings are not important enough for a message.


class SignalListWindow(wx.Frame):
    """The window with search field, list and the buttons for marked nets."""

    def __init__(
        self,
        backend: Backend,
        theme: Theme | None = None,
        settings: Settings | None = None,
        *,
        language_dir: Path | str | None = None,
        on_language: Callable[[], None] | None = None,
    ):
        """``language_dir`` is where the choice of the language is stored, ``on_language``
        opens the window anew after the language has changed.

        @relation(UR-011, SIG-042, scope=function)
        """
        self._settings = settings or Settings(None)
        self._language_dir = language_dir
        self._on_language = on_language
        on_top = bool(self._settings.get("on_top", True))
        style = wx.DEFAULT_FRAME_STYLE | (wx.STAY_ON_TOP if on_top else 0)
        super().__init__(None, title=tr("DiggerRouter: Signal list"), style=style)
        self._theme = theme or Theme()
        self._busy = False
        self._closing = False
        #: Cancels the running routing. ``None`` if none is running.
        self._cancel: threading.Event | None = None
        self._close_when_done = False
        self._unavailable_since: float | None = None
        #: Name of the board that list and checkboxes belong to.
        self._board: object = None

        panel = wx.Panel(self)
        self.table = NetTable()
        self.model = NetListModel(self.table, state_bitmaps(self._theme), lambda: self._busy)
        self.model.on_check = self._update_buttons

        self.search = wx.SearchCtrl(panel, style=wx.TE_PROCESS_ENTER)
        self.search.SetDescriptiveText(tr("Search nets"))
        self.search.ShowCancelButton(True)
        self.search.Bind(wx.EVT_TEXT, self._on_search)
        self.search.Bind(wx.EVT_SEARCHCTRL_CANCEL_BTN, lambda event: self.search.SetValue(""))

        self.on_top = wx.CheckBox(panel, label=tr("Keep on top"))
        self.on_top.SetToolTip(tr("The window stays visible above the PCB editor."))
        self.on_top.SetValue(on_top)
        self.on_top.Bind(wx.EVT_CHECKBOX, lambda event: self._apply_on_top(self.on_top.GetValue()))

        # @relation(SIG-042, scope=range_start)
        self.language = wx.Choice(
            panel, choices=[label or tr("Language: automatic") for _, label in i18n.CHOICES]
        )
        self.language.SetToolTip(
            tr(
                "Language of DiggerRouter. Automatic follows the language of KiCad, "
                "and the language of the system if KiCad follows it."
            )
        )
        choice = i18n.load_choice(language_dir)
        self.language.SetSelection([value for value, _ in i18n.CHOICES].index(choice))
        self.language.Bind(wx.EVT_CHOICE, lambda event: self.choose_language(self.language.GetSelection()))
        # @relation(SIG-042, scope=range_end)

        self.settings_button = wx.Button(panel, label=tr("Settings …"))
        self.settings_button.SetToolTip(tr("Layers, vias, net classes and limits for routing this board."))
        self.settings_button.Bind(wx.EVT_BUTTON, lambda event: self.open_settings())
        #: Without access to the board there is nothing to set.
        self._has_settings = hasattr(backend, "routing_context")
        self._settings_pending = False

        self.list = dv.DataViewCtrl(panel, style=dv.DV_ROW_LINES | dv.DV_MULTIPLE)
        self.list.AssociateModel(self.model)
        self._columns: dict[int, dv.DataViewColumn] = {}
        self._add_columns()
        self.list.Bind(dv.EVT_DATAVIEW_COLUMN_HEADER_CLICK, self._on_header_click)
        self.list.Bind(dv.EVT_DATAVIEW_ITEM_CONTEXT_MENU, self._on_context_menu)
        self.list.Bind(wx.EVT_MOTION, self._on_list_motion)
        self.list.Bind(wx.EVT_LEAVE_WINDOW, self._on_list_motion)
        self._tooltip = ""
        self._show_sort()

        self.select_all = wx.Button(panel, label=tr("select all"))
        self.select_none = wx.Button(panel, label=tr("select none"))
        self.route_checked = wx.Button(panel, label=tr("route"))
        self.route_checked.SetToolTip(
            tr("Adds the missing connections of the marked nets. Existing tracks stay.")
        )
        self.dissolve_checked = wx.Button(panel, label=tr("rip up"))
        self.dissolve_checked.SetToolTip(tr("Deletes all tracks and vias of the marked nets."))
        # @relation(SIG-033, SIG-034, scope=range_start)
        self.select_all.Bind(wx.EVT_BUTTON, lambda event: self.check(self.table.visible_names(), True))
        self.select_none.Bind(wx.EVT_BUTTON, lambda event: self.check(self.table.checked_names(), False))
        # @relation(SIG-033, SIG-034, scope=range_end)
        self.route_checked.Bind(wx.EVT_BUTTON, lambda event: self.route(self.table.checked_names()))
        self.dissolve_checked.Bind(wx.EVT_BUTTON, lambda event: self.dissolve(self.table.checked_names()))

        #: Feedback on the last action (UR-011), without line breaks of the display.
        self.last_message = ""
        self.message = wx.StaticText(panel, label="")
        self.message.Hide()
        self.cancel_button = wx.Button(panel, label=tr("Cancel routing"))
        self.cancel_button.SetToolTip(tr(
            "Cancels the running routing. After that the plugin asks what should stay.",
        ))
        self.cancel_button.Bind(wx.EVT_BUTTON, lambda event: self.cancel_routing())
        self.cancel_button.Hide()
        #: Overview of the nets or the reason why it is missing.
        self.status = wx.StaticText(panel, label=tr("Reading the board …"))

        top = wx.BoxSizer(wx.HORIZONTAL)
        top.Add(self.search, 1, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        top.Add(self.on_top, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        top.Add(self.language, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        top.Add(self.settings_button, 0, wx.ALIGN_CENTER_VERTICAL)
        bottom = wx.BoxSizer(wx.HORIZONTAL)
        bottom.Add(self.select_all, 0, wx.RIGHT, 6)
        bottom.Add(self.select_none, 0)
        bottom.AddStretchSpacer(1)
        bottom.Add(wx.StaticText(panel, label=tr("Marked nets:")), 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        bottom.Add(self.route_checked, 0, wx.RIGHT, 6)
        bottom.Add(self.dissolve_checked, 0)
        layout = wx.BoxSizer(wx.VERTICAL)
        layout.Add(top, 0, wx.EXPAND | wx.ALL, 8)
        layout.Add(self.list, 1, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        layout.Add(bottom, 0, wx.EXPAND | wx.ALL, 8)
        feedback = wx.BoxSizer(wx.HORIZONTAL)
        feedback.Add(self.message, 1, wx.ALIGN_CENTER_VERTICAL)
        feedback.Add(self.cancel_button, 0, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, 8)
        layout.Add(feedback, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        layout.Add(self.status, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        panel.SetSizer(layout)
        self._panel = panel

        self.SetSize(self.FromDIP(wx.Size(840, 560)))
        self._restore_geometry()

        self._timer = wx.Timer(self)
        self.Bind(wx.EVT_TIMER, lambda event: self._worker.refresh(), self._timer)
        self.Bind(wx.EVT_CLOSE, self._on_close)

        self._worker = Worker(backend, self)
        self._update_buttons()
        self._worker.refresh()

    # -- Layout ---------------------------------------------------------

    def _add_columns(self) -> None:
        dip = lambda width: self.FromDIP(width)  # noqa: E731
        add = self._columns.__setitem__
        add(CHECK, self.list.AppendToggleColumn("", CHECK, dv.DATAVIEW_CELL_ACTIVATABLE, dip(36), wx.ALIGN_CENTER))
        add(NAME, self.list.AppendIconTextColumn(tr(HEADERS[NAME]), NAME, width=dip(220)))
        progress = dv.DataViewColumn(
            tr(HEADERS[PROGRESS]), ProgressRenderer(self._theme), PROGRESS, dip(120), wx.ALIGN_CENTER
        )
        self.list.AppendColumn(progress)
        add(PROGRESS, progress)
        for col in (MIN_LENGTH, ROUTED_LENGTH):
            add(col, self.list.AppendTextColumn(tr(HEADERS[col]), col, width=dip(110), align=wx.ALIGN_RIGHT))
        route = ButtonRenderer(tr("route"), self._on_row_route, self.list)
        dissolve = ButtonRenderer(tr("rip up"), self._on_row_dissolve, self.list)
        for col, renderer in ((ROUTE, route), (DISSOLVE, dissolve)):
            column = dv.DataViewColumn("", renderer, col, dip(90), wx.ALIGN_CENTER, 0)
            self.list.AppendColumn(column)
            add(col, column)

    def _show_sort(self) -> None:
        """Shows column and direction of the sorting in the column header."""
        for col, key in SORT_COLUMNS.items():
            title = tr(HEADERS[col])
            if key == self.table.sort_column:
                title = f"{title} {'▲' if self.table.ascending else '▼'}".strip()
            self._columns[col].SetTitle(title)

    # -- Settings ---------------------------------------------------------

    def _restore_geometry(self) -> None:
        geometry = self._settings.get("geometry")
        if isinstance(geometry, list) and len(geometry) == 4 and all(isinstance(v, int) for v in geometry):
            rect = wx.Rect(*geometry)
            # Apply only if the window still lies on a screen.
            if rect.width > 200 and rect.height > 150 and wx.Display.GetFromPoint(rect.GetTopLeft()) != wx.NOT_FOUND:
                self.SetSize(rect)
                return
        self.CentreOnScreen()

    def _apply_on_top(self, on_top: bool) -> None:
        style = self.GetWindowStyle()
        self.SetWindowStyle(style | wx.STAY_ON_TOP if on_top else style & ~wx.STAY_ON_TOP)

    def _on_close(self, event: wx.CloseEvent) -> None:
        """@relation(RTE-042, scope=function)"""
        if self._closing:
            return
        if self._cancel is not None and event.CanVeto():
            # First end the routing and ask what shall stay (RTE-042).
            event.Veto()
            self._close_when_done = True
            self.cancel_routing()
            return
        if self._cancel is not None:
            self._cancel.set()
        self._closing = True
        if not self.IsIconized() and not self.IsMaximized():
            self._settings.set("geometry", list(self.GetRect().Get()))
        self._settings.set("on_top", self.on_top.GetValue())
        self._settings.save()
        self._timer.Stop()
        # The window disappears at once. It is destroyed only when the running
        # query or action in KiCad has ended.
        self.Hide()
        self._worker.stop()
        self.Destroy()

    # -- List -------------------------------------------------------------

    def _refresh_list(self) -> None:
        self.model.refresh()
        self._update_buttons()
        self._update_tooltip()

    # -- Tooltips -------------------------------------------------------

    def tooltip_at(self, point: wx.Point) -> str:
        """The text of the tooltip at a place of the list, empty without a
        tooltip.

        Over the name of the net its components appear (SIG-023), over the
        routed length the layers of its tracks (SIG-028). Over the other
        columns there is no tooltip (SIG-024). The text comes from the same
        row that the list shows (SIG-027).

        @relation(SIG-023, SIG-024, SIG-027, SIG-028, scope=function)
        """
        item, column = self.list.HitTest(point)
        if column is None or not item.IsOk():
            return ""
        row = self.model.row(self.model.GetRow(item))
        if row is None:
            return ""
        col = column.GetModelColumn()
        if col == NAME:
            return signal_list.component_tooltip(row)
        if col == ROUTED_LENGTH:
            return signal_list.layer_tooltip(row)
        return ""

    def _on_list_motion(self, event: wx.MouseEvent) -> None:
        event.Skip()
        self._update_tooltip(leaving=event.Leaving())

    def _update_tooltip(self, point: wx.Point | None = None, leaving: bool = False) -> None:
        """Shows the tooltip for the place of the mouse pointer.

        The place comes from the screen and not from the event: its
        coordinates count with or without the column header depending on the
        platform.
        """
        if point is None:
            point = self.list.ScreenToClient(wx.GetMousePosition())
        text = "" if leaving else self.tooltip_at(point)
        if text == self._tooltip:
            return
        self._tooltip = text
        # First remove, anew in the next pass: otherwise the tooltip of
        # another row would stay at its old place with new text.
        self.list.UnsetToolTip()
        if text:
            wx.CallAfter(self._arm_tooltip, text)

    def _arm_tooltip(self, text: str) -> None:
        if self and text == self._tooltip:
            self.list.SetToolTip(text)

    def _on_search(self, event: wx.CommandEvent) -> None:
        if self.table.set_search(self.search.GetValue()):
            self._refresh_list()

    def _on_header_click(self, event: dv.DataViewEvent) -> None:
        column = event.GetDataViewColumn()
        key = SORT_COLUMNS.get(column.GetModelColumn()) if column else None
        if key is not None:
            self.sort_by(key)

    def sort_by(self, key: str, ascending: bool | None = None) -> None:
        self.table.sort_by(key, ascending)
        self._show_sort()
        self._refresh_list()

    def check(self, names: list[str], checked: bool) -> None:
        self.table.set_checked(names, checked)
        self._refresh_list()

    def _on_row_route(self, index: int) -> None:
        row = self.model.row(index)
        if row is not None:
            self.route([row.name])

    def _on_row_dissolve(self, index: int) -> None:
        row = self.model.row(index)
        if row is not None:
            self.dissolve([row.name])

    # -- Update -----------------------------------------------------------

    def on_refreshed(self, rows: list, duration: float, board: object = None) -> None:
        self._unavailable_since = None
        if board != self._board:
            # Another board: checkboxes do not apply to its nets.
            self._board = board
            self.table.clear_checked()
        self.table.set_rows(rows)
        self.model.refresh()
        self._update_tooltip()
        self.status.SetLabel(signal_list.summary(rows))
        self._update_buttons()
        self._timer.StartOnce(max(MIN_POLL_MS, round(duration * 1000 * POLL_FACTOR)))

    def on_refresh_failed(self, failure: Failure) -> None:
        if failure.no_board:
            self._unavailable_since = None
            self._board = None
            self.table.set_rows([])
            self._refresh_list()
            self.status.SetLabel(failure.message)
            self._timer.StartOnce(MIN_POLL_MS)
            return
        if failure.unavailable:
            now = time.monotonic()
            if self._unavailable_since is None:
                self._unavailable_since = now
            elif now - self._unavailable_since > GIVE_UP_AFTER_S:
                # KiCad has ended: the window has nothing left to display.
                self.Close()
                return
        text = failure.message
        if self.table.rows():
            text += tr(" The list shows the last known state.")
        self.status.SetLabel(text)
        self._timer.StartOnce(MIN_POLL_MS)

    # -- Actions ----------------------------------------------------------

    def _set_message(self, text: str) -> None:
        self.last_message = text
        self.message.SetLabel(text)
        self.cancel_button.Show(self._cancel is not None)
        # Wrap long messages instead of cutting them off at the edge.
        reserved = self.cancel_button.GetBestSize().width + self.FromDIP(8) if self._cancel is not None else 0
        self.message.Wrap(max(self._panel.GetClientSize().width - 2 * self.FromDIP(8) - reserved, 100))
        self.message.Show(bool(text))
        self._panel.Layout()

    def _set_busy(self, busy: bool, text: str = "") -> None:
        self._busy = busy
        self._set_message(text)
        self._update_buttons()
        # The buttons in the rows depend on whether an action is running right
        # now.
        for index in range(len(self.table.visible)):
            self.model.RowValueChanged(index, ROUTE)
            self.model.RowValueChanged(index, DISSOLVE)

    def _update_buttons(self) -> None:
        checked = self.table.checked_rows()
        self.route_checked.Enable(not self._busy and any(row.can_route for row in checked))
        self.dissolve_checked.Enable(not self._busy and any(row.can_dissolve for row in checked))
        self.select_all.Enable(bool(self.table.visible))
        self.select_none.Enable(bool(checked))
        self.settings_button.Enable(self._has_settings and not self._busy and not self._settings_pending)
        # During an action the window cannot be opened anew.
        self.language.Enable(not self._busy)

    def choose_language(self, index: int) -> None:
        """Stores the chosen language and shows the window in it (SIG-042).

        @relation(SIG-042, scope=function)
        """
        if self._busy:
            return
        choice = i18n.CHOICES[index][0]
        i18n.save_choice(self._language_dir, choice)
        language = i18n.resolve(choice, i18n.config_dir_of(self._language_dir))
        if language == i18n.language():
            return
        i18n.set_language(language)
        if self._on_language is not None:
            self._on_language()
        else:
            self._set_message(tr("The window shows the new language when it is opened again."))

    def open_settings(self) -> None:
        """Opens the "Settings" window for the open board (UR-012).

        @relation(UR-012, scope=function)
        """
        if self._busy or self._settings_pending or not self._has_settings:
            return
        self._settings_pending = True
        self._update_buttons()
        self._worker.context(self._board)

    def on_context(self, context) -> None:
        self._settings_pending = False
        self._update_buttons()
        if context.path is None:
            self._show_info(
                tr("Settings"),
                tr(
                    "The board does not belong to a saved project. Please save the project in "
                    "KiCad, then settings can be stored for it.",
                ),
            )
            return
        options = self._edit_options(context)
        if options is None:
            return
        # While the window was open the user can have changed the board: the
        # inputs belong to the project for which the window showed them.
        self._settings_pending = True
        self._update_buttons()
        self._worker.context(self._board, lambda fresh: self._save_options(context.path, fresh, options))

    def _save_options(self, path, context, options: routing_options.RoutingOptions) -> None:
        self._settings_pending = False
        self._update_buttons()
        if context.path != path:
            self._show_info(
                tr("Settings"),
                tr("The board has changed in the meantime. The settings are not saved."),
            )
            return
        try:
            routing_options.save(context.path, options)
        except OSError as error:
            self._show_error(tr("Settings not saved"), f"{context.path}: {error}")
            return
        self._set_message(tr(
            "Settings saved in {file}. They apply from the next routing on.",
            file=context.path.name,
        ))

    # -- Angles per net (RK-002) ----------------------------------------
    # @relation(RK-002, scope=range_start)

    def _on_context_menu(self, event: dv.DataViewEvent) -> None:
        item = event.GetItem()
        if not item.IsOk():
            return
        row = self.model.row(self.model.GetRow(item))
        if row is None:
            return
        # If the row belongs to the selection, the menu applies to the whole
        # selection.
        selected = [self.model.row(self.model.GetRow(entry)) for entry in self.list.GetSelections()]
        names = [entry.name for entry in selected if entry is not None]
        self.open_angle_menu(names if row.name in names else [row.name])

    def open_angle_menu(self, names: list[str]) -> None:
        """Shows the menu with the choice of angles for the nets."""
        if self._busy or self._settings_pending or not self._has_settings or not names:
            return
        self._settings_pending = True
        self._update_buttons()
        self._worker.context(self._board, lambda context: self._on_angle_context(context, names))

    def _on_angle_context(self, context, names: list[str]) -> None:
        self._settings_pending = False
        self._update_buttons()
        if context.path is None:
            self.on_context(context)
            return
        current = {context.options.net_angles.get(name) for name in names}
        choice = self._ask_angles(names, current.pop() if len(current) == 1 else "")
        if choice == "":
            return
        # While the menu was open, the file can have changed or the user can
        # have changed the board: the choice goes into the state that applies
        # now, and only into the project it was made for.
        self._settings_pending = True
        self._update_buttons()
        self._worker.context(self._board, lambda fresh: self._on_angle_chosen(context.path, fresh, names, choice))

    def _on_angle_chosen(self, path, context, names: list[str], choice: str | None) -> None:
        self._settings_pending = False
        self._update_buttons()
        if context.path != path:
            self._show_info(
                tr("Settings"),
                tr("The board has changed in the meantime. The choice of the angles is not saved."),
            )
            return
        self.set_net_angles(context, names, choice)

    def _ask_angles(self, names: list[str], current: str | None) -> str | None:
        """Menu with the choice of angles. ``None`` means "like net class", ``""`` no
        choice.

        ``current`` is the choice that applies, ``""`` if the nets differ.
        """
        menu = wx.Menu()
        title = menu.Append(wx.ID_ANY, tr("Angles of the tracks for {nets}", nets=self._nets_label(names)))
        title.Enable(False)
        chosen: list = [""]
        for value, text in ((None, N_("like net class")), *routing_options.ANGLES):
            entry = menu.AppendRadioItem(wx.ID_ANY, tr(text))
            entry.Check(value == current)
            menu.Bind(wx.EVT_MENU, lambda event, value=value: chosen.__setitem__(0, value), entry)
        if current == "":
            # Without a common choice no entry shall appear as chosen.
            hidden = menu.AppendRadioItem(wx.ID_ANY, tr("different"))
            hidden.Check(True)
            hidden.Enable(False)
        self.PopupMenu(menu)
        menu.Destroy()
        return chosen[0]

    def set_net_angles(self, context, names: list[str], choice: str | None) -> None:
        """Stores the choice of angles for the nets. ``None`` takes it back."""
        options = context.options
        for name in names:
            if choice is None:
                options.net_angles.pop(name, None)
            else:
                options.net_angles[name] = choice
        try:
            routing_options.save(context.path, options)
        except OSError as error:
            self._show_error(tr("Settings not saved"), f"{context.path}: {error}")
            return
        label = self._nets_label(names)
        if choice is None:
            self._set_message(tr("{nets}: tracks like the net class from the next routing on.", nets=label))
        else:
            self._set_message(
                tr(
                    "{nets}: tracks with angles \"{angles}\" from the next routing on.",
                    nets=label,
                    angles=routing_options.angle_label(choice),
                )
            )

    # @relation(RK-002, scope=range_end)

    def on_context_failed(self, failure: Failure) -> None:
        self._settings_pending = False
        self._update_buttons()
        self._show_error(tr("Settings not available"), failure.message)

    def _edit_options(self, context) -> routing_options.RoutingOptions | None:
        """Shows the window and returns the inputs, ``None`` after "Cancel"."""
        from .settings_dialog import SettingsDialog

        dialog = SettingsDialog(self, context.options, context.layers, context.classes, context.zones)
        try:
            if dialog.ShowModal() != wx.ID_OK:
                return None
            return dialog.options()
        finally:
            dialog.Destroy()

    def route(self, names: list[str]) -> None:
        """Adds the missing connections of the nets (SIG-021).

        @relation(SIG-021, scope=function)
        """
        rows = {row.name: row for row in self.table.rows()}
        targets = [rows[name] for name in names if name in rows and rows[name].can_route]
        if not targets or self._busy:
            return
        self._cancel = threading.Event()
        self.cancel_button.Enable(True)
        self._set_busy(True, tr("Routing {nets} …", nets=self._nets_label([row.name for row in targets])))
        # The nets belong to the board that the list shows right now.
        self._worker.route([row.name for row in targets], self._board, self._cancel)

    def cancel_routing(self) -> None:
        """Cancels the running routing (RTE-041).

        @relation(RTE-041, scope=function)
        """
        if self._cancel is None or self._cancel.is_set():
            return
        self._cancel.set()
        self.cancel_button.Enable(False)
        self._set_message(tr("Cancelling routing …"))

    def on_route_progress(self, event: dict) -> None:
        """Shows which net the plugin is routing right now (SIG-006).

        @relation(SIG-006, scope=function)
        """
        if self._cancel is None:
            return
        self.model.set_active(event.get("net"))
        if not self._cancel.is_set():
            self._set_message(actions.progress_text(event, signal_list.display_name))

    def on_cancel_decision(self, state: actions.Cancelled, reply: Callable[[str], None]) -> None:
        reply(self._ask_cancel(state))

    def on_locked_in_way(self, count: int, reply: Callable[[bool], None]) -> None:
        reply(self._ask_unlock(count))

    def _ask_unlock(self, count: int) -> bool:
        from .route_dialogs import ask_unlock

        return ask_unlock(self, count)

    def _ask_cancel(self, state: actions.Cancelled) -> str:
        from .route_dialogs import ask_cancel_choice

        return ask_cancel_choice(self, state, signal_list.display_name)

    def _routing_ended(self) -> None:
        self._cancel = None
        self.model.set_active(None)

    def on_routed(self, result: RouteResult) -> None:
        """@relation(RTE-006, scope=function)"""
        self._routing_ended()
        text = actions.route_summary(result, signal_list.display_name)
        # As after routing by hand, KiCad does not refill the zones by itself.
        # The hint is therefore in the message.
        hint = actions.zone_hint(result, signal_list.display_name)
        self._set_busy(False, "\n".join(part for part in (text, hint) if part))
        self._timer.Stop()
        self._worker.refresh()
        if self._close_when_done:
            self.Close()
        elif (result.incomplete or result.reopened) and result.end != "cancelled":
            # The user has to learn which nets stay open (RTE-006). After a
            # cancellation they know it already.
            details = actions.open_connections([*result.incomplete, *result.reopened], signal_list.display_name)
            parts = (text, tr("Open connections:\n{details}", details=details), hint)
            self._show_info(tr("Routing incomplete"), "\n\n".join(part for part in parts if part))

    def dissolve(self, names: list[str], confirmed: int | None = None) -> None:
        """Rips up the nets, after asking in case of locked items (RTE-007).

        @relation(RTE-007, scope=function)
        """
        rows = {row.name: row for row in self.table.rows()}
        targets = [rows[name] for name in names if name in rows and rows[name].can_dissolve]
        if not targets or self._busy:
            return
        if confirmed is None:
            # The confirmation applies to the number of locked items that the
            # question named. If more are added afterwards, the window asks
            # again.
            question = signal_list.locked_question(targets)
            if question is not None and not self._ask(question):
                return
            confirmed = sum(row.locked for row in targets) if question is not None else 0
        self._set_busy(True, tr("Ripping up {nets} …", nets=self._nets_label([row.name for row in targets])))
        self._worker.dissolve([row.name for row in targets], confirmed)

    def _ask(self, question: str) -> bool:
        dialog = wx.MessageDialog(
            self, question, tr("Delete locked items?"), wx.YES_NO | wx.NO_DEFAULT | wx.ICON_WARNING
        )
        dialog.SetYesNoLabels(tr("Delete"), tr("Cancel"))
        try:
            return dialog.ShowModal() == wx.ID_YES
        finally:
            dialog.Destroy()

    def on_confirmation_needed(self, names: list, locked: int) -> None:
        # Since the last query locked items have been added.
        self._set_busy(False)
        if locked == 1:
            question = tr("The chosen nets contain one locked item. Delete it too?")
        else:
            question = tr("The chosen nets contain {count} locked items. Delete these too?", count=locked)
        if self._ask(question):
            self.dissolve(names, confirmed=locked)

    def on_dissolved(self, result: DissolveResult) -> None:
        if result.removed == 0:
            text = tr("There was nothing to rip up.")
        elif result.removed == 1:
            text = tr(
                "{nets} ripped up: 1 item deleted. Undo with Ctrl+Z in the PCB editor.",
                nets=self._nets_label(result.nets),
            )
        else:
            text = tr(
                "{nets} ripped up: {count} items deleted. Undo with Ctrl+Z in the PCB editor.",
                nets=self._nets_label(result.nets),
                count=result.removed,
            )
        self._set_busy(False, text)
        self._timer.Stop()
        self._worker.refresh()

    def on_action_failed(self, failure: Failure, action: str = "dissolve") -> None:
        """``action`` is ``route`` or ``dissolve``.

        @relation(UR-011, scope=function)
        """
        # The user has to learn when an action was not carried out (UR-011).
        self._routing_ended()
        if action == "route":
            title = tr("Routing failed")
            text = tr("Routing failed: {message}", message=failure.message)
        else:
            title = tr("Ripping up failed")
            text = tr("Ripping up failed: {message}", message=failure.message)
        self._set_busy(False, text)
        self._show_error(title, failure.message)
        self._timer.Stop()
        self._worker.refresh()
        if self._close_when_done:
            self.Close()

    @staticmethod
    def _nets_label(names: list[str]) -> str:
        """The name of the one net or the number of nets."""
        if len(names) == 1:
            return signal_list.display_name(names[0])
        return tr("{count} nets", count=len(names))

    def _show_info(self, title: str, message: str) -> None:
        wx.MessageBox(message, title, wx.OK | wx.ICON_WARNING, self)

    def _show_error(self, title: str, message: str) -> None:
        wx.MessageBox(message, title, wx.OK | wx.ICON_ERROR, self)
