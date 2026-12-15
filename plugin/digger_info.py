"""Action "DiggerRouter": shows the versions and the routing state of the board.

This action lets the user check the installation through the plugin manager: it
starts the routing core, reads the open board and counts the nets per routing
state. From version 10.0.1 on, KiCad shows the output in the messages at the
bottom right of the status bar. With older versions, including KiCad 9, the
action shows it in a window.

@relation(PCB-007, scope=file)
"""

from __future__ import annotations

import sys

from diggerrouter import __version__
from diggerrouter.i18n import tr
from diggerrouter.wx_check import wx_problem, wx_summary
from diggerrouter.core_process import (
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
    except Exception as error:  # noqa: BLE001 - every cause is reported
        return tr("not reachable ({error})", error=error)


def board_summary() -> str:
    """Reads the open board and counts the nets per routing state."""
    try:
        from kipy import KiCad

        from diggerrouter.kicad_board import read_board, summarize

        board = KiCad().get_board()
        counts = summarize(board_status(read_board(board)))
    except Exception as error:  # noqa: BLE001 - every cause is reported
        return tr("not readable ({error})", error=error)
    total = sum(counts.values())
    return (
        tr(
            "{total} nets, of which {routed} complete, {partial} partial and {unrouted} not "
            "routed, {single} with only one endpoint",
            total=total,
            routed=counts['routed'],
            partial=counts['partial'],
            unrouted=counts['unrouted'],
            single=counts['single'],
        )
    )


def report(say) -> int:
    """Reports versions and routing state line by line through ``say``."""
    say(f"DiggerRouter {__version__}")
    say(f"KiCad: {kicad_version()}")
    say(tr("Platform: {platform}", platform=platform_tag()))
    say(f"Python: {sys.version.split()[0]} ({sys.executable})")
    say(f"wxPython: {wx_summary()}")
    try:
        path = find_core()
        info = core_version(path)
    except CoreNotFoundError as error:
        say(tr("Routing core: {error}", error=error))
        return 1
    except Exception as error:  # noqa: BLE001
        say(tr("Routing core: start failed ({error})", error=error))
        return 1
    say(tr("Routing core: {version} ({os}/{arch})", version=info['version'], os=info['os'], arch=info['arch']))
    if info["version"] != __version__:
        say(tr("Warning: plugin and routing core have different versions."))
    say(tr("Board: {summary}", summary=board_summary()))
    return 0


def main() -> int:
    """@relation(ARCH-007, scope=function)"""
    from diggerrouter import i18n
    from diggerrouter.kicad_backend import kicad_version, plugin_settings_path, shows_plugin_output

    i18n.setup(plugin_settings_path())
    lines: list[str] = []

    def say(line: str) -> None:
        print(line)
        lines.append(line)

    code = report(say)
    if not shows_plugin_output(kicad_version()) and not wx_problem():
        # Before KiCad 10.0.1 the user would not see the output (ARCH-007).
        import wx

        app = wx.App(False)
        wx.MessageBox("\n".join(lines), "DiggerRouter", wx.OK | (wx.ICON_ERROR if code else wx.ICON_INFORMATION))
        app.Destroy()
    return code


if __name__ == "__main__":
    sys.exit(main())
