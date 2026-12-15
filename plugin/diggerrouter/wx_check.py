"""Prüft vor dem Öffnen eines Fensters, ob wxPython vorhanden ist.

Unter Windows und macOS installiert KiCad wxPython mit dem Plugin. Für Linux
gibt es auf PyPI kein fertiges Paket. Dort nutzt das Plugin das wxPython der
Distribution, das KiCads Plugin-Umgebung sieht, solange KiCad das Python der
Distribution verwendet. Ist das nicht so, erklärt das Plugin, was zu tun ist.

@relation(ARCH-018, scope=file)
"""

from __future__ import annotations

import sys

from .i18n import tr


def wx_problem() -> str | None:
    """Fehlermeldung, wenn sich wxPython nicht laden lässt, sonst ``None``."""
    try:
        import wx  # noqa: F401
        import wx.dataview  # noqa: F401
    except Exception as error:  # noqa: BLE001 - auch Ladefehler von Bibliotheken
        return f"{type(error).__name__}: {error}"
    return None


def wx_summary() -> str:
    """Eine Zeile für die Versionsanzeige."""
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
    """Meldet das Problem in der Statusleiste von KiCad und, wenn möglich, in einem Fenster."""
    text = missing_wx_text(problem)
    print(text, file=sys.stderr)
    try:
        # Ohne wxPython bleibt für ein eigenes Fenster nur Tk, falls vorhanden.
        import tkinter
        from tkinter import messagebox

        root = tkinter.Tk()
        root.withdraw()
        messagebox.showerror("DiggerRouter", text)
        root.destroy()
    except Exception:  # noqa: BLE001 - die Meldung steht schon in der Statusleiste
        pass
