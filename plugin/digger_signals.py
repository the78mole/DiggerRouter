"""Aktion "Signalliste": öffnet das Fenster mit allen Netzen der Platine.

Das Fenster läuft als eigener Prozess neben KiCad und bleibt offen, bis der
Nutzer es schließt oder KiCad beendet wird. Ein zweiter Klick auf den Knopf
holt das offene Fenster nach vorn, statt ein zweites zu öffnen.
"""

from __future__ import annotations

import os
import sys
from pathlib import Path

SERVER_NAME = "diggerrouter-signals"


def instance_name() -> str:
    """Name der Verbindung zum offenen Fenster, je laufendem KiCad einer."""
    socket = os.environ.get("KICAD_API_SOCKET", "")
    suffix = f"-{abs(hash_text(socket)):x}" if socket else ""
    return SERVER_NAME + suffix


def hash_text(text: str) -> int:
    """Stabiler Hash, unabhängig von der Zufallszahl des Python-Starts."""
    import zlib

    return zlib.crc32(text.encode("utf-8"))


def missing_libraries() -> list[str]:
    """Bibliotheken des Systems, die Qt unter Linux mit X11 braucht und die fehlen.

    Ohne sie bricht Qt den Start ohne brauchbare Meldung ab.
    """
    if not sys.platform.startswith("linux"):
        return []
    platform = os.environ.get("QT_QPA_PLATFORM", "").split(":")[0]
    if platform and platform != "xcb":
        return []
    if not platform and os.environ.get("WAYLAND_DISPLAY") and os.environ.get("XDG_SESSION_TYPE") == "wayland":
        return []
    import ctypes.util

    return [name for name in ("xcb-cursor", "xkbcommon-x11") if ctypes.util.find_library(name) is None]


def main() -> int:
    missing = missing_libraries()
    if missing:
        packages = ", ".join(f"lib{name}" for name in missing)
        print(f"DiggerRouter: Für die Signalliste fehlen Bibliotheken des Systems: {packages}.")
        print("Unter Debian und Ubuntu: sudo apt install libxcb-cursor0 libxkbcommon-x11-0")
        return 1
    from PySide6 import QtCore, QtNetwork, QtWidgets

    from diggerrouter.kicad_backend import KiCadBackend, plugin_settings_path
    from diggerrouter.kicad_theme import config_dir_from_settings_path, load_theme
    from diggerrouter.signal_window import SignalListWindow

    app = QtWidgets.QApplication(sys.argv)
    app.setApplicationName("DiggerRouter")

    name = instance_name()

    def raise_running() -> bool:
        """Holt ein schon offenes Fenster nach vorn."""
        probe = QtNetwork.QLocalSocket()
        probe.connectToServer(name)
        if not probe.waitForConnected(300):
            return False
        probe.write(b"raise\n")
        probe.waitForBytesWritten(300)
        probe.disconnectFromServer()
        return True

    if raise_running():
        return 0
    QtNetwork.QLocalServer.removeServer(name)
    server = QtNetwork.QLocalServer()
    if not server.listen(name):
        # Ein gleichzeitiger zweiter Start war schneller.
        if raise_running():
            return 0
        print(f"DiggerRouter: {server.errorString()}")

    settings_path = plugin_settings_path()
    settings = None
    if settings_path:
        Path(settings_path).mkdir(parents=True, exist_ok=True)
        settings = QtCore.QSettings(str(Path(settings_path) / "signalliste.ini"), QtCore.QSettings.Format.IniFormat)
    theme = load_theme(config_dir_from_settings_path(settings_path))

    window = SignalListWindow(KiCadBackend(), theme, settings)

    def bring_to_front() -> None:
        while server.hasPendingConnections():
            server.nextPendingConnection().deleteLater()
        window.showNormal()
        window.raise_()
        window.activateWindow()

    server.newConnection.connect(bring_to_front)
    window.show()
    return app.exec()


if __name__ == "__main__":
    sys.exit(main())
