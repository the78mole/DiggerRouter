"""Fenster "Einstellungen" für das Routen (UR-012, RK-022, RK-091).

@relation(UR-012, RK-022, RK-091, scope=file)
"""

from __future__ import annotations

import wx

from . import routing_options
from .i18n import tr
from .routing_options import ANGLES, DIRECTIONS, USAGES, LayerOption, RoutingOptions

#: So viele Lagen zeigt das Fenster, ohne zu rollen.
MAX_LAYER_ROWS = 8


class SettingsDialog(wx.Dialog):
    """Lagen, Vias, Netzklassen und Grenzen des Laufs.

    ``layers``, ``classes`` und ``zones`` nennen, was die Platine kennt. ``options()``
    liefert nach "OK" die Eingaben. Einstellungen für Lagen, Netzklassen
    und Kupferflächen, die die Platine gerade nicht kennt, bleiben erhalten.
    """

    def __init__(
        self,
        parent: wx.Window | None,
        options: RoutingOptions,
        layers: list[str],
        classes: list[str],
        zones: list | None = None,
    ):
        """@relation(RK-092, RK-091, RK-056, RK-055, RK-033, scope=function)"""
        style = wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER | wx.STAY_ON_TOP
        super().__init__(parent, title=tr("DiggerRouter: Settings"), style=style)
        self._initial = options
        self._layers = list(layers)
        self._classes = list(classes)
        #: Kupferflächen der Platine: ``id``, ``net`` und ``label``.
        self._zones = list(zones or [])
        self._net_angles: dict[str, str] = dict(options.net_angles)
        gap = self.FromDIP(8)

        # -- Lagen ----------------------------------------------------
        layer_box = wx.StaticBoxSizer(wx.VERTICAL, self, tr("Layers"))
        box = layer_box.GetStaticBox()
        # Eine Platine hat bis zu 32 Kupferlagen (RK-092): Ab einigen Lagen
        # rollt die Liste, damit das Fenster auf den Bildschirm passt.
        many = len(self._layers) > MAX_LAYER_ROWS
        self.layer_panel = wx.ScrolledWindow(box, style=wx.VSCROLL) if many else wx.Panel(box)
        panel = self.layer_panel
        grid = wx.FlexGridSizer(cols=3, vgap=self.FromDIP(4), hgap=gap)
        for title in (tr("Layer"), tr("Usage"), tr("Preferred direction")):
            grid.Add(wx.StaticText(panel, label=title))
        self.usage: dict[str, wx.Choice] = {}
        self.direction: dict[str, wx.Choice] = {}
        for name in self._layers:
            grid.Add(wx.StaticText(panel, label=name), 0, wx.ALIGN_CENTER_VERTICAL)
            usage = wx.Choice(panel, choices=[tr(label) for _, label in USAGES])
            usage.SetToolTip(
                tr(
                    "prefer: tracks primarily here. avoid: only if there is no connection without "
                    "this layer. exclude: no track on this layer.",
                )
            )
            direction = wx.Choice(panel, choices=[tr(label) for _, label in DIRECTIONS])
            direction.SetToolTip(tr("Tracks on this layer run primarily in this direction."))
            grid.Add(usage)
            grid.Add(direction)
            self.usage[name], self.direction[name] = usage, direction
        panel.SetSizer(grid)
        if many:
            panel.SetScrollRate(0, self.FromDIP(10))
            width, height = grid.GetMinSize()
            rows = len(self._layers) + 1
            scrollbar = wx.SystemSettings.GetMetric(wx.SYS_VSCROLL_X, self)
            panel.SetMinSize((width + scrollbar + gap, height * (MAX_LAYER_ROWS + 1) // rows))
        layer_box.Add(panel, 0, wx.ALL, gap)

        # -- Vias -----------------------------------------------------
        via_box = wx.StaticBoxSizer(wx.VERTICAL, self, "Vias")
        box = via_box.GetStaticBox()
        self.vias_allowed = wx.CheckBox(box, label=tr("Place vias"))
        self.vias_allowed.SetToolTip(tr(
            "Without the check mark the core only connects what works without a layer change.",
        ))
        self.via_in_pad = wx.CheckBox(box, label=tr("Allow a via in an SMD pad of the same net"))
        self.via_in_pad.SetToolTip(
            tr(
                "A via in a pad draws solder away during soldering if it is not filled. In large "
                "thermal pads a via is always allowed.",
            )
        )
        cost_row = wx.BoxSizer(wx.HORIZONTAL)
        cost_row.Add(wx.StaticText(box, label=tr("Cost of a via:")), 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, gap)
        self.via_cost = wx.SpinCtrlDouble(
            box,
            min=routing_options.VIA_COST_MIN,
            max=routing_options.VIA_COST_MAX,
            inc=0.5,
            initial=routing_options.VIA_COST_DEFAULT,
        )
        self.via_cost.SetDigits(1)
        cost_row.Add(self.via_cost, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, gap)
        cost_row.Add(wx.StaticText(box, label=tr("mm of track")), 0, wx.ALIGN_CENTER_VERTICAL)
        #: Was der eingegebene Wert bewirkt (RK-091).
        self.via_hint = wx.StaticText(box, label="")

        def other_cost(label: str, tip: str) -> tuple[wx.BoxSizer, wx.SpinCtrlDouble]:
            """Zeile für die Kosten eines weiteren Via-Typs (RK-022)."""
            row = wx.BoxSizer(wx.HORIZONTAL)
            row.Add(wx.StaticText(box, label=label), 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, gap)
            spin = wx.SpinCtrlDouble(
                box,
                min=routing_options.VIA_COST_MIN,
                max=routing_options.VIA_COST_MAX,
                inc=0.5,
                initial=routing_options.VIA_COST_OTHER_DEFAULT,
            )
            spin.SetDigits(1)
            spin.SetToolTip(tip)
            row.Add(spin, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, gap)
            row.Add(wx.StaticText(box, label=tr("mm of track")), 0, wx.ALIGN_CENTER_VERTICAL)
            return row, spin

        # @relation(RK-020, RK-022, scope=range_start)
        allowed = tr("The core only takes them if the board allows them in its setup. ")
        blind_row, self.via_cost_blind = other_cost(
            tr("Via across a part of the layers:"),
            allowed + tr("Per layer change the cheapest type wins, at equal cost the through via."),
        )
        micro_row, self.via_cost_micro = other_cost(
            tr("Microvia:"),
            allowed + tr(
                "A microvia connects two neighbouring layers and has the dimensions from the net "
                "class.",
            ),
        )
        # @relation(RK-020, RK-022, scope=range_end)
        via_box.Add(self.vias_allowed, 0, wx.LEFT | wx.RIGHT | wx.TOP, gap)
        via_box.Add(self.via_in_pad, 0, wx.LEFT | wx.RIGHT | wx.TOP, gap)
        via_box.Add(cost_row, 0, wx.LEFT | wx.RIGHT | wx.TOP, gap)
        via_box.Add(blind_row, 0, wx.LEFT | wx.RIGHT | wx.TOP, gap)
        via_box.Add(micro_row, 0, wx.LEFT | wx.RIGHT | wx.TOP, gap)
        via_box.Add(self.via_hint, 0, wx.EXPAND | wx.ALL, gap)
        self.via_cost.Bind(wx.EVT_SPINCTRLDOUBLE, lambda event: self._show_hint())
        self.via_cost.Bind(wx.EVT_TEXT, lambda event: self._show_hint())
        self.vias_allowed.Bind(wx.EVT_CHECKBOX, lambda event: self._enable())

        # -- Netzklassen ----------------------------------------------
        class_box = wx.StaticBoxSizer(wx.VERTICAL, self, tr("Net classes"))
        box = class_box.GetStaticBox()
        grid = wx.FlexGridSizer(cols=7, vgap=self.FromDIP(4), hgap=2 * gap)
        for title in (
            tr("Net class"),
            tr("route first"),
            tr("do not route"),
            tr("do not shove"),
            tr("pull tight"),
            tr("also across zones"),
            tr("Angles"),
        ):
            grid.Add(wx.StaticText(box, label=title))
        self.priority: dict[str, wx.CheckBox] = {}
        self.exclude: dict[str, wx.CheckBox] = {}
        #: Der Kern strafft die Leiterbahnen der Klasse (RK-056).
        self.tighten: dict[str, wx.CheckBox] = {}
        #: Das Kupfer der Klasse weicht beim Schieben nicht (RK-055).
        self.fixed: dict[str, wx.CheckBox] = {}
        #: Leiterbahnen auch dort, wo eine Kupferfläche schon verbindet (RK-036).
        # @relation(RK-036, scope=line)
        self.loops: dict[str, wx.CheckBox] = {}
        self.class_angles: dict[str, wx.Choice] = {}
        for name in self._classes:
            grid.Add(wx.StaticText(box, label=name), 0, wx.ALIGN_CENTER_VERTICAL)
            priority, exclude = wx.CheckBox(box), wx.CheckBox(box)
            priority.SetToolTip(tr(
                "Nets of this class get the best path: the core routes them before all others.",
            ))
            exclude.SetToolTip(tr("The core does not touch nets of this class."))
            grid.Add(priority, 0, wx.ALIGN_CENTER_HORIZONTAL)
            grid.Add(exclude, 0, wx.ALIGN_CENTER_HORIZONTAL)
            fixed = wx.CheckBox(box)
            fixed.SetToolTip(
                tr(
                    "Tracks and vias of this class stay in place, even if another net needs room "
                    "at the level \"shove\".",
                )
            )
            grid.Add(fixed, 0, wx.ALIGN_CENTER_HORIZONTAL)
            self.fixed[name] = fixed
            tighten = wx.CheckBox(box)
            tighten.SetToolTip(
                tr(
                    "The core removes unnecessary bends from the tracks of this class. Without "
                    "the check mark they stay as the search found them.",
                )
            )
            grid.Add(tighten, 0, wx.ALIGN_CENTER_HORIZONTAL)
            self.tighten[name] = tighten
            loops = wx.CheckBox(box)
            loops.SetToolTip(
                tr(
                    "The core connects the nets of this class with tracks also where a copper "
                    "zone already connects them. Without the check mark the zone is sufficient.",
                )
            )
            grid.Add(loops, 0, wx.ALIGN_CENTER_HORIZONTAL)
            self.loops[name] = loops
            angles = wx.Choice(box, choices=[tr("like default"), *(tr(label) for _, label in ANGLES)])
            angles.SetToolTip(tr("Angles of the tracks for the nets of this class."))
            grid.Add(angles)
            self.priority[name], self.exclude[name] = priority, exclude
            self.class_angles[name] = angles
            exclude.Bind(wx.EVT_CHECKBOX, lambda event: self._enable())
        class_box.Add(grid, 0, wx.ALL, gap)
        # @relation(RK-042, scope=range_start)
        rip_row = wx.BoxSizer(wx.HORIZONTAL)
        rip_row.Add(
            wx.StaticText(box, label=tr("Ripping up copper of a net with priority costs:")),
            0,
            wx.ALIGN_CENTER_VERTICAL | wx.RIGHT,
            gap,
        )
        self.priority_rip_cost = wx.SpinCtrlDouble(
            box,
            min=routing_options.PRIORITY_RIP_MIN,
            max=routing_options.PRIORITY_RIP_MAX,
            inc=10,
            initial=routing_options.PRIORITY_RIP_DEFAULT,
        )
        self.priority_rip_cost.SetDigits(0)
        self.priority_rip_cost.SetToolTip(
            tr(
                "Applies at the level \"rip up\", per track or via: a net with priority only gives "
                "way when the detour would be longer. Other nets cost 2 mm.",
            )
        )
        rip_row.Add(self.priority_rip_cost, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, gap)
        rip_row.Add(wx.StaticText(box, label=tr("mm of track")), 0, wx.ALIGN_CENTER_VERTICAL)
        class_box.Add(rip_row, 0, wx.LEFT | wx.RIGHT | wx.BOTTOM, gap)
        # @relation(RK-042, scope=range_end)

        # -- Winkel ---------------------------------------------------
        angle_box = wx.StaticBoxSizer(wx.VERTICAL, self, tr("Angles of the tracks"))
        box = angle_box.GetStaticBox()
        angle_row = wx.BoxSizer(wx.HORIZONTAL)
        angle_row.Add(wx.StaticText(box, label=tr("Default:")), 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, gap)
        self.angles = wx.Choice(box, choices=[tr(label) for _, label in ANGLES])
        self.angles.Bind(wx.EVT_CHOICE, lambda event: self._show_hint())
        angle_row.Add(self.angles, 0, wx.ALIGN_CENTER_VERTICAL)
        self.angles_hint = wx.StaticText(box, label="")
        #: Netze mit eigener Wahl. Sie entsteht im Kontextmenü der Signalliste.
        self.net_angles = wx.StaticText(box, label="")
        angle_box.Add(angle_row, 0, wx.LEFT | wx.RIGHT | wx.TOP, gap)
        angle_box.Add(self.angles_hint, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.TOP, gap)
        angle_box.Add(self.net_angles, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.TOP, gap)
        angle_box.AddSpacer(gap)

        # -- Kupferflächen (RK-033) -------------------------------------
        zone_box = wx.StaticBoxSizer(wx.VERTICAL, self, tr("Tracks through foreign copper zones"))
        box = zone_box.GetStaticBox()
        grid = wx.FlexGridSizer(cols=3, vgap=self.FromDIP(4), hgap=gap)
        for title in (tr("Copper zone"), tr("For foreign nets"), tr("Cost factor")):
            grid.Add(wx.StaticText(box, label=title))
        #: Je Zeile: Auswahl und Faktor. Schlüssel: ``("", "")`` für die
        #: Vorgabe, ``("net", Netz)`` und ``("zone", ID)``.
        self.zone_rows: dict[tuple[str, str], tuple[wx.Choice, wx.SpinCtrlDouble]] = {}
        rows: list[tuple[tuple[str, str], str, str | None]] = [(("", ""), tr("Default for all zones"), None)]
        for net in sorted({zone.net for zone in self._zones}):
            rows.append((("net", net), tr("All zones of {net}", net=net), tr("like default")))
            rows.extend(
                (("zone", zone.id), f"    {zone.label}", tr("like all of {net}", net=net))
                for zone in self._zones
                if zone.net == net
            )
        for key, label, inherit in rows:
            grid.Add(wx.StaticText(box, label=label), 0, wx.ALIGN_CENTER_VERTICAL)
            choices = ([inherit] if inherit else []) + [tr("cost factor"), tr("obstacle")]
            mode = wx.Choice(box, choices=choices)
            mode.SetToolTip(
                tr(
                    "cost factor: the length of a foreign track in the zone counts that many "
                    "times. obstacle: no foreign track and no foreign via in the zone.",
                )
            )
            factor = wx.SpinCtrlDouble(
                box,
                min=routing_options.ZONE_COST_MIN,
                max=routing_options.ZONE_COST_MAX,
                inc=0.5,
                initial=routing_options.ZONE_COST_DEFAULT,
            )
            factor.SetDigits(1)
            grid.Add(mode, 0, wx.ALIGN_CENTER_VERTICAL)
            grid.Add(factor, 0, wx.ALIGN_CENTER_VERTICAL)
            self.zone_rows[key] = (mode, factor)
            mode.Bind(wx.EVT_CHOICE, lambda event: (self._enable(), self._show_hint()))
            factor.Bind(wx.EVT_SPINCTRLDOUBLE, lambda event: self._show_hint())
            factor.Bind(wx.EVT_TEXT, lambda event: self._show_hint())
        self.zone_hint = wx.StaticText(box, label="")
        zone_box.Add(grid, 0, wx.LEFT | wx.RIGHT | wx.TOP, gap)
        zone_box.Add(self.zone_hint, 0, wx.EXPAND | wx.ALL, gap)

        # -- Eingriffstiefe -------------------------------------------
        level_box = wx.StaticBoxSizer(wx.VERTICAL, self, tr("Intervention level"))
        box = level_box.GetStaticBox()
        grid = wx.FlexGridSizer(cols=2, vgap=self.FromDIP(4), hgap=gap)
        self.level = wx.Choice(box, choices=[tr(label) for _, label in routing_options.LEVELS])
        self.level.SetToolTip(tr("What DiggerRouter may do with existing tracks and vias of other nets."))
        self.shove_depth = wx.SpinCtrl(
            box,
            min=routing_options.SHOVE_DEPTH_MIN,
            max=routing_options.SHOVE_DEPTH_MAX,
            initial=routing_options.SHOVE_DEPTH_DEFAULT,
        )
        self.shove_depth.SetToolTip(
            tr(
                "Copper that gives way may itself displace further copper. The number says how "
                "long this chain becomes at most. Larger values find more connections and take "
                "longer.",
            )
        )
        for label, control in ((tr("Existing copper:"), self.level), (tr("Shove depth:"), self.shove_depth)):
            grid.Add(wx.StaticText(box, label=label), 0, wx.ALIGN_CENTER_VERTICAL)
            grid.Add(control)
        self.level_hint = wx.StaticText(box, label="")
        level_box.Add(grid, 0, wx.LEFT | wx.RIGHT | wx.TOP, gap)
        level_box.Add(self.level_hint, 0, wx.EXPAND | wx.ALL, gap)
        self.level.Bind(wx.EVT_CHOICE, lambda event: (self._enable(), self._show_hint()))

        # -- Grenzen --------------------------------------------------
        limit_box = wx.StaticBoxSizer(wx.VERTICAL, self, tr("End of routing"))
        box = limit_box.GetStaticBox()
        grid = wx.FlexGridSizer(cols=2, vgap=self.FromDIP(4), hgap=gap)
        self.max_passes = wx.SpinCtrl(box, min=1, max=99, initial=4)
        self.max_passes.SetToolTip(tr("What stays open in one pass is tried more thoroughly by the next."))
        self.stagnation = wx.SpinCtrl(box, min=1, max=99, initial=1)
        self.stagnation.SetToolTip(tr("After this many passes in a row without a new connection, routing ends."))
        self.time_limit = wx.SpinCtrlDouble(
            box, min=routing_options.TIME_LIMIT_MIN, max=routing_options.TIME_LIMIT_MAX, inc=1, initial=10
        )
        self.time_limit.SetDigits(1)
        self.time_limit.SetToolTip(tr("After that, routing ends with the state it has reached."))
        self.optimize = wx.SpinCtrl(
            box, min=0, max=routing_options.OPTIMIZE_PASSES_MAX, initial=routing_options.OPTIMIZE_PASSES_DEFAULT
        )
        self.optimize.SetToolTip(
            tr(
                "After routing, the core lays every connection once more where it joins its net "
                "more briefly or with fewer vias. One pass takes one to two times as long as the "
                "routing itself, 0 switches it off.",
            )
        )
        self.fallbacks = wx.SpinCtrl(
            box, min=0, max=routing_options.FALLBACK_RUNS_MAX, initial=routing_options.FALLBACK_RUNS_MAX
        )
        self.fallbacks.SetToolTip(
            tr(
                "If connections stay open, the core routes once more from scratch: first with the "
                "open nets at the start of the order, then additionally without preferred "
                "directions and with half the via cost. The best result counts. Every repetition "
                "takes about as long as the routing itself, 0 switches it off.",
            )
        )
        for label, control in (
            (tr("Largest number of passes:"), self.max_passes),
            (tr("Passes without progress:"), self.stagnation),
            (tr("Repetitions with fallback strategy:"), self.fallbacks),
            (tr("Passes of post-optimisation:"), self.optimize),
            (tr("Time limit in minutes:"), self.time_limit),
        ):
            grid.Add(wx.StaticText(box, label=label), 0, wx.ALIGN_CENTER_VERTICAL)
            grid.Add(control)
        limit_box.Add(grid, 0, wx.ALL, gap)

        self.defaults = wx.Button(self, label=tr("Defaults"))
        self.defaults.SetToolTip(tr("Resets all inputs to the defaults. Saving only happens with OK."))
        self.defaults.Bind(wx.EVT_BUTTON, lambda event: self.reset())
        buttons = wx.StdDialogButtonSizer()
        ok = wx.Button(self, wx.ID_OK, "OK")
        ok.SetDefault()
        buttons.AddButton(ok)
        buttons.AddButton(wx.Button(self, wx.ID_CANCEL, tr("Cancel")))
        buttons.Realize()
        bottom = wx.BoxSizer(wx.HORIZONTAL)
        bottom.Add(self.defaults, 0)
        bottom.AddStretchSpacer(1)
        bottom.Add(buttons, 0)

        columns = wx.BoxSizer(wx.HORIZONTAL)
        left = wx.BoxSizer(wx.VERTICAL)
        left.Add(layer_box, 0, wx.EXPAND | wx.BOTTOM, gap)
        left.Add(class_box, 0, wx.EXPAND | wx.BOTTOM, gap)
        left.Add(zone_box, 0, wx.EXPAND)
        right = wx.BoxSizer(wx.VERTICAL)
        right.Add(via_box, 0, wx.EXPAND | wx.BOTTOM, gap)
        right.Add(angle_box, 0, wx.EXPAND | wx.BOTTOM, gap)
        right.Add(level_box, 0, wx.EXPAND | wx.BOTTOM, gap)
        right.Add(limit_box, 0, wx.EXPAND)
        columns.Add(left, 0, wx.EXPAND | wx.RIGHT, gap)
        columns.Add(right, 1, wx.EXPAND)
        layout = wx.BoxSizer(wx.VERTICAL)
        layout.Add(columns, 1, wx.EXPAND | wx.ALL, gap)
        layout.Add(bottom, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, gap)
        self.SetSizer(layout)

        self.show(options)
        self.Fit()
        self.SetMinSize(self.GetSize())
        if parent is None:
            self.CentreOnScreen()
        else:
            self.CentreOnParent()

    def reset(self) -> None:
        """Setzt alles auf die Vorgaben, auch was die Platine gerade nicht kennt."""
        self._initial = RoutingOptions()
        self.show(self._initial)

    def show(self, options: RoutingOptions) -> None:
        """Zeigt die Einstellungen in den Feldern."""
        usages = [value for value, _ in USAGES]
        directions = [value for value, _ in DIRECTIONS]
        for name in self._layers:
            layer = options.layer(name)
            self.usage[name].SetSelection(usages.index(layer.usage))
            self.direction[name].SetSelection(directions.index(layer.direction))
        self.vias_allowed.SetValue(options.vias_allowed)
        self.via_in_pad.SetValue(options.via_in_pad)
        self.via_cost.SetValue(options.via_cost_mm)
        self.via_cost_blind.SetValue(options.via_cost_blind_mm)
        self.via_cost_micro.SetValue(options.via_cost_micro_mm)
        self.priority_rip_cost.SetValue(options.priority_rip_cost_mm)
        angles = [value for value, _ in ANGLES]
        self.angles.SetSelection(angles.index(options.angles))
        for name in self._classes:
            self.priority[name].SetValue(name in options.priority_classes)
            self.exclude[name].SetValue(name in options.exclude_classes)
            self.tighten[name].SetValue(name not in options.loose_classes)
            self.fixed[name].SetValue(name in options.fixed_classes)
            self.loops[name].SetValue(name in options.loop_classes)
            chosen = options.class_angles.get(name)
            self.class_angles[name].SetSelection(angles.index(chosen) + 1 if chosen in angles else 0)
        self._net_angles = dict(options.net_angles)
        for key, (mode, factor) in self.zone_rows.items():
            kind, name = key
            value = {
                "": options.zone_cost,
                "net": options.zone_net_costs.get(name),
                "zone": options.zone_costs.get(name),
            }[kind]
            # Die Zeile der Vorgabe hat keinen Eintrag "wie ...".
            first = 0 if kind == "" else 1
            if value is None:
                mode.SetSelection(0)
            elif value == routing_options.OBSTACLE:
                mode.SetSelection(first + 1)
            else:
                mode.SetSelection(first)
                factor.SetValue(value)
            if value is None or value == routing_options.OBSTACLE:
                factor.SetValue(routing_options.ZONE_COST_DEFAULT)
        self.max_passes.SetValue(options.max_passes)
        self.stagnation.SetValue(options.stagnation_passes)
        self.optimize.SetValue(options.optimize_passes)
        self.fallbacks.SetValue(options.fallback_runs)
        self.level.SetSelection([value for value, _ in routing_options.LEVELS].index(options.level))
        self.shove_depth.SetValue(options.shove_depth)
        self.time_limit.SetValue(options.time_limit_min)
        self._enable()
        self._show_hint()

    def _enable(self) -> None:
        vias = self.vias_allowed.GetValue()
        shove = routing_options.LEVELS[self.level.GetSelection()][0] != "none"
        self.via_in_pad.Enable(vias)
        self.via_cost.Enable(vias)
        self.via_cost_blind.Enable(vias)
        self.via_cost_micro.Enable(vias)
        dissolve = routing_options.LEVELS[self.level.GetSelection()][0] == "dissolve"
        self.priority_rip_cost.Enable(dissolve)
        for name in self._classes:
            # Eine ausgeschlossene Klasse kann keinen Vorrang haben.
            self.priority[name].Enable(not self.exclude[name].GetValue())
            self.tighten[name].Enable(not self.exclude[name].GetValue())
            self.loops[name].Enable(not self.exclude[name].GetValue())
            # Ohne Schieben weicht nichts, und Ausgeschlossenes liegt ohnehin fest.
            self.fixed[name].Enable(shove and not self.exclude[name].GetValue())
        self.shove_depth.Enable(shove)
        for mode, factor in self.zone_rows.values():
            factor.Enable(mode.GetStringSelection() == tr("cost factor"))

    def _zone_value(self, key: tuple[str, str]) -> float | str | None:
        """Die Eingabe einer Zeile: Faktor, Hindernis oder ``None`` für "wie ..."."""
        mode, factor = self.zone_rows[key]
        chosen = mode.GetStringSelection()
        if chosen == tr("cost factor"):
            return round(factor.GetValue(), 1)
        return routing_options.OBSTACLE if chosen == tr("obstacle") else None

    def _show_hint(self) -> None:
        self.via_hint.SetLabel(routing_options.via_cost_hint(self.via_cost.GetValue()))
        self.via_hint.Wrap(self.FromDIP(380))
        value = ANGLES[self.angles.GetSelection()][0]
        self.angles_hint.SetLabel(routing_options.angles_hint(value))
        self.angles_hint.Wrap(self.FromDIP(380))
        shown = [f"{name} ({routing_options.angle_label(angle)})" for name, angle in sorted(self._net_angles.items())]
        text = ""
        if shown:
            more = " …" if len(shown) > 6 else ""
            text = (
                tr(
                    "Own choice per net: {nets}{more}. It can be changed in the context menu of "
                    "the signal list.",
                    nets=', '.join(shown[:6]),
                    more=more,
                )
            )
        self.net_angles.SetLabel(text)
        self.net_angles.Wrap(self.FromDIP(380))
        self.net_angles.Show(bool(text))
        self.zone_hint.SetLabel(routing_options.zone_cost_hint(self._zone_value(("", ""))))
        self.zone_hint.Wrap(self.FromDIP(380))
        self.level_hint.SetLabel(routing_options.level_hint(routing_options.LEVELS[self.level.GetSelection()][0]))
        self.level_hint.Wrap(self.FromDIP(380))
        self.Layout()

    def options(self) -> RoutingOptions:
        """Die Eingaben als Einstellungen."""
        usages = [value for value, _ in USAGES]
        directions = [value for value, _ in DIRECTIONS]
        # Was die Platine gerade nicht kennt, bleibt, wie es war.
        layers = {name: option for name, option in self._initial.layers.items() if name not in self._layers}
        for name in self._layers:
            option = LayerOption(
                usages[self.usage[name].GetSelection()], directions[self.direction[name].GetSelection()]
            )
            if option != LayerOption():
                layers[name] = option

        def classes(boxes: dict[str, wx.CheckBox], before: list[str], *, skip: dict | None = None) -> list[str]:
            kept = [name for name in before if name not in self._classes]
            chosen = [
                name
                for name in self._classes
                if boxes[name].GetValue() and not (skip is not None and skip[name].GetValue())
            ]
            return kept + chosen

        angles = [value for value, _ in ANGLES]
        class_angles = {name: value for name, value in self._initial.class_angles.items() if name not in self._classes}
        for name in self._classes:
            index = self.class_angles[name].GetSelection()
            if index > 0:
                class_angles[name] = angles[index - 1]

        # Auch Flächen und Netze, die die Platine gerade nicht kennt, bleiben.
        zone_net_costs = {
            name: value for name, value in self._initial.zone_net_costs.items() if ("net", name) not in self.zone_rows
        }
        zone_costs = {
            name: value for name, value in self._initial.zone_costs.items() if ("zone", name) not in self.zone_rows
        }
        for key in self.zone_rows:
            kind, name = key
            value = self._zone_value(key)
            if kind and value is not None:
                (zone_net_costs if kind == "net" else zone_costs)[name] = value

        return RoutingOptions(
            layers=layers,
            zone_cost=self._zone_value(("", "")),
            zone_net_costs=zone_net_costs,
            zone_costs=zone_costs,
            angles=angles[self.angles.GetSelection()],
            class_angles=class_angles,
            net_angles=dict(self._net_angles),
            vias_allowed=self.vias_allowed.GetValue(),
            via_cost_mm=round(self.via_cost.GetValue(), 1),
            via_cost_blind_mm=round(self.via_cost_blind.GetValue(), 1),
            via_cost_micro_mm=round(self.via_cost_micro.GetValue(), 1),
            priority_rip_cost_mm=round(self.priority_rip_cost.GetValue()),
            via_in_pad=self.via_in_pad.GetValue(),
            exclude_classes=classes(self.exclude, self._initial.exclude_classes),
            priority_classes=classes(self.priority, self._initial.priority_classes, skip=self.exclude),
            loose_classes=[name for name in self._initial.loose_classes if name not in self._classes]
            + [name for name in self._classes if not self.tighten[name].GetValue()],
            loop_classes=[name for name in self._initial.loop_classes if name not in self._classes]
            + [name for name in self._classes if self.loops[name].GetValue()],
            optimize_passes=self.optimize.GetValue(),
            fallback_runs=self.fallbacks.GetValue(),
            level=routing_options.LEVELS[self.level.GetSelection()][0],
            shove_depth=self.shove_depth.GetValue(),
            fixed_classes=[name for name in self._initial.fixed_classes if name not in self._classes]
            + [name for name in self._classes if self.fixed[name].GetValue()],
            max_passes=self.max_passes.GetValue(),
            stagnation_passes=self.stagnation.GetValue(),
            time_limit_min=round(self.time_limit.GetValue(), 1),
        )
