"""Dialoge rund um ein laufendes Routen, gemeinsam für beide Knöpfe."""

from __future__ import annotations

from typing import Callable

import wx

from . import actions
from .i18n import tr


def ask_unlock(parent: wx.Window | None, count: int) -> bool:
    """Fragt, ob auch gesperrte Leiterbahnen und Vias weichen dürfen (RTE-035).

    @relation(RTE-035, scope=function)
    """
    dialog = wx.MessageDialog(
        parent,
        actions.locked_question(count),
        tr("DiggerRouter: Move locked items?"),
        wx.YES_NO | wx.NO_DEFAULT | wx.ICON_WARNING | wx.STAY_ON_TOP,
    )
    dialog.SetYesNoLabels(tr("Move"), tr("Leave in place"))
    if parent is None:
        dialog.CentreOnScreen()
    try:
        return dialog.ShowModal() == wx.ID_YES
    finally:
        dialog.Destroy()


def ask_cancel_choice(parent: wx.Window | None, state: actions.Cancelled, display: Callable[[str], str] = str) -> str:
    """Fragt nach einem Abbruch, was mit dem Verlegten geschehen soll (RTE-042).

    Antwortet mit ``actions.KEEP``, ``actions.DROP_ACTIVE`` oder
    ``actions.RESTORE``. Die Wahl "löschen" gibt es nur, wenn der Lauf für das
    Netz, an dem er gerade arbeitete, schon etwas verlegt hat.

    @relation(RTE-042, scope=function)
    """
    dialog = wx.Dialog(parent, title=tr("DiggerRouter: Routing cancelled"), style=wx.CAPTION | wx.STAY_ON_TOP)
    text = wx.StaticText(dialog, label=actions.cancel_question(state, display))
    text.Wrap(dialog.FromDIP(480))
    choices = [(actions.KEEP, tr("Keep"), tr("Everything stays that was laid until the cancellation."))]
    if state.active:
        tip = tr(
            "Removes what this run has laid for the net {net}. Finished nets stay.",
            net=display(state.active),
        )
        choices.append((actions.DROP_ACTIVE, tr("Delete unfinished net"), tip))
    choices.append((actions.RESTORE, tr("State before routing"), tr("Removes everything that this run has laid.")))

    answer = [actions.KEEP]
    row = wx.BoxSizer(wx.HORIZONTAL)
    for index, (choice, label, tip) in enumerate(choices):
        button = wx.Button(dialog, wx.ID_OK if index == 0 else wx.ID_ANY, label)
        button.SetToolTip(tip)

        def on_click(event: wx.CommandEvent, choice: str = choice) -> None:
            answer[0] = choice
            dialog.EndModal(wx.ID_OK)

        button.Bind(wx.EVT_BUTTON, on_click)
        if index == 0:
            button.SetDefault()
        row.Add(button, 0, wx.LEFT if index else 0, dialog.FromDIP(8))
    layout = wx.BoxSizer(wx.VERTICAL)
    layout.Add(text, 0, wx.ALL, dialog.FromDIP(12))
    layout.Add(row, 0, wx.ALIGN_RIGHT | wx.LEFT | wx.RIGHT | wx.BOTTOM, dialog.FromDIP(12))
    dialog.SetSizerAndFit(layout)
    # Escape behält alles: Das lässt sich mit Strg+Z noch zurücknehmen.
    dialog.SetEscapeId(wx.ID_OK)
    if parent is None:
        dialog.CentreOnScreen()
    else:
        dialog.CentreOnParent()
    try:
        dialog.ShowModal()
    finally:
        dialog.Destroy()
    return answer[0]
