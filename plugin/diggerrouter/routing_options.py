"""Einstellungen des Routens, je Projekt gespeichert.

Die Einstellungen liegen als ``<Projekt>.diggerrouter.json`` neben der
Platine. So gelten sie für die Signalliste und den Knopf "Ausgewähltes Netz
routen" gleich, und sie wandern mit dem Projekt mit: Welche Lage für die
Versorgung reserviert ist, hängt an der Platine, nicht am Rechner.

Dieses Modul kennt weder KiCad noch wx, damit es sich ohne beides testen
lässt.

@relation(RTE-050, scope=file)
"""

from __future__ import annotations

import json
import math
import os
import tempfile
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any

from .i18n import N_, decimal, tr

#: Nutzung einer Lage: Wert für den Kern und Text für den Nutzer. Die Texte
#: dieser Listen übersetzt erst die Anzeige mit ``tr``.
USAGES = (
    ("normal", N_("normal")),
    ("prefer", N_("prefer")),
    ("avoid", N_("avoid")),
    ("exclude", N_("exclude")),
)
#: Vorzugsrichtung einer Lage.
DIRECTIONS = (
    ("none", N_("none")),
    ("horizontal", N_("horizontal")),
    ("vertical", N_("vertical")),
)
#: Winkel der Leiterbahnen (RK-002).
# @relation(RK-002, scope=range_start)
ANGLES = (
    ("45", "45°"),
    ("90", N_("only 90°")),
    ("any", N_("any")),
)
# @relation(RK-002, scope=range_end)

#: Grenzen der Eingabe für die Kosten eines Vias in Millimetern (RK-091).
# @relation(RK-091, scope=range_start)
VIA_COST_MIN = 0.5
VIA_COST_MAX = 100.0
VIA_COST_DEFAULT = 5.0
#: Vias über einen Teil der Lagen und Microvias sind in der Fertigung teurer:
#: Vorgabe ist das Anderthalbfache eines durchgehenden Vias (RK-020, RK-022).
# @relation(RK-020, RK-022, scope=line)
VIA_COST_OTHER_DEFAULT = 7.5
#: Kosten, ein Stück Kupfer eines Netzes mit Vorrang aufzulösen, in
#: Millimetern Leiterbahn (RK-042).
# @relation(RK-042, scope=range_start)
PRIORITY_RIP_MIN = 1.0
PRIORITY_RIP_MAX = 1000.0
PRIORITY_RIP_DEFAULT = 100.0
# @relation(RK-042, scope=range_end)
# @relation(RK-091, scope=range_end)
#: Grenzen des Kostenfaktors für Leiterbahnen in fremden Kupferflächen (RK-033).
# @relation(RK-033, scope=range_start)
ZONE_COST_MIN = 1.0
ZONE_COST_MAX = 100.0
ZONE_COST_DEFAULT = 1.0
# @relation(RK-033, scope=range_end)
#: Statt eines Kostenfaktors: Die Fläche ist ein Hindernis.
OBSTACLE = "obstacle"
#: Größte Zahl der Durchgänge der Nachoptimierung (RK-057), 0 schaltet sie ab.
# @relation(RK-057, scope=range_start)
OPTIMIZE_PASSES_MAX = 9
OPTIMIZE_PASSES_DEFAULT = 1
#: Zahl der Ausweichstrategien des Kerns (RK-059).
# @relation(RK-059, scope=line)
FALLBACK_RUNS_MAX = 2
# @relation(RK-057, scope=range_end)
#: Eingriffstiefe (RTE-030): was der Kern mit vorhandenem Kupfer anderer
#: Netze tun darf. Die Vorgabe ist "schieben" (RTE-033).
# @relation(RTE-030, RTE-033, scope=range_start)
LEVELS = (
    ("none", N_("no intervention")),
    ("shove", N_("shove")),
    ("dissolve", N_("rip up")),
)
LEVEL_DEFAULT = "shove"
# @relation(RTE-030, RTE-033, scope=range_end)
#: Wie oft verdrängtes Kupfer weiteres verdrängen darf (RK-054).
# @relation(RK-054, scope=range_start)
SHOVE_DEPTH_MIN = 1
SHOVE_DEPTH_MAX = 9
SHOVE_DEPTH_DEFAULT = 3
# @relation(RK-054, scope=range_end)
#: Grenzen der Eingabe für das Zeitlimit in Minuten.
TIME_LIMIT_MIN = 0.1
TIME_LIMIT_MAX = 24 * 60.0


@dataclass
class LayerOption:
    usage: str = "normal"
    direction: str = "none"


@dataclass
class RoutingOptions:
    """Was der Nutzer für das Routen eingestellt hat."""

    #: Vorgaben je Lage (RTE-020 bis RTE-023), nach dem Namen der Lage.
    # @relation(RTE-020, RTE-021, RTE-022, RTE-023, scope=line)
    layers: dict[str, LayerOption] = field(default_factory=dict)
    #: Der Kern darf Vias setzen (RK-024).
    # @relation(RK-024, scope=line)
    vias_allowed: bool = True
    #: Kosten eines Vias als Länge einer Leiterbahn in Millimetern (RK-022).
    # @relation(RK-022, scope=line)
    via_cost_mm: float = VIA_COST_DEFAULT
    #: Dasselbe für Vias über einen Teil der Lagen und für Microvias. Der
    #: Kern nimmt je Lagenwechsel den billigsten Typ, den die Platine und
    #: die Netzklasse erlauben (RK-020, RK-022).
    # @relation(RK-020, RK-022, scope=range_start)
    via_cost_blind_mm: float = VIA_COST_OTHER_DEFAULT
    via_cost_micro_mm: float = VIA_COST_OTHER_DEFAULT
    # @relation(RK-020, RK-022, scope=range_end)
    #: Ein Via darf in einem SMD-Pad des eigenen Netzes sitzen (RK-016).
    # @relation(RK-016, scope=line)
    via_in_pad: bool = False
    #: Winkel der Leiterbahnen (RK-002), mit Ausnahmen je Netzklasse und je
    #: Netz. Das Netz geht vor der Netzklasse.
    # @relation(RK-002, scope=range_start)
    angles: str = "45"
    class_angles: dict[str, str] = field(default_factory=dict)
    net_angles: dict[str, str] = field(default_factory=dict)
    # @relation(RK-002, scope=range_end)
    #: Netzklassen, die nicht geroutet werden (RK-043).
    # @relation(RK-043, scope=line)
    exclude_classes: list[str] = field(default_factory=list)
    #: Netzklassen, deren Netze zuerst geroutet werden (RK-042).
    # @relation(RK-042, scope=line)
    priority_classes: list[str] = field(default_factory=list)
    #: Was es kostet, ein Stück Kupfer eines Netzes mit Vorrang aufzulösen,
    #: als Länge einer Leiterbahn in Millimetern (RK-042).
    # @relation(RK-042, scope=line)
    priority_rip_cost_mm: float = PRIORITY_RIP_DEFAULT
    #: Netzklassen, deren Leiterbahnen der Kern nicht strafft (RK-056).
    # @relation(RK-056, scope=line)
    loose_classes: list[str] = field(default_factory=list)
    #: Netzklassen, deren Netze der Kern auch dort mit Leiterbahnen verbindet,
    #: wo eine Kupferfläche sie schon verbindet (RK-036).
    # @relation(RK-036, scope=line)
    loop_classes: list[str] = field(default_factory=list)
    #: Durchgänge der Nachoptimierung (RK-057), 0 für keine.
    # @relation(RK-057, scope=line)
    optimize_passes: int = OPTIMIZE_PASSES_DEFAULT
    #: Eingriffstiefe (RTE-030) und Tiefe der Kette beim Schieben (RK-054).
    # @relation(RTE-030, RK-054, scope=range_start)
    level: str = LEVEL_DEFAULT
    shove_depth: int = SHOVE_DEPTH_DEFAULT
    # @relation(RTE-030, RK-054, scope=range_end)
    #: Netzklassen, deren Kupfer der Kern nicht verschiebt (RK-055).
    # @relation(RK-055, scope=line)
    fixed_classes: list[str] = field(default_factory=list)
    #: Leiterbahnen durch Kupferflächen fremder Netze (RK-033): Kostenfaktor
    #: oder ``OBSTACLE``. Die Angabe an der Fläche (nach ihrer ID) geht vor
    #: der am Netz der Fläche, die am Netz vor der Vorgabe.
    # @relation(RK-033, scope=range_start)
    zone_cost: float | str = ZONE_COST_DEFAULT
    zone_net_costs: dict[str, float | str] = field(default_factory=dict)
    zone_costs: dict[str, float | str] = field(default_factory=dict)
    # @relation(RK-033, scope=range_end)
    #: Grenzen des Laufs (RK-070).
    # @relation(RK-070, scope=range_start)
    max_passes: int = 4
    stagnation_passes: int = 1
    time_limit_min: float = 10.0
    # @relation(RK-070, scope=range_end)
    #: So oft wiederholt der Kern das Routing höchstens mit einer
    #: Ausweichstrategie, wenn Verbindungen offen bleiben (RK-059).
    # @relation(RK-059, scope=line)
    fallback_runs: int = FALLBACK_RUNS_MAX

    def layer(self, name: str) -> LayerOption:
        return self.layers.get(name, LayerOption())

    def to_core(self, layers: list[str] | None = None, classes: list[str] | None = None) -> dict:
        """Die Einstellungen, wie der Kern sie erwartet.

        ``layers`` und ``classes`` nennen, was die Platine kennt. Einträge
        für anderes bleiben weg: Eine Lage, die es nicht mehr gibt, soll das
        Routen nicht verhindern.

        @relation(RTE-051, scope=function)
        """

        def known(name: str, names: list[str] | None) -> bool:
            return names is None or name in names

        return {
            "max_passes": self.max_passes,
            "stagnation_passes": self.stagnation_passes,
            "time_limit_ms": round(self.time_limit_min * 60_000),
            "layers": [
                {"name": name, "usage": option.usage, "direction": option.direction}
                for name, option in self.layers.items()
                if known(name, layers) and (option.usage != "normal" or option.direction != "none")
            ],
            "vias": {
                "allowed": self.vias_allowed,
                "cost": round(self.via_cost_mm * 1_000_000),
                "blind_cost": round(self.via_cost_blind_mm * 1_000_000),
                "micro_cost": round(self.via_cost_micro_mm * 1_000_000),
                "in_pad": self.via_in_pad,
            },
            "angles": self.angles,
            "class_angles": {name: value for name, value in self.class_angles.items() if known(name, classes)},
            "net_angles": dict(self.net_angles),
            "exclude_classes": [name for name in self.exclude_classes if known(name, classes)],
            "priority_classes": [name for name in self.priority_classes if known(name, classes)],
            "priority_rip_cost": round(self.priority_rip_cost_mm * 1_000_000),
            "loose_classes": [name for name in self.loose_classes if known(name, classes)],
            "loop_classes": [name for name in self.loop_classes if known(name, classes)],
            "optimize_passes": self.optimize_passes,
            "fallback_runs": self.fallback_runs,
            "level": self.level,
            "shove_depth": self.shove_depth,
            "fixed_classes": [name for name in self.fixed_classes if known(name, classes)],
            "zones": {
                "cost": self.zone_cost,
                "nets": dict(self.zone_net_costs),
                "areas": dict(self.zone_costs),
            },
        }

    def to_json(self) -> dict:
        return asdict(self)

    @classmethod
    def from_json(cls, data: Any) -> RoutingOptions:
        """Liest gespeicherte Einstellungen. Was fehlt oder nicht passt, bekommt die Vorgabe.

        @relation(RTE-051, scope=function)
        """
        options = cls()
        if not isinstance(data, dict):
            return options
        usages = {value for value, _ in USAGES}
        directions = {value for value, _ in DIRECTIONS}
        layers = data.get("layers")
        if isinstance(layers, dict):
            for name, entry in layers.items():
                if not isinstance(entry, dict):
                    continue
                usage, direction = entry.get("usage"), entry.get("direction")
                options.layers[str(name)] = LayerOption(
                    usage if isinstance(usage, str) and usage in usages else "normal",
                    direction if isinstance(direction, str) and direction in directions else "none",
                )
        for key in ("vias_allowed", "via_in_pad"):
            if isinstance(data.get(key), bool):
                setattr(options, key, data[key])
        for key in ("via_cost_mm", "via_cost_blind_mm", "via_cost_micro_mm"):
            cost = data.get(key)
            if _number(cost):
                setattr(options, key, min(max(float(cost), VIA_COST_MIN), VIA_COST_MAX))
        cost = data.get("priority_rip_cost_mm")
        if _number(cost):
            options.priority_rip_cost_mm = min(max(float(cost), PRIORITY_RIP_MIN), PRIORITY_RIP_MAX)
        angles = {value for value, _ in ANGLES}
        if isinstance(data.get("angles"), str) and data["angles"] in angles:
            options.angles = data["angles"]
        for key in ("class_angles", "net_angles"):
            entries = data.get(key)
            if isinstance(entries, dict):
                chosen = {
                    str(name): value for name, value in entries.items() if isinstance(value, str) and value in angles
                }
                setattr(options, key, chosen)
        if data.get("level") in {value for value, _ in LEVELS}:
            options.level = data["level"]
        for key in ("exclude_classes", "priority_classes", "loose_classes", "fixed_classes", "loop_classes"):
            names = data.get(key)
            if isinstance(names, list):
                setattr(options, key, [name for name in names if isinstance(name, str)])
        cost = _zone_cost(data.get("zone_cost"))
        if cost is not None:
            options.zone_cost = cost
        for key in ("zone_net_costs", "zone_costs"):
            entries = data.get(key)
            if isinstance(entries, dict):
                costs = {str(name): _zone_cost(value) for name, value in entries.items()}
                setattr(options, key, {name: value for name, value in costs.items() if value is not None})
        for key, low, high in (
            ("max_passes", 1, 99),
            ("stagnation_passes", 1, 99),
            ("optimize_passes", 0, OPTIMIZE_PASSES_MAX),
            ("fallback_runs", 0, FALLBACK_RUNS_MAX),
            ("shove_depth", SHOVE_DEPTH_MIN, SHOVE_DEPTH_MAX),
        ):
            value = data.get(key)
            if _number(value):
                setattr(options, key, int(min(max(value, low), high)))
        limit = data.get("time_limit_min")
        if _number(limit):
            options.time_limit_min = min(max(float(limit), TIME_LIMIT_MIN), TIME_LIMIT_MAX)
        return options


def _number(value: Any) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def _zone_cost(value: Any) -> float | str | None:
    """Kostenfaktor in seinen Grenzen oder ``OBSTACLE``, ``None`` für alles andere."""
    if value == OBSTACLE:
        return OBSTACLE
    if _number(value):
        return min(max(float(value), ZONE_COST_MIN), ZONE_COST_MAX)
    return None


def options_path(board: Any) -> Path | None:
    """Datei mit den Einstellungen des Projekts, zu dem die Platine gehört."""
    try:
        project = board.get_project()
        if not project.path or not project.name:
            return None
        return Path(project.path) / f"{project.name}.diggerrouter.json"
    except Exception:  # noqa: BLE001 - ohne Projekt gelten die Vorgaben
        return None


def load(path: Path | None) -> RoutingOptions:
    """Liest die Einstellungen. Ohne lesbare Datei gelten die Vorgaben (RTE-051).

    @relation(RTE-051, scope=function)
    """
    if path is None:
        return RoutingOptions()
    try:
        return RoutingOptions.from_json(json.loads(path.read_text(encoding="utf-8")))
    except (OSError, ValueError):
        return RoutingOptions()


def save(path: Path, options: RoutingOptions) -> None:
    """Speichert die Einstellungen. Fehler meldet der Aufrufer dem Nutzer.

    Die Datei entsteht neben ihrem Ziel und ersetzt es in einem Schritt. Ein
    Leser sieht so nie eine halbe Datei, und ein Abbruch lässt die alte
    stehen. Ist das Ziel ein Verweis auf eine andere Datei, ersetzt das
    Speichern den Verweis und nicht die Datei, auf die er zeigt.

    @relation(RTE-052, scope=function)
    """
    text = json.dumps(options.to_json(), indent=2, ensure_ascii=False) + "\n"
    handle, name = tempfile.mkstemp(prefix=f".{path.name}.", dir=path.parent)
    try:
        with os.fdopen(handle, "w", encoding="utf-8") as file:
            file.write(text)
        os.replace(name, path)
    except BaseException:
        try:
            os.unlink(name)
        except OSError:
            pass
        raise


def _mm(value: float) -> str:
    return decimal(f"{value:.1f}".rstrip("0").rstrip("."))


def via_cost_hint(cost_mm: float) -> str:
    """Was die Kosten eines Vias bewirken, im Verhältnis zur Leiterbahnlänge (RK-091).

    @relation(RK-091, scope=function)
    """
    return (
        tr(
            "A via counts like {cost} mm of track. The core changes the layer and back again if "
            "the path without vias would be longer by more than {detour} mm. Sensible values are "
            "{low} to {high} mm, the default is {default} mm: small values for dense boards with "
            "many layer changes, large ones for few vias and longer detours.",
            cost=_mm(cost_mm),
            detour=_mm(2 * cost_mm),
            low=_mm(1),
            high=_mm(30),
            default=_mm(VIA_COST_DEFAULT),
        )
    )


def angle_label(value: str) -> str:
    return tr(dict(ANGLES).get(value, value))


def angles_hint(value: str) -> str:
    """Was die Wahl der Winkel bewirkt."""
    return {
        "45": tr("Tracks run horizontally, vertically or at 45°."),
        "90": tr("Tracks run only horizontally and vertically."),
        "any": tr(
            "The core searches in 45° steps and then straightens the path where nothing is in the "
            "way. On layers with a preferred direction it stays at 45°.",
        ),
    }.get(value, "")


def level_hint(value: str) -> str:
    """Was die Eingriffstiefe bewirkt (RTE-030).

    @relation(RTE-030, scope=function)
    """
    return {
        "none": tr("Existing tracks and vias stay as they are. What cannot get past them stays open."),
        "shove": tr(
            "If a connection finds no path, tracks and vias of other nets may give way. The core "
            "lays them anew, they stay connected and keep the rules. Locked items only give way "
            "after a confirmation.",
        ),
        "dissolve": tr(
            "Like \"shove\". If something stays open, DiggerRouter may also remove tracks and vias "
            "of other nets and reroutes these nets itself afterwards. The result only counts if "
            "fewer connections stay open with it. Routing then takes considerably longer.",
        ),
    }.get(value, "")


def zone_cost_label(value: float | str) -> str:
    return tr("obstacle") if value == OBSTACLE else tr("factor {value}", value=_mm(value))


def zone_cost_hint(value: float | str) -> str:
    """Was die Vorgabe für fremde Kupferflächen bewirkt (RK-033).

    @relation(RK-033, scope=function)
    """
    if value == OBSTACLE:
        return (
            tr(
                "No track and no via runs through the copper zone of a foreign net. What can only "
                "be reached through a zone stays open.",
            )
        )
    if value <= ZONE_COST_MIN:
        return tr("A track through the copper zone of a foreign net costs as much as anywhere else.")
    return (
        tr(
            "1 mm of track in the copper zone of a foreign net counts like {value} mm. The core "
            "accepts detours and other layers for it, the zone is more likely to stay whole.",
            value=_mm(value),
        )
    )
