"""Action "Signal list": opens the window with all nets of the board.

The window runs as a process of its own next to KiCad and stays open until the
user closes it or KiCad ends. A second click on the button brings the open
window to the front instead of opening a second one.

@relation(PCB-003, SIG-002, SIG-007, ARCH-005, scope=file)
"""

from __future__ import annotations

import os
import sys
import tempfile
import threading
import zlib
from multiprocessing.connection import Client, Listener
from pathlib import Path

from diggerrouter.wx_check import explain_missing_wx, wx_problem

AUTHKEY = b"diggerrouter-signals"


def instance_address() -> str:
    """Address of the open window, one per running KiCad and user."""
    socket = os.environ.get("KICAD_API_SOCKET", "")
    suffix = f"{zlib.crc32(socket.encode('utf-8')):08x}"
    if sys.platform == "win32":
        return rf"\\.\pipe\diggerrouter-signals-{os.environ.get('USERNAME', 'user')}-{suffix}"
    directory = os.environ.get("XDG_RUNTIME_DIR") or tempfile.gettempdir()
    return str(Path(directory) / f"diggerrouter-signals-{os.getuid()}-{suffix}.sock")


def raise_running(address: str) -> bool:
    """Brings an already open window to the front. False if none answers."""
    try:
        with Client(address, authkey=AUTHKEY) as connection:
            connection.send("raise")
        return True
    except (OSError, EOFError, ValueError):
        return False


def listen(address: str) -> Listener | None:
    if sys.platform != "win32":
        try:
            os.unlink(address)  # Leftover of a window that no longer answers.
        except OSError:
            pass
    try:
        return Listener(address, authkey=AUTHKEY)
    except OSError:
        return None


def serve(listener: Listener, on_raise) -> None:
    """Waits in the background for further starts of the action."""

    def loop() -> None:
        while True:
            try:
                with listener.accept() as connection:
                    if connection.recv() == "raise":
                        on_raise()
            except EOFError:
                continue
            except OSError:
                return  # closed
            except Exception:  # noqa: BLE001 - wrong peer, keep waiting
                continue

    threading.Thread(target=loop, name="diggerrouter-instance", daemon=True).start()


def main() -> int:
    """Opens the window or brings the open one to the front (SIG-007,
    ARCH-018).

    @relation(SIG-007, ARCH-018, scope=function)
    """
    from diggerrouter import i18n
    from diggerrouter.kicad_backend import plugin_settings_path

    # First of all the language: also the hint about a missing wxPython uses it.
    settings_path = plugin_settings_path()
    i18n.setup(settings_path)

    problem = wx_problem()
    if problem:
        explain_missing_wx(problem)
        return 1

    address = instance_address()
    if raise_running(address):
        return 0
    listener = listen(address)
    if listener is None and raise_running(address):
        # A simultaneous second start was faster.
        return 0

    import wx

    from diggerrouter.kicad_backend import KiCadBackend
    from diggerrouter.kicad_theme import config_dir_from_settings_path, load_theme
    from diggerrouter.signal_window import SignalListWindow
    from diggerrouter.window_state import WindowState

    app = wx.App(False)
    app.SetAppName("DiggerRouter")

    settings_file = Path(settings_path) / "signalliste.json" if settings_path else None
    theme = load_theme(config_dir_from_settings_path(settings_path))
    current: list = []

    def open_window() -> None:
        """Opens the window in the active language (SIG-042).

        @relation(SIG-042, scope=function)
        """
        # Read anew: the window that closed has stored its size and position.
        window = SignalListWindow(
            KiCadBackend(),
            theme,
            WindowState(settings_file),
            language_dir=settings_path,
            on_language=lambda: wx.CallAfter(reopen),
        )
        current[:] = [window]
        window.Show()

    def reopen() -> None:
        old = current[0]
        if old:
            old.Close()
        open_window()

    def bring_to_front() -> None:
        window = current[0]
        if window:
            window.Iconize(False)
            window.Show()
            window.Raise()
            window.RequestUserAttention()

    if listener is not None:
        serve(listener, lambda: wx.CallAfter(bring_to_front))
    open_window()
    app.MainLoop()
    if listener is not None:
        listener.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
