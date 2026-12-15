"""What the IPC API does not deliver and the plugin therefore reads from the
files of the project: the rules of the board, the sizes of microvias and the
custom rules.

@relation(RK-040, scope=file)
"""

from __future__ import annotations

from typing import Any

from .i18n import tr


#: Constraints of the board as KiCad stores them in the project file. The IPC API
#: does not deliver them. The values here are the defaults of KiCad for new boards.
DEFAULT_RULES = {
    "min_clearance": 0,
    "min_copper_edge_clearance": 500_000,
    "min_hole_to_hole": 250_000,
    "min_hole_clearance": 250_000,
    "min_track_width": 0,
    "min_via_diameter": 0,
    "min_microvia_diameter": 0,
    "allow_blind_buried_vias": False,
    "allow_microvias": False,
}


def rules_from_project(project: dict | None) -> dict:
    """Reads the constraints of the board from the content of a ``.kicad_pro``
    file."""
    rules = dict(DEFAULT_RULES)
    found = (((project or {}).get("board") or {}).get("design_settings") or {}).get("rules") or {}
    for key in rules:
        value = found.get(key)
        if isinstance(rules[key], bool):
            # Which via types the board allows (RK-020).
            if isinstance(value, bool):
                rules[key] = value
        elif isinstance(value, (int, float)) and not isinstance(value, bool) and value >= 0:
            rules[key] = round(value * 1_000_000)  # millimetres in the file
    return rules


class ProjectFileError(Exception):
    """The project file is there but cannot be read."""


def read_project(board: Any) -> dict | None:
    """Content of the project file, ``None`` without a project file.

    A project file that cannot be read is an error: otherwise the plugin would
    route with weaker constraints than the user has set.
    """
    import json
    from pathlib import Path

    try:
        project = board.get_project()
        path = Path(project.path) / f"{project.name}.kicad_pro"
    except Exception:  # noqa: BLE001 - board without a project
        return None
    if not path.is_file():
        return None
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ProjectFileError(tr("The project file {path} cannot be read: {error}", path=path, error=error)) from error
    return data if isinstance(data, dict) else None


def read_custom_rules(board: Any):
    """The custom rules for track width, track length and length matching from
    ``<project>.kicad_dru`` (RK-040, RTE-031).

    Without the file there are none. A file that cannot be read is an error,
    as with the project file.

    @relation(RK-040, RTE-031, scope=function)
    """
    from pathlib import Path

    from . import custom_rules

    try:
        project = board.get_project()
        path = Path(project.path) / f"{project.name}.kicad_dru"
    except Exception:  # noqa: BLE001 - board without a project
        return custom_rules.Rules()
    if not path.is_file():
        return custom_rules.Rules()
    try:
        return custom_rules.read(path.read_text(encoding="utf-8"))
    except (OSError, ValueError, custom_rules.RuleFileError) as error:
        raise ProjectFileError(tr("The custom rules in {path} cannot be read: {error}", path=path, error=error)) from error


def apply_custom_rules(class_models: dict[str, dict], rules: Any, layer_names: list[str]) -> None:
    """Enters per net class the width per layer from the custom rules (RK-040).

    A class without a width of its own computes with that of ``Default``, as the
    core does.

    @relation(RK-040, scope=function)
    """
    from . import custom_rules

    if not rules.widths:
        return
    # Nets without a class also run under ``Default`` in the core.
    class_models.setdefault("Default", {"name": "Default"})
    fallback = class_models["Default"].get("track_width")
    for name, model in class_models.items():
        widths = custom_rules.layer_widths(rules, name, model.get("track_width") or fallback, layer_names)
        if widths:
            model["layer_widths"] = widths


def apply_length_rules(net_models: list[dict], rules: Any) -> None:
    """Enters per net what the custom rules demand for track length and length
    matching (RTE-031): the core moves a net only if it still lies within
    its limits afterwards.

    @relation(RTE-031, scope=function)
    """
    from . import custom_rules

    specs = custom_rules.net_specs(rules, [(net["name"], net.get("class")) for net in net_models])
    for net in net_models:
        if net["name"] in specs:
            net["spec"] = specs[net["name"]]


def read_rules(board: Any) -> dict:
    """Constraints of the board from the project file, without it the defaults of
    KiCad."""
    return rules_from_project(read_project(board))


def microvias_from_project(project: dict | None) -> dict[str, dict]:
    """Dimensions of the microvias per net class from the content of a
    ``.kicad_pro`` file.

    The IPC API does not name them (KiCad 10.0.8), they are only in the project
    file, in millimetres.

    @relation(RK-020, scope=function)
    """
    classes = ((project or {}).get("net_settings") or {}).get("classes") or []
    found: dict[str, dict] = {}
    for entry in classes if isinstance(classes, list) else []:
        if not isinstance(entry, dict) or not isinstance(entry.get("name"), str):
            continue
        sizes = {}
        for key in ("microvia_diameter", "microvia_drill"):
            value = entry.get(key)
            if isinstance(value, (int, float)) and not isinstance(value, bool) and value > 0:
                sizes[key] = round(value * 1_000_000)
        if sizes:
            found[entry["name"]] = sizes
    return found


def project_classes(board: Any) -> list:
    """All net classes of the project, also those that no net uses right now.

    A class without a value of its own inherits it from ``Default``. The core
    therefore has to know that one even if no net belongs to it.
    """
    try:
        return list(board.get_project().get_net_classes())
    except Exception:  # noqa: BLE001 - then the classes of the nets remain
        return []
