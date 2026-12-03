"""Fenster "Signalliste": alle Netze der Platine mit ihrem Routing-Stand.

Das Plugin läuft als eigener Prozess neben KiCad. Das Fenster ist damit von
selbst nicht-modal, bleibt offen und lässt sich frei verschieben (SIG-001 bis
SIG-003). Alle Zugriffe auf KiCad laufen in einem eigenen Thread, damit das
Fenster bedienbar bleibt (SIG-006). Die IPC-API meldet keine Änderungen, das
Fenster fragt die Platine deshalb in kurzen Abständen neu ab (SIG-004).
"""

from __future__ import annotations

import time
from dataclasses import dataclass
from typing import Callable, Protocol

from PySide6 import QtCore, QtGui, QtWidgets
from PySide6.QtCore import Qt

from . import signal_list
from .actions import DissolveResult
from .kicad_backend import BackendBusy, BackendNoBoard, BackendUnavailable
from .kicad_theme import Theme
from .signal_list import Row

CHECK, NAME, PROGRESS, MIN_LENGTH, ROUTED_LENGTH, ROUTE, DISSOLVE = range(7)
HEADERS = ["", "Netz", "Verbunden", "Minimal [mm]", "Geroutet [mm]", "", ""]

#: Liefert die Zeile zu einem Index, unabhängig von der Spalte.
ROW_ROLE = Qt.ItemDataRole.UserRole

#: Kürzester Abstand zwischen zwei Abfragen der Platine in Millisekunden.
MIN_POLL_MS = 1000
#: Die Pause ist mindestens so viele Male so lang wie die Abfrage selbst.
POLL_FACTOR = 4
#: Nach so vielen Sekunden ohne Verbindung zu KiCad schließt sich das Fenster.
GIVE_UP_AFTER_S = 30.0

ROUTE_PENDING_HINT = "Das Routen folgt in einer späteren Version."


class Backend(Protocol):
    """Zugriff auf die Platine. Läuft im Arbeits-Thread."""

    def status(self) -> list[dict]:
        """Routing-Stand je Netz, wie ihn der Kern liefert."""

    def dissolve(self, nets: list[str], allow_locked: int) -> DissolveResult | int:
        """Löst die Netze auf.

        ``allow_locked`` ist die Zahl gesperrter Elemente, deren Löschen der
        Nutzer bestätigt hat. Sind mehr betroffen, löscht die Funktion nichts
        und gibt die aktuelle Zahl zurück (RTE-007).
        """


@dataclass
class Failure:
    message: str
    #: KiCad ist nicht erreichbar (im Unterschied zu beschäftigt oder Fehler).
    unavailable: bool = False
    #: KiCad läuft, hat aber keine Platine offen.
    no_board: bool = False


class Worker(QtCore.QObject):
    """Führt Abfragen und Aktionen im Arbeits-Thread aus."""

    refreshed = QtCore.Signal(list, float, object)
    refresh_failed = QtCore.Signal(object)
    dissolved = QtCore.Signal(object)
    confirmation_needed = QtCore.Signal(list, int)
    action_failed = QtCore.Signal(object)

    def __init__(self, backend: Backend):
        super().__init__()
        self._backend = backend

    @staticmethod
    def _failure(error: Exception) -> Failure:
        if isinstance(error, BackendUnavailable):
            return Failure("KiCad ist nicht erreichbar.", unavailable=True)
        if isinstance(error, BackendNoBoard):
            return Failure("In KiCad ist keine Platine offen.", no_board=True)
        if isinstance(error, BackendBusy):
            return Failure("KiCad ist beschäftigt.")
        return Failure(str(error) or type(error).__name__)

    @QtCore.Slot()
    def refresh(self) -> None:
        started = time.monotonic()
        try:
            rows = signal_list.rows_from_status(self._backend.status())
        except Exception as error:  # noqa: BLE001 - jede Ursache wird angezeigt
            self.refresh_failed.emit(self._failure(error))
            return
        self.refreshed.emit(rows, time.monotonic() - started, getattr(self._backend, "board_name", None))

    @QtCore.Slot(list, int)
    def dissolve(self, nets: list, allow_locked: int) -> None:
        try:
            result = self._backend.dissolve(list(nets), allow_locked)
        except Exception as error:  # noqa: BLE001
            self.action_failed.emit(self._failure(error))
            return
        if isinstance(result, int):
            self.confirmation_needed.emit(list(nets), result)
        else:
            self.dissolved.emit(result)


class NetTableModel(QtCore.QAbstractTableModel):
    """Die Zeilen der Signalliste und die Häkchen des Nutzers (SIG-012)."""

    def __init__(self, parent: QtCore.QObject | None = None):
        super().__init__(parent)
        self._rows: list[Row] = []
        self._checked: set[str] = set()
        self._icons: dict[str, QtGui.QIcon] = {}

    def set_icons(self, icons: dict[str, QtGui.QIcon]) -> None:
        self._icons = icons

    # -- Inhalt ---------------------------------------------------------

    def rows(self) -> list[Row]:
        return list(self._rows)

    def set_rows(self, rows: list[Row]) -> None:
        """Übernimmt einen neuen Stand. Häkchen bleiben am Netz hängen."""
        if rows == self._rows:
            return
        names = [row.name for row in rows]
        if names == [row.name for row in self._rows]:
            # Dieselben Netze: Zeilen an Ort und Stelle ändern, damit Auswahl
            # und Position der Liste erhalten bleiben.
            changed = [i for i, (old, new) in enumerate(zip(self._rows, rows)) if old != new]
            self._rows = list(rows)
            for i in changed:
                self.dataChanged.emit(self.index(i, 0), self.index(i, len(HEADERS) - 1))
            return
        self.beginResetModel()
        self._rows = list(rows)
        self._checked &= set(names)
        self.endResetModel()

    def checked_names(self) -> list[str]:
        return [row.name for row in self._rows if row.name in self._checked]

    def set_checked(self, names: list[str], checked: bool) -> None:
        if checked:
            self._checked |= set(names) & {row.name for row in self._rows}
        else:
            self._checked -= set(names)
        if self._rows:
            self.dataChanged.emit(
                self.index(0, CHECK), self.index(len(self._rows) - 1, CHECK), [Qt.ItemDataRole.CheckStateRole]
            )

    # -- Schnittstelle von Qt --------------------------------------------

    def rowCount(self, parent: QtCore.QModelIndex = QtCore.QModelIndex()) -> int:  # noqa: N802
        return 0 if parent.isValid() else len(self._rows)

    def columnCount(self, parent: QtCore.QModelIndex = QtCore.QModelIndex()) -> int:  # noqa: N802
        return 0 if parent.isValid() else len(HEADERS)

    def headerData(self, section: int, orientation: Qt.Orientation, role: int = Qt.ItemDataRole.DisplayRole):  # noqa: N802
        if orientation == Qt.Orientation.Horizontal and role == Qt.ItemDataRole.DisplayRole:
            return HEADERS[section]
        return None

    def flags(self, index: QtCore.QModelIndex) -> Qt.ItemFlag:
        flags = Qt.ItemFlag.ItemIsEnabled | Qt.ItemFlag.ItemIsSelectable
        if index.column() == CHECK:
            flags |= Qt.ItemFlag.ItemIsUserCheckable
        return flags

    def data(self, index: QtCore.QModelIndex, role: int = Qt.ItemDataRole.DisplayRole):
        if not index.isValid():
            return None
        row = self._rows[index.row()]
        column = index.column()
        if role == ROW_ROLE:
            return row
        if role == Qt.ItemDataRole.CheckStateRole and column == CHECK:
            return Qt.CheckState.Checked if row.name in self._checked else Qt.CheckState.Unchecked
        if role == Qt.ItemDataRole.DisplayRole:
            if column == NAME:
                return signal_list.display_name(row.name)
            if column == PROGRESS:
                return row.progress_label
            if column == MIN_LENGTH:
                return signal_list.format_length(row.min_length)
            if column == ROUTED_LENGTH:
                return signal_list.format_length(row.routed_length)
        if role == Qt.ItemDataRole.DecorationRole and column == NAME:
            return self._icons.get(row.state)
        if role == Qt.ItemDataRole.ToolTipRole and column in (NAME, PROGRESS):
            return f"{row.name}: {signal_list.STATE_LABELS[row.state]}, {row.progress_label} Endpunkte verbunden"
        if role == Qt.ItemDataRole.TextAlignmentRole and column in (MIN_LENGTH, ROUTED_LENGTH):
            return int(Qt.AlignmentFlag.AlignRight | Qt.AlignmentFlag.AlignVCenter)
        if role == Qt.ItemDataRole.ForegroundRole and row.is_single:
            # Netze mit nur einem Endpunkt sind ausgegraut (SIG-011).
            palette = QtWidgets.QApplication.palette()
            return palette.brush(QtGui.QPalette.ColorGroup.Disabled, QtGui.QPalette.ColorRole.Text)
        if role == Qt.ItemDataRole.FontRole and column == NAME and row.state == signal_list.PARTIAL:
            font = QtGui.QFont()
            font.setBold(True)
            return font
        return None

    def setData(self, index: QtCore.QModelIndex, value, role: int = Qt.ItemDataRole.EditRole) -> bool:  # noqa: N802
        if role != Qt.ItemDataRole.CheckStateRole or index.column() != CHECK:
            return False
        name = self._rows[index.row()].name
        if Qt.CheckState(value) == Qt.CheckState.Checked:
            self._checked.add(name)
        else:
            self._checked.discard(name)
        self.dataChanged.emit(index, index, [Qt.ItemDataRole.CheckStateRole])
        return True


class NetSortFilterProxy(QtCore.QSortFilterProxyModel):
    """Sortiert nach Name oder Vollständigkeit und filtert nach dem Suchtext."""

    def __init__(self, parent: QtCore.QObject | None = None):
        super().__init__(parent)
        self._search = ""

    def set_search(self, text: str) -> None:
        self.beginFilterChange()
        self._search = text
        self.endFilterChange()

    def filterAcceptsRow(self, source_row: int, source_parent: QtCore.QModelIndex) -> bool:  # noqa: N802
        row = self.sourceModel().index(source_row, 0, source_parent).data(ROW_ROLE)
        return signal_list.matches(row, self._search)

    def lessThan(self, left: QtCore.QModelIndex, right: QtCore.QModelIndex) -> bool:  # noqa: N802
        a: Row = left.data(ROW_ROLE)
        b: Row = right.data(ROW_ROLE)
        name_a, name_b = signal_list.name_key(a.name), signal_list.name_key(b.name)
        column = left.column()
        if column == PROGRESS:
            if a.is_single != b.is_single:
                # Netze mit nur einem Endpunkt stehen in beiden Richtungen
                # am Ende. Qt dreht den Vergleich beim Absteigen um.
                return a.is_single == (self.sortOrder() == Qt.SortOrder.DescendingOrder)
            return signal_list.completeness_key(a) < signal_list.completeness_key(b)
        if column == MIN_LENGTH:
            return (a.min_length, name_a) < (b.min_length, name_b)
        if column == ROUTED_LENGTH:
            return (a.routed_length, name_a) < (b.routed_length, name_b)
        if column == CHECK:
            checked = Qt.CheckState.Checked
            key_a = left.data(Qt.ItemDataRole.CheckStateRole) != checked
            key_b = right.data(Qt.ItemDataRole.CheckStateRole) != checked
            return (key_a, name_a) < (key_b, name_b)
        return name_a < name_b

    def visible_names(self) -> list[str]:
        return [self.index(i, 0).data(ROW_ROLE).name for i in range(self.rowCount())]


def _qcolor(color: tuple) -> QtGui.QColor:
    return QtGui.QColor(*color)


class ProgressDelegate(QtWidgets.QStyledItemDelegate):
    """Kleiner Fortschrittsbalken mit der Beschriftung ``x/y`` (SIG-015 bis SIG-017)."""

    def __init__(self, theme: Theme, parent: QtCore.QObject | None = None):
        super().__init__(parent)
        self._theme = theme

    def paint(self, painter: QtGui.QPainter, option: QtWidgets.QStyleOptionViewItem, index: QtCore.QModelIndex) -> None:
        row: Row = index.data(ROW_ROLE)
        painter.save()
        if option.state & QtWidgets.QStyle.StateFlag.State_Selected:
            painter.fillRect(option.rect, option.palette.highlight())
        painter.setRenderHint(QtGui.QPainter.RenderHint.Antialiasing, False)
        if row.is_single:
            painter.setOpacity(0.4)
        bar = option.rect.adjusted(4, 3, -4, -3)
        painter.fillRect(bar, _qcolor(self._theme.background))
        # Der Balken wächst von links nach rechts.
        filled = QtCore.QRect(bar)
        filled.setWidth(round(bar.width() * row.fraction))
        painter.fillRect(filled, _qcolor(self._theme.copper_front))
        painter.setPen(_qcolor(self._theme.copper_front))
        painter.drawRect(bar.adjusted(0, 0, -1, -1))
        painter.setPen(_qcolor(self._theme.text))
        painter.drawText(bar, int(Qt.AlignmentFlag.AlignCenter), row.progress_label)
        painter.restore()

    def sizeHint(self, option: QtWidgets.QStyleOptionViewItem, index: QtCore.QModelIndex) -> QtCore.QSize:  # noqa: N802
        size = super().sizeHint(option, index)
        return QtCore.QSize(max(size.width(), 110), size.height())


class ButtonDelegate(QtWidgets.QStyledItemDelegate):
    """Ein Knopf in jeder Zeile (SIG-021, SIG-022)."""

    clicked = QtCore.Signal(str)

    def __init__(
        self,
        label: str,
        enabled: Callable[[Row], bool],
        tooltip: Callable[[Row], str],
        parent: QtCore.QObject | None = None,
    ):
        super().__init__(parent)
        self._label = label
        self._enabled = enabled
        self._tooltip = tooltip
        self._pressed: QtCore.QPersistentModelIndex | None = None

    def _button_rect(self, option: QtWidgets.QStyleOptionViewItem) -> QtCore.QRect:
        return option.rect.adjusted(3, 2, -3, -2)

    def paint(self, painter: QtGui.QPainter, option: QtWidgets.QStyleOptionViewItem, index: QtCore.QModelIndex) -> None:
        row: Row = index.data(ROW_ROLE)
        button = QtWidgets.QStyleOptionButton()
        button.rect = self._button_rect(option)
        button.text = self._label
        button.state = QtWidgets.QStyle.StateFlag.State_Raised
        button.palette = option.palette
        if self._enabled(row):
            button.state |= QtWidgets.QStyle.StateFlag.State_Enabled
        else:
            button.palette.setCurrentColorGroup(QtGui.QPalette.ColorGroup.Disabled)
        if self._pressed is not None and self._pressed == index:
            button.state |= QtWidgets.QStyle.StateFlag.State_Sunken
        style = option.widget.style() if option.widget else QtWidgets.QApplication.style()
        style.drawControl(QtWidgets.QStyle.ControlElement.CE_PushButton, button, painter, option.widget)

    def sizeHint(self, option: QtWidgets.QStyleOptionViewItem, index: QtCore.QModelIndex) -> QtCore.QSize:  # noqa: N802
        metrics = option.fontMetrics
        return QtCore.QSize(metrics.horizontalAdvance(self._label) + 30, metrics.height() + 10)

    def editorEvent(self, event: QtCore.QEvent, model, option: QtWidgets.QStyleOptionViewItem, index: QtCore.QModelIndex) -> bool:  # noqa: N802
        row: Row = index.data(ROW_ROLE)
        if not self._enabled(row):
            return False
        inside = hasattr(event, "position") and self._button_rect(option).contains(event.position().toPoint())
        kind = event.type()
        if kind == QtCore.QEvent.Type.MouseButtonPress and inside and event.button() == Qt.MouseButton.LeftButton:
            self._pressed = QtCore.QPersistentModelIndex(index)
            return True
        if kind == QtCore.QEvent.Type.MouseButtonRelease:
            was_pressed = self._pressed is not None and self._pressed == index
            self._pressed = None
            if was_pressed and inside:
                self.clicked.emit(row.name)
            return True
        return False

    def helpEvent(self, event, view, option, index) -> bool:  # noqa: N802
        if event.type() == QtCore.QEvent.Type.ToolTip:
            QtWidgets.QToolTip.showText(event.globalPos(), self._tooltip(index.data(ROW_ROLE)), view)
            return True
        return super().helpEvent(event, view, option, index)


def state_icons(theme: Theme, palette: QtGui.QPalette, size: int = 14) -> dict[str, QtGui.QIcon]:
    """Zeichen je Routing-Stand: leerer, halber und voller Kreis (SIG-018)."""
    outline = palette.color(QtGui.QPalette.ColorRole.Text)
    fill = _qcolor(theme.copper_front)
    icons = {}
    for state, share in ((signal_list.UNROUTED, 0), (signal_list.PARTIAL, 180), (signal_list.ROUTED, 360)):
        pixmap = QtGui.QPixmap(size * 2, size * 2)
        pixmap.fill(Qt.GlobalColor.transparent)
        painter = QtGui.QPainter(pixmap)
        painter.setRenderHint(QtGui.QPainter.RenderHint.Antialiasing)
        circle = QtCore.QRectF(3, 3, size * 2 - 6, size * 2 - 6)
        if share:
            painter.setPen(Qt.PenStyle.NoPen)
            painter.setBrush(fill)
            if share == 360:
                painter.drawEllipse(circle)
            else:
                # Linke Hälfte gefüllt.
                painter.drawPie(circle, 90 * 16, share * 16)
        painter.setBrush(Qt.BrushStyle.NoBrush)
        painter.setPen(QtGui.QPen(fill if share == 360 else outline, 2))
        painter.drawEllipse(circle)
        painter.end()
        pixmap.setDevicePixelRatio(2)
        icons[state] = QtGui.QIcon(pixmap)
    return icons


class SignalListWindow(QtWidgets.QWidget):
    """Das Fenster mit Suchfeld, Liste und den Knöpfen für markierte Netze."""

    _request_refresh = QtCore.Signal()
    _request_dissolve = QtCore.Signal(list, int)

    def __init__(self, backend: Backend, theme: Theme | None = None, settings: QtCore.QSettings | None = None):
        super().__init__()
        self._theme = theme or Theme()
        self._settings = settings
        self._busy = False
        self._unavailable_since: float | None = None
        #: Name der Platine, zu der Liste und Häkchen gehören.
        self._board: object = None
        self.setWindowTitle("DiggerRouter: Signalliste")

        self.model = NetTableModel(self)
        self.model.set_icons(state_icons(self._theme, self.palette()))
        self.proxy = NetSortFilterProxy(self)
        self.proxy.setSourceModel(self.model)

        self.search = QtWidgets.QLineEdit()
        self.search.setPlaceholderText("Netze suchen")
        self.search.setClearButtonEnabled(True)
        self.search.textChanged.connect(self.proxy.set_search)

        self.on_top = QtWidgets.QCheckBox("Im Vordergrund halten")
        self.on_top.setToolTip("Das Fenster bleibt über dem PCB-Editor sichtbar.")

        self.table = QtWidgets.QTableView()
        self.table.setModel(self.proxy)
        self.table.setSortingEnabled(True)
        self.table.sortByColumn(NAME, Qt.SortOrder.AscendingOrder)
        self.table.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectionBehavior.SelectRows)
        self.table.setSelectionMode(QtWidgets.QAbstractItemView.SelectionMode.ExtendedSelection)
        self.table.setEditTriggers(QtWidgets.QAbstractItemView.EditTrigger.NoEditTriggers)
        self.table.setAlternatingRowColors(True)
        self.table.setShowGrid(False)
        self.table.setMouseTracking(True)
        self.table.verticalHeader().hide()
        self.table.verticalHeader().setDefaultSectionSize(self.fontMetrics().height() + 12)

        self._progress_delegate = ProgressDelegate(self._theme, self)
        self.route_buttons = ButtonDelegate("routen", lambda row: False, lambda row: ROUTE_PENDING_HINT, self)
        self.dissolve_buttons = ButtonDelegate(
            "auflösen",
            lambda row: row.can_dissolve and not self._busy,
            lambda row: (
                f"Löscht alle Leiterbahnen und Vias von {row.name}."
                if row.can_dissolve
                else f"{row.name} hat keine Leiterbahnen oder Vias."
            ),
            self,
        )
        self.table.setItemDelegateForColumn(PROGRESS, self._progress_delegate)
        self.table.setItemDelegateForColumn(ROUTE, self.route_buttons)
        self.table.setItemDelegateForColumn(DISSOLVE, self.dissolve_buttons)
        self.dissolve_buttons.clicked.connect(lambda name: self.dissolve([name]))

        header = self.table.horizontalHeader()
        header.setSectionResizeMode(QtWidgets.QHeaderView.ResizeMode.ResizeToContents)
        header.setSectionResizeMode(NAME, QtWidgets.QHeaderView.ResizeMode.Stretch)
        header.setSectionResizeMode(PROGRESS, QtWidgets.QHeaderView.ResizeMode.Fixed)
        header.resizeSection(PROGRESS, 120)
        header.setSortIndicatorShown(True)

        self.select_all = QtWidgets.QPushButton("alle auswählen")
        self.select_none = QtWidgets.QPushButton("keine auswählen")
        self.route_checked = QtWidgets.QPushButton("routen")
        self.route_checked.setEnabled(False)
        self.route_checked.setToolTip(ROUTE_PENDING_HINT)
        self.dissolve_checked = QtWidgets.QPushButton("auflösen")
        self.dissolve_checked.setToolTip("Löscht alle Leiterbahnen und Vias der markierten Netze.")
        self.select_all.clicked.connect(lambda: self.model.set_checked(self.proxy.visible_names(), True))
        self.select_none.clicked.connect(lambda: self.model.set_checked([row.name for row in self.model.rows()], False))
        self.dissolve_checked.clicked.connect(lambda: self.dissolve(self.model.checked_names()))
        self.model.dataChanged.connect(self._update_buttons)
        self.model.modelReset.connect(self._update_buttons)

        #: Überblick über die Netze oder der Grund, warum er fehlt.
        self.status = QtWidgets.QLabel("Lese die Platine …")
        #: Rückmeldung zur letzten Aktion (UR-011).
        self.message = QtWidgets.QLabel("")
        self.message.setWordWrap(True)
        self.message.hide()

        top = QtWidgets.QHBoxLayout()
        top.addWidget(self.search, 1)
        top.addWidget(self.on_top)
        bottom = QtWidgets.QHBoxLayout()
        bottom.addWidget(self.select_all)
        bottom.addWidget(self.select_none)
        bottom.addStretch(1)
        bottom.addWidget(QtWidgets.QLabel("Markierte Netze:"))
        bottom.addWidget(self.route_checked)
        bottom.addWidget(self.dissolve_checked)
        layout = QtWidgets.QVBoxLayout(self)
        layout.addLayout(top)
        layout.addWidget(self.table, 1)
        layout.addLayout(bottom)
        layout.addWidget(self.message)
        layout.addWidget(self.status)
        self.resize(760, 560)

        self._restore_settings()
        self.on_top.toggled.connect(self._apply_on_top)

        self._timer = QtCore.QTimer(self)
        self._timer.setSingleShot(True)
        self._timer.timeout.connect(self._request_refresh)

        self._thread = QtCore.QThread(self)
        self._worker = Worker(backend)
        self._worker.moveToThread(self._thread)
        self._request_refresh.connect(self._worker.refresh)
        self._request_dissolve.connect(self._worker.dissolve)
        self._worker.refreshed.connect(self._on_refreshed)
        self._worker.refresh_failed.connect(self._on_refresh_failed)
        self._worker.dissolved.connect(self._on_dissolved)
        self._worker.confirmation_needed.connect(self._on_confirmation_needed)
        self._worker.action_failed.connect(self._on_action_failed)
        self._thread.start()
        self._update_buttons()
        self._request_refresh.emit()

    # -- Einstellungen ----------------------------------------------------

    def _restore_settings(self) -> None:
        on_top = True
        if self._settings is not None:
            geometry = self._settings.value("geometry")
            if geometry is not None:
                self.restoreGeometry(geometry)
            on_top = self._settings.value("on_top", True, type=bool)
        self.on_top.setChecked(on_top)
        self.setWindowFlag(Qt.WindowType.WindowStaysOnTopHint, on_top)

    def _apply_on_top(self, on_top: bool) -> None:
        self.setWindowFlag(Qt.WindowType.WindowStaysOnTopHint, on_top)
        # Qt blendet ein Fenster aus, wenn sich seine Art ändert.
        self.show()

    def closeEvent(self, event: QtGui.QCloseEvent) -> None:  # noqa: N802
        if self._settings is not None:
            self._settings.setValue("geometry", self.saveGeometry())
            self._settings.setValue("on_top", self.on_top.isChecked())
        self._timer.stop()
        # Das Fenster verschwindet sofort. Der Thread darf aber erst mit dem
        # Fenster zerstört werden, wenn die laufende Abfrage beendet ist.
        self.hide()
        self._thread.quit()
        self._thread.wait()
        super().closeEvent(event)

    # -- Aktualisierung ----------------------------------------------------

    def _on_refreshed(self, rows: list, duration: float, board: object = None) -> None:
        self._unavailable_since = None
        if board != self._board:
            # Eine andere Platine: Häkchen gelten nicht für deren Netze.
            self._board = board
            self.model.set_checked([row.name for row in self.model.rows()], False)
        self.model.set_rows(rows)
        self.status.setText(signal_list.summary(rows))
        self._update_buttons()
        self._timer.start(max(MIN_POLL_MS, round(duration * 1000 * POLL_FACTOR)))

    def _on_refresh_failed(self, failure: Failure) -> None:
        if failure.no_board:
            self._unavailable_since = None
            self._board = None
            self.model.set_rows([])
            self.status.setText(failure.message)
            self._update_buttons()
            self._timer.start(MIN_POLL_MS)
            return
        if failure.unavailable:
            now = time.monotonic()
            if self._unavailable_since is None:
                self._unavailable_since = now
            elif now - self._unavailable_since > GIVE_UP_AFTER_S:
                # KiCad ist beendet: Das Fenster hat nichts mehr anzuzeigen.
                self.close()
                return
        text = failure.message
        if self.model.rowCount():
            text += " Die Liste zeigt den letzten bekannten Stand."
        self.status.setText(text)
        self._timer.start(MIN_POLL_MS)

    # -- Aktionen ----------------------------------------------------------

    def _set_busy(self, busy: bool, text: str = "") -> None:
        self._busy = busy
        self.message.setText(text)
        self.message.setVisible(bool(text))
        self._update_buttons()
        self.table.viewport().update()

    def _update_buttons(self, *_args) -> None:
        rows = {row.name: row for row in self.model.rows()}
        checked = [rows[name] for name in self.model.checked_names()]
        self.dissolve_checked.setEnabled(not self._busy and any(row.can_dissolve for row in checked))
        self.select_all.setEnabled(bool(rows))
        self.select_none.setEnabled(bool(checked))

    def dissolve(self, names: list[str], confirmed: int | None = None) -> None:
        """Löst die Netze auf, nach Rückfrage bei gesperrten Elementen (RTE-007)."""
        rows = {row.name: row for row in self.model.rows()}
        targets = [rows[name] for name in names if name in rows and rows[name].can_dissolve]
        if not targets or self._busy:
            return
        if confirmed is None:
            # Die Bestätigung gilt für die Zahl gesperrter Elemente, die die
            # Rückfrage genannt hat. Kommen danach welche dazu, fragt das
            # Fenster erneut.
            question = signal_list.locked_question(targets)
            if question is not None and not self._ask(question):
                return
            confirmed = sum(row.locked for row in targets) if question is not None else 0
        label = targets[0].name if len(targets) == 1 else f"{len(targets)} Netze"
        self._set_busy(True, f"Löse {label} auf …")
        self._request_dissolve.emit([row.name for row in targets], confirmed)

    def _ask(self, question: str) -> bool:
        box = QtWidgets.QMessageBox(self)
        box.setIcon(QtWidgets.QMessageBox.Icon.Warning)
        box.setWindowTitle("Gesperrte Elemente löschen?")
        box.setText(question)
        delete = box.addButton("Löschen", QtWidgets.QMessageBox.ButtonRole.AcceptRole)
        box.addButton("Abbrechen", QtWidgets.QMessageBox.ButtonRole.RejectRole)
        box.exec()
        return box.clickedButton() is delete

    def _on_confirmation_needed(self, names: list, locked: int) -> None:
        # Seit der letzten Abfrage sind gesperrte Elemente dazugekommen.
        self._set_busy(False)
        elements = "ein gesperrtes Element" if locked == 1 else f"{locked} gesperrte Elemente"
        if self._ask(f"Die gewählten Netze enthalten {elements}. Auch diese löschen?"):
            self.dissolve(names, confirmed=locked)

    def _on_dissolved(self, result: DissolveResult) -> None:
        if result.removed == 0:
            text = "Es gab nichts aufzulösen."
        else:
            nets = result.nets[0] if len(result.nets) == 1 else f"{len(result.nets)} Netze"
            elements = "1 Element" if result.removed == 1 else f"{result.removed} Elemente"
            text = f"{nets} aufgelöst: {elements} gelöscht. Rückgängig mit Strg+Z im PCB-Editor."
        self._set_busy(False, text)
        self._timer.stop()
        self._request_refresh.emit()

    def _on_action_failed(self, failure: Failure) -> None:
        # Der Nutzer muss erfahren, wenn eine Aktion nicht ausgeführt wurde (UR-011).
        self._set_busy(False, f"Auflösen fehlgeschlagen: {failure.message}")
        QtWidgets.QMessageBox.warning(self, "Auflösen fehlgeschlagen", failure.message)
