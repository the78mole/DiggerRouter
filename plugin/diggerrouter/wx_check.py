"""Checks before opening a window whether wxPython is available.

Under Windows and macOS KiCad installs wxPython with the plugin. For Linux
there is no ready-made package on PyPI. There the plugin uses the wxPython of
the distribution, which the plugin environment of KiCad sees as long as KiCad
uses the Python of the distribution. If that is not the case, the plugin
explains what to do.

@relation(ARCH-018, scope=file)
"""

from __future__ import annotations

import sys

from .i18n import tr


def wx_problem() -> str | None:
    """Error message if wxPython cannot be loaded, otherwise ``None``."""
    try:
        import wx  # noqa: F401
        import wx.dataview  # noqa: F401
    except Exception as error:  # noqa: BLE001 - load errors of libraries too
        return f"{type(error).__name__}: {error}"
    return None


def wx_summary() -> str:
    """One line for the version display."""
    problem = wx_problem()
    if problem:
        return tr("missing ({problem})", problem=problem)
    import wx

    return wx.version()


def missing_wx_text(problem: str) -> str:
    version = ".".join(str(part) for part in sys.version_info[:3])
    lines = [
        tr("DiggerRouter cannot open a window: wxPython is missing."),
        tr("Python in use: {python} (version {version}).", python=sys.executable, version=version),
        tr("Error: {problem}", problem=problem),
    ]
    if sys.platform.startswith("linux"):
        lines += [
            tr("How to fix it:"),
            tr(
                "1. Install the wxPython of the distribution, on Debian, Ubuntu and Mint: sudo "
                "apt install python3-wxgtk4.0",
            ),
            tr(
                "2. In KiCad under Preferences > Plugins, enter the Python of the distribution as "
                "the Python interpreter, usually /usr/bin/python3.",
            ),
            tr(
                "3. There, right-click an action of DiggerRouter, choose \"Recreate Plugin "
                "Environment\" and restart KiCad.",
            ),
        ]
    else:
        lines += [
            tr(
                "In KiCad under Preferences > Plugins, right-click an action of DiggerRouter, "
                "choose \"Recreate Plugin Environment\" and restart KiCad.",
            ),
        ]
    return "\n".join(lines)


def explain_missing_wx(problem: str) -> None:
    """Reports the problem in the status bar of KiCad and, if possible, in a window."""
    text = missing_wx_text(problem)
    print(text, file=sys.stderr)
    try:
        # Without wxPython only Tk remains for a window of its own, if
        # available.
        import tkinter
        from tkinter import messagebox

        root = tkinter.Tk()
        root.withdraw()
        messagebox.showerror("DiggerRouter", text)
        root.destroy()
    except Exception:  # noqa: BLE001 - the message is already in the status bar
        pass
