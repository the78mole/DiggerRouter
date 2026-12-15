"""Colours from the colour theme that is set in the PCB editor of KiCad (SIG-017).

The IPC API does not deliver the colour theme. The plugin therefore reads it from
the settings of KiCad: ``pcbnew.json`` names the theme, ``colors/<name>.json``
contains the colours. If something is missing, the colours of the default theme
apply.

@relation(SIG-017, scope=file)
"""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, replace
from pathlib import Path

Color = tuple  # (red, green, blue), 0 to 255 each


@dataclass(frozen=True)
class Theme:
    """The colours the signal list needs. Default: default theme of KiCad."""

    background: Color = (0, 16, 35)
    copper_front: Color = (200, 52, 52)
    copper_back: Color = (77, 127, 196)
    ratsnest: Color = (0, 248, 255)
    text: Color = (255, 255, 255)


_RGB = re.compile(r"rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)")


def parse_color(text: object) -> Color | None:
    """Reads ``rgb(200, 52, 52)`` or ``rgba(0, 248, 255, 0.35)``."""
    match = _RGB.match(text) if isinstance(text, str) else None
    if not match:
        return None
    red, green, blue = (int(group) for group in match.groups())
    return (red, green, blue) if max(red, green, blue) <= 255 else None


def _load(path: Path) -> dict:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    return data if isinstance(data, dict) else {}


def _lookup(data: dict, *keys: str) -> object:
    for key in keys:
        if not isinstance(data, dict):
            return None
        data = data.get(key)
    return data


def contrast_text(background: Color) -> Color:
    """Black or white, depending on which is easier to read on the colour."""
    red, green, blue = background
    return (0, 0, 0) if 0.299 * red + 0.587 * green + 0.114 * blue > 150 else (255, 255, 255)


def load_theme(config_dir: Path | str | None) -> Theme:
    """Reads the colour theme from the settings directory of KiCad.

    ``config_dir`` is the directory of the KiCad version, for example
    ``~/.config/kicad/10.0``.
    """
    theme = Theme()
    if not config_dir:
        return theme
    config_dir = Path(config_dir)
    name = _lookup(_load(config_dir / "pcbnew.json"), "appearance", "color_theme")
    if not isinstance(name, str) or not name or name.startswith("_builtin"):
        return theme
    colors = _load(config_dir / "colors" / f"{name}.json")
    found = {
        "background": parse_color(_lookup(colors, "board", "background")),
        "copper_front": parse_color(_lookup(colors, "board", "copper", "f")),
        "copper_back": parse_color(_lookup(colors, "board", "copper", "b")),
        "ratsnest": parse_color(_lookup(colors, "board", "ratsnest")),
    }
    theme = replace(theme, **{key: value for key, value in found.items() if value is not None})
    return replace(theme, text=contrast_text(theme.background))


def config_dir_from_settings_path(settings_path: str | None) -> Path | None:
    """The settings directory of KiCad from the path for plugin settings.

    KiCad names ``<settings>/plugins/<identifier>``.
    """
    if not settings_path:
        return None
    path = Path(settings_path)
    return path.parent.parent if path.parent.name == "plugins" else None
