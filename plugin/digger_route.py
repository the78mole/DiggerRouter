"""Action "Route selected net" (PCB-001).

Routes the nets that are selected in the PCB editor: pads, tracks, vias,
copper zones or components, also when the selection comes from the schematic
(PCB-002). If nothing is selected, the action asks whether it shall route all
unfinished nets (PCB-004).

The IPC API of KiCad only tells the selection. The action cannot detect a net
that is merely highlighted in the PCB editor.

@relation(PCB-001, PCB-002, PCB-004, scope=file)
"""

from __future__ import annotations

import queue
import sys
import threading

from diggerrouter import actions, route_messages, i18n
from diggerrouter.i18n import tr
from diggerrouter.signal_list import display_name
from diggerrouter.wx_check import explain_missing_wx, wx_problem

TITLE = "DiggerRouter"


def route_with_progress(backend, nets: list[str], board_name: str | None):
    """Routes in a thread of its own and shows the state meanwhile.

    The dialog names the net that is being routed and lets the user cancel
    (RTE-041). After a cancellation it asks what shall stay (RTE-042). If
    locked items are in the way, it asks whether they may give way (RTE-035).

    @relation(RTE-041, RTE-042, RTE-035, scope=function)
    """
    import wx

    from diggerrouter.route_dialogs import ask_cancel_choice, ask_unlock

    if len(nets) == 1:
        start = tr("Routing {name} …", name=display_name(nets[0]))
    else:
        start = tr("Routing {count} nets …", count=len(nets))
    cancel = threading.Event()
    state: dict = {"text": start, "question": None, "result": None, "error": None}
    reply: queue.Queue = queue.Queue()

    def decide(cancelled: actions.CancelledState) -> str:
        state["question"] = cancelled
        return reply.get()

    def unlock(count: int) -> bool:
        """@relation(RTE-035, scope=function)"""
        # Locked items are in the way (RTE-035). Without an answer: no.
        state["question"] = count
        return reply.get() is True

    def work() -> None:
        try:
            state["result"] = backend.route(
                nets,
                board_name,
                progress=lambda event: state.update(text=route_messages.progress_text(event, display_name)),
                cancel=cancel,
                decide=decide,
                unlock=unlock,
            )
        except Exception as error:  # noqa: BLE001 - the caller reports it
            state["error"] = error

    thread = threading.Thread(target=work, name="diggerrouter-route", daemon=True)
    thread.start()
    dialog = wx.ProgressDialog(
        TITLE,
        state["text"],
        style=wx.PD_APP_MODAL | wx.PD_CAN_ABORT | wx.PD_ELAPSED_TIME,
    )
    dialog.CentreOnScreen()
    try:
        while thread.is_alive():
            if state["question"] is not None:
                question, state["question"] = state["question"], None
                if isinstance(question, int):
                    reply.put(ask_unlock(dialog, question))
                else:
                    reply.put(ask_cancel_choice(dialog, question, display_name))
            text = tr("Cancelling routing …") if cancel.is_set() else state["text"]
            keep_going, _ = dialog.Pulse(text)
            if not keep_going:
                cancel.set()
            wx.MilliSleep(50)
    finally:
        cancel.set()
        # The thread must not wait for an answer that no longer comes.
        reply.put(actions.KEEP)
        dialog.Destroy()
        wx.YieldIfNeeded()
    thread.join()
    if state["error"] is not None:
        raise state["error"]
    return state["result"]


def main() -> int:
    """@relation(UR-011, ARCH-007, scope=function)"""
    from diggerrouter.kicad_backend import (
        BackendBusy,
        BackendNoBoard,
        BackendUnavailable,
        KiCadBackend,
        kicad_version,
        plugin_settings_path,
        shows_plugin_output,
    )

    i18n.setup(plugin_settings_path())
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

    def quiet(text: str) -> None:
        """For the messages of KiCad. Before 10.0.1 KiCad does not show them: a window appears
        there."""
        if shows_plugin_output(kicad_version()):
            print(text)
        else:
            say(text)

    backend = KiCadBackend()
    try:
        selected, nets = backend.selection()
        # The nets apply to this board, even if the question takes a while.
        board_name = backend.board_name
        if selected and not nets:
            say(tr("The selection contains no net. Please select a pad, a track, a via or a component."))
            return 0
        if not nets:
            unfinished = backend.unfinished_nets()
            if not unfinished:
                say(tr("No net is selected, and all nets of the board are completely routed."))
                return 0
            if app is None:
                # Without a user interface the action cannot ask.
                explain_missing_wx(problem)
                return 1
            import wx

            if len(unfinished) == 1:
                question = tr("No net is selected. Route the one unfinished net instead?")
            else:
                question = tr("No net is selected. Route all {count} unfinished nets instead?", count=len(unfinished))
            dialog = wx.MessageDialog(
                None,
                question,
                TITLE,
                wx.YES_NO | wx.NO_DEFAULT | wx.ICON_QUESTION,
            )
            dialog.SetYesNoLabels(tr("Route"), tr("Cancel"))
            dialog.CentreOnScreen()
            try:
                if dialog.ShowModal() != wx.ID_YES:
                    return 0
            finally:
                dialog.Destroy()
            nets = unfinished

        if app is None:
            result = backend.route(nets, board_name)
        else:
            result = route_with_progress(backend, nets, board_name)
    except (BackendUnavailable, BackendNoBoard, BackendBusy, actions.BoardChanged) as error:
        say(tr("Routing is not possible: {error}", error=error), error=True)
        return 1
    except Exception as error:  # noqa: BLE001 - the user has to learn about it (UR-011)
        say(tr("Routing failed: {error}", error=error), error=True)
        return 1

    text = route_messages.route_summary(result, display_name)
    hint = route_messages.zone_hint(result, display_name)
    if result.end == "cancelled":
        # The user has cancelled and already decided what stays.
        if hint and result.tracks + result.vias:
            print(text)
            say(hint)
        else:
            quiet(text)
    elif result.incomplete or result.reopened:
        details = route_messages.open_connections([*result.incomplete, *result.reopened], display_name)
        parts = (text, tr("Open connections:\n{details}", details=details), hint)
        say("\n\n".join(part for part in parts if part), error=True)
    elif not result.nets:
        say(tr("The selected nets are already completely routed."))
    elif result.excluded and not result.tracks + result.vias:
        # Without the hint it would look as if nothing had happened.
        say(text)
    else:
        # The user sees the new tracks in the PCB editor. The text is in the
        # messages of KiCad.
        quiet("\n".join(part for part in (text, hint) if part))
    return 0


if __name__ == "__main__":
    sys.exit(main())
