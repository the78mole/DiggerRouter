"""Aktion "DiggerRouter": zeigt die Versionen und den Routing-Stand der Platine.

Mit dieser Aktion lässt sich die Installation über den Plugin-Manager prüfen:
Sie startet den Routing-Kern, liest die offene Platine und zählt die Netze je
Routing-Stand. KiCad zeigt die Ausgabe ab Version 10.0.1 in den Meldungen
rechts unten in der Statusleiste. Mit älteren Versionen, auch KiCad 9, zeigt
die Aktion sie in einem Fenster.

@relation(PCB-007, scope=file)
"""

from __future__ import annotations

import sys

from diggerrouter import __version__
from diggerrouter.wx_check import wx_problem, wx_summary
from diggerrouter.core import (
    CoreNotFoundError,
    board_status,
    core_version,
    find_core,
    platform_tag,
)


def kicad_version() -> str:
    try:
        from kipy import KiCad

        return str(KiCad().get_version())
    except Exception as error:  # noqa: BLE001 - jede Ursache wird gemeldet
        return f"nicht erreichbar ({error})"


def board_summary() -> str:
    """Liest die offene Platine und zählt die Netze je Routing-Stand."""
    try:
        from kipy import KiCad

        from diggerrouter.kicad_board import read_board, summarize

        board = KiCad().get_board()
        counts = summarize(board_status(read_board(board)))
    except Exception as error:  # noqa: BLE001 - jede Ursache wird gemeldet
        return f"nicht lesbar ({error})"
    total = sum(counts.values())
    return (
        f"{total} Netze, davon {counts['routed']} vollständig, {counts['partial']} teilweise "
        f"und {counts['unrouted']} nicht geroutet, {counts['single']} mit nur einem Endpunkt"
    )


def report(say) -> int:
    """Meldet Versionen und Routing-Stand Zeile für Zeile über ``say``."""
    say(f"DiggerRouter {__version__}")
    say(f"KiCad: {kicad_version()}")
    say(f"Plattform: {platform_tag()}")
    say(f"Python: {sys.version.split()[0]} ({sys.executable})")
    say(f"wxPython: {wx_summary()}")
    try:
        path = find_core()
        info = core_version(path)
    except CoreNotFoundError as error:
        say(f"Routing-Kern: {error}")
        return 1
    except Exception as error:  # noqa: BLE001
        say(f"Routing-Kern: Start fehlgeschlagen ({error})")
        return 1
    say(f"Routing-Kern: {info['version']} ({info['os']}/{info['arch']})")
    if info["version"] != __version__:
        say("Warnung: Plugin und Routing-Kern haben verschiedene Versionen.")
    say(f"Platine: {board_summary()}")
    return 0


def main() -> int:
    """@relation(ARCH-007, scope=function)"""
    lines: list[str] = []

    def say(line: str) -> None:
        print(line)
        lines.append(line)

    code = report(say)
    from diggerrouter.kicad_backend import kicad_version, shows_plugin_output

    if not shows_plugin_output(kicad_version()) and not wx_problem():
        # Vor KiCad 10.0.1 sähe der Nutzer die Ausgabe nicht (ARCH-007).
        import wx

        app = wx.App(False)
        wx.MessageBox("\n".join(lines), "DiggerRouter", wx.OK | (wx.ICON_ERROR if code else wx.ICON_INFORMATION))
        app.Destroy()
    return code


if __name__ == "__main__":
    sys.exit(main())
