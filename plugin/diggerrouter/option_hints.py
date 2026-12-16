"""Texts that explain the settings of the routing to the user: labels and the
hints next to the inputs.

@relation(UR-012, scope=file)
"""

from __future__ import annotations

from .i18n import decimal, tr
from .routing_options import ANGLES, OBSTACLE, VIA_COST_DEFAULT, ZONE_COST_MIN


def _mm(value: float) -> str:
    return decimal(f"{value:.1f}".rstrip("0").rstrip("."))


def via_cost_hint(cost_mm: float) -> str:
    """What the cost of a via does, in relation to the track length (RK-091).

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
    """What the choice of angles does."""
    return {
        "45": tr("Tracks run horizontally, vertically or at 45°."),
        "90": tr("Tracks run only horizontally and vertically."),
        "any": tr(
            "The core searches in 45° steps and then straightens the path where nothing is in the "
            "way. On layers with a preferred direction it stays at 45°.",
        ),
    }.get(value, "")


def level_hint(value: str) -> str:
    """What the intervention level does (RTE-030).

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
    """What the setting for foreign copper zones does (RK-033).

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
