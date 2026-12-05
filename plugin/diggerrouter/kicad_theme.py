"""Farben aus dem Farbschema, das im PCB-Editor von KiCad eingestellt ist (SIG-017).

Die IPC-API liefert das Farbschema nicht. Das Plugin liest es deshalb aus den
Einstellungen von KiCad: ``pcbnew.json`` nennt das Schema, ``colors/<name>.json``
enthält die Farben. Fehlt etwas, gelten die Farben des Standardschemas.

@relation(SIG-017, scope=file)
"""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, replace
from pathlib import Path

Color = tuple  # (rot, grün, blau), je 0 bis 255


@dataclass(frozen=True)
class Theme:
    """Die Farben, die die Signalliste braucht. Vorgabe: Standardschema von KiCad."""

    background: Color = (0, 16, 35)
    copper_front: Color = (200, 52, 52)
    copper_back: Color = (77, 127, 196)
    ratsnest: Color = (0, 248, 255)
    text: Color = (255, 255, 255)


_RGB = re.compile(r"rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)")


def parse_color(text: object) -> Color | None:
    """Liest ``rgb(200, 52, 52)`` oder ``rgba(0, 248, 255, 0.35)``."""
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
    """Schwarz oder Weiß, je nachdem, was auf der Farbe besser lesbar ist."""
    red, green, blue = background
    return (0, 0, 0) if 0.299 * red + 0.587 * green + 0.114 * blue > 150 else (255, 255, 255)


def load_theme(config_dir: Path | str | None) -> Theme:
    """Liest das Farbschema aus dem Einstellungsverzeichnis von KiCad.

    ``config_dir`` ist das Verzeichnis der KiCad-Version, zum Beispiel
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
    """Das Einstellungsverzeichnis von KiCad aus dem Pfad für Plugin-Einstellungen.

    KiCad nennt ``<Einstellungen>/plugins/<Kennung>``.
    """
    if not settings_path:
        return None
    path = Path(settings_path)
    return path.parent.parent if path.parent.name == "plugins" else None
