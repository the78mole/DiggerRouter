"""Aktion "Ausgewähltes Netz routen" (PCB-001).

Routet die Netze, die im PCB-Editor ausgewählt sind: Pads, Leiterbahnen,
Vias, Kupferflächen oder Bauteile, auch wenn die Auswahl aus dem Schaltplan
kommt (PCB-002). Ist nichts ausgewählt, fragt die Aktion, ob sie alle
unfertigen Netze routen soll (PCB-004).

Die IPC-API von KiCad nennt nur die Auswahl. Ein Netz, das im PCB-Editor nur
hervorgehoben ist, kann die Aktion nicht erkennen.
"""

from __future__ import annotations

import sys

from diggerrouter import actions
from diggerrouter.signal_list import display_name
from diggerrouter.wx_check import explain_missing_wx, wx_problem

TITLE = "DiggerRouter"


def main() -> int:
    from diggerrouter.kicad_backend import BackendBusy, BackendNoBoard, BackendUnavailable, KiCadBackend

    problem = wx_problem()
    app = None
    if not problem:
        import wx

        app = wx.App(False)
        app.SetAppName(TITLE)

    def say(text: str, error: bool = False) -> None:
        print(text, file=sys.stderr if error else sys.stdout)
        if app is not None:
            import wx

            wx.MessageBox(text, TITLE, wx.OK | (wx.ICON_ERROR if error else wx.ICON_INFORMATION))

    backend = KiCadBackend()
    try:
        selected, nets = backend.selection()
        # Die Netze gelten für diese Platine, auch wenn die Rückfrage dauert.
        board_name = backend.board_name
        if selected and not nets:
            say("Die Auswahl enthält kein Netz. Bitte ein Pad, eine Leiterbahn, ein Via oder ein Bauteil auswählen.")
            return 0
        if not nets:
            unfinished = backend.unfinished_nets()
            if not unfinished:
                say("Es ist kein Netz ausgewählt, und alle Netze der Platine sind fertig geroutet.")
                return 0
            if app is None:
                # Ohne Oberfläche kann die Aktion nicht nachfragen.
                explain_missing_wx(problem)
                return 1
            import wx

            count = "das eine unfertige Netz" if len(unfinished) == 1 else f"alle {len(unfinished)} unfertigen Netze"
            dialog = wx.MessageDialog(
                None,
                f"Es ist kein Netz ausgewählt. Stattdessen {count} routen?",
                TITLE,
                wx.YES_NO | wx.NO_DEFAULT | wx.ICON_QUESTION,
            )
            dialog.SetYesNoLabels("Routen", "Abbrechen")
            dialog.CentreOnScreen()
            try:
                if dialog.ShowModal() != wx.ID_YES:
                    return 0
            finally:
                dialog.Destroy()
            nets = unfinished

        busy = None
        if app is not None:
            import wx

            label = display_name(nets[0]) if len(nets) == 1 else f"{len(nets)} Netze"
            busy = wx.BusyInfo(f"DiggerRouter routet {label} …")
            wx.YieldIfNeeded()
        try:
            result = backend.route(nets, board_name)
        finally:
            del busy
    except (BackendUnavailable, BackendNoBoard, BackendBusy, actions.BoardChanged) as error:
        say(f"Routen nicht möglich: {error}", error=True)
        return 1
    except Exception as error:  # noqa: BLE001 - der Nutzer muss es erfahren (UR-011)
        say(f"Routen fehlgeschlagen: {error}", error=True)
        return 1

    text = actions.route_summary(result, display_name)
    hint = actions.zone_hint(result, display_name)
    if result.incomplete:
        details = actions.open_connections(result.incomplete, display_name)
        parts = (text, f"Offene Verbindungen:\n{details}", hint)
        say("\n\n".join(part for part in parts if part), error=True)
    elif not result.nets:
        say("Die ausgewählten Netze sind schon fertig geroutet.")
    else:
        # Die neuen Leiterbahnen sieht der Nutzer im PCB-Editor. Der Text
        # steht in den Meldungen von KiCad.
        print("\n".join(part for part in (text, hint) if part))
    return 0


if __name__ == "__main__":
    sys.exit(main())
