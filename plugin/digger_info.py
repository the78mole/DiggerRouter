"""Aktion "DiggerRouter": zeigt die Versionen und den Routing-Stand der Platine.

Mit dieser Aktion lässt sich die Installation über den Plugin-Manager prüfen:
Sie startet den Routing-Kern, liest die offene Platine und zählt die Netze je
Routing-Stand. KiCad zeigt die Ausgabe ab Version 10.0.1 in den Meldungen
rechts unten in der Statusleiste.
"""

from __future__ import annotations

import sys

from diggerrouter import __version__
from diggerrouter.wx_check import wx_summary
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


def main() -> int:
    print(f"DiggerRouter {__version__}")
    print(f"KiCad: {kicad_version()}")
    print(f"Plattform: {platform_tag()}")
    print(f"Python: {sys.version.split()[0]} ({sys.executable})")
    print(f"wxPython: {wx_summary()}")
    try:
        path = find_core()
        info = core_version(path)
    except CoreNotFoundError as error:
        print(f"Routing-Kern: {error}")
        return 1
    except Exception as error:  # noqa: BLE001
        print(f"Routing-Kern: Start fehlgeschlagen ({error})")
        return 1
    print(f"Routing-Kern: {info['version']} ({info['os']}/{info['arch']})")
    if info["version"] != __version__:
        print("Warnung: Plugin und Routing-Kern haben verschiedene Versionen.")
    print(f"Platine: {board_summary()}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
