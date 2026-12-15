"""Language of the user interface: English or German.

The texts in the code are English. ``tr`` returns the German text from
``locale_de.py`` when German is active. The language follows the choice of
the user, and without a choice the language of KiCad or of the system.

@relation(ARCH-020, scope=file)
"""

from __future__ import annotations

import json
import locale
import os
import subprocess
import sys
from pathlib import Path

#: Languages the plugin has texts for. The first one is the fallback.
LANGUAGES = ("en", "de")
#: Choice "follow KiCad or the system".
AUTO = "auto"
#: Choices of the user in the order of the selection list: value and label.
#: The names of the languages are not translated, so that everyone finds
#: their own.
CHOICES = ((AUTO, None), ("en", "English"), ("de", "Deutsch"))
#: File in the settings directory of the plugin that holds the choice.
FILE_NAME = "language.json"

_language = LANGUAGES[0]
_catalogs: dict[str, dict[str, str]] = {}


def N_(text: str) -> str:  # noqa: N802 - the usual name for this marker
    """Marks a text for translation without translating it yet.

    For texts in constants that are created before the language is known.
    Whoever shows the text passes it through ``tr``.
    """
    return text


def _catalog(language: str) -> dict[str, str]:
    if language not in _catalogs:
        if language == "de":
            from .locale_de import TEXTS

            _catalogs[language] = TEXTS
        else:
            _catalogs[language] = {}
    return _catalogs[language]


def tr(text: str, **values: object) -> str:
    """The text in the active language, with ``{name}`` replaced by ``values``.

    A text without a translation stays English.
    """
    template = _catalog(_language).get(text, text)
    return template.format(**values) if values else template


def language() -> str:
    return _language


def set_language(code: str) -> str:
    """Activates a language. An unknown code activates English."""
    global _language
    _language = code if code in LANGUAGES else LANGUAGES[0]
    return _language


def decimal(text: str) -> str:
    """A number formatted with ``.`` in the notation of the active language."""
    return text.replace(".", ",") if _language == "de" else text


# ---------------------------------------------------------------------------
# Which language applies


def language_from_tag(tag: object) -> str | None:
    """``de`` for ``de_DE.UTF-8``, ``de-AT`` or ``German_Germany``, ``None`` if unknown."""
    if not isinstance(tag, str) or not tag.strip():
        return None
    tag = tag.strip().lower()
    if tag.startswith(("german", "deutsch")):
        return "de"
    if tag.startswith("english"):
        return "en"
    code = tag.replace("-", "_").split("_")[0].split(".")[0].split("@")[0]
    if code in ("c", "posix"):
        return None
    # A language without texts of its own falls back to English.
    return code if code in LANGUAGES else LANGUAGES[0]


def kicad_language(config_dir: Path | str | None) -> str | None:
    """The language set in KiCad, ``None`` if KiCad follows the system.

    KiCad stores the name of the language in ``kicad_common.json`` under
    ``system.language``, for example ``Deutsch``, and ``Default`` for the
    language of the system. ``config_dir`` is the directory of the KiCad
    version, for example ``~/.config/kicad/10.0``.
    """
    if not config_dir:
        return None
    try:
        data = json.loads((Path(config_dir) / "kicad_common.json").read_text(encoding="utf-8"))
        label = data["system"]["language"]
    except (OSError, ValueError, KeyError, TypeError):
        return None
    if not isinstance(label, str) or not label or label == "Default":
        return None
    if label == "Deutsch":
        return "de"
    # Every other language of KiCad: English, the plugin has no texts for it.
    return LANGUAGES[0]


def _windows_tag() -> str | None:
    try:
        import ctypes

        return locale.windows_locale.get(ctypes.windll.kernel32.GetUserDefaultUILanguage())
    except Exception:  # noqa: BLE001 - without an answer the next source decides
        return None


def _macos_tag() -> str | None:
    try:
        result = subprocess.run(
            ["defaults", "read", "-g", "AppleLocale"], capture_output=True, text=True, timeout=5, check=False
        )
    except (OSError, subprocess.SubprocessError):
        return None
    return result.stdout.strip() or None


def system_language(environ: dict | None = None, platform: str | None = None) -> str:
    """The language of the system, English if it cannot be determined."""
    environ = os.environ if environ is None else environ
    platform = sys.platform if platform is None else platform
    tags: list[object] = []
    # LANGUAGE is a list in order of preference, the others name one locale.
    tags.extend((environ.get("LANGUAGE") or "").split(":"))
    tags.extend(environ.get(name) for name in ("LC_ALL", "LC_MESSAGES", "LANG"))
    if platform == "win32":
        tags.append(_windows_tag())
    elif platform == "darwin":
        tags.append(_macos_tag())
    try:
        tags.append(locale.getlocale()[0])
    except (ValueError, TypeError):
        pass
    for tag in tags:
        found = language_from_tag(tag)
        if found:
            return found
    return LANGUAGES[0]


def resolve(choice: object, config_dir: Path | str | None = None, environ: dict | None = None) -> str:
    """The language for a choice of the user.

    A fixed choice wins. ``auto`` follows the language set in KiCad, and if
    KiCad follows the system, the language of the system.
    """
    if choice in LANGUAGES:
        return str(choice)
    return kicad_language(config_dir) or system_language(environ)


# ---------------------------------------------------------------------------
# The choice of the user


def load_choice(settings_dir: Path | str | None) -> str:
    """The stored choice, ``auto`` without a file or with an unknown value."""
    if not settings_dir:
        return AUTO
    try:
        data = json.loads((Path(settings_dir) / FILE_NAME).read_text(encoding="utf-8"))
        choice = data["language"]
    except (OSError, ValueError, KeyError, TypeError):
        return AUTO
    return choice if choice in LANGUAGES else AUTO


def save_choice(settings_dir: Path | str | None, choice: str) -> None:
    if not settings_dir:
        return
    try:
        Path(settings_dir).mkdir(parents=True, exist_ok=True)
        (Path(settings_dir) / FILE_NAME).write_text(json.dumps({"language": choice}, indent=2), encoding="utf-8")
    except OSError:
        pass  # The choice still applies until the window closes.


def config_dir_of(settings_dir: Path | str | None) -> Path | None:
    """The settings directory of KiCad: KiCad names ``<settings>/plugins/<identifier>``."""
    if not settings_dir:
        return None
    path = Path(settings_dir)
    return path.parent.parent if path.parent.name == "plugins" else None


def setup(settings_dir: Path | str | None) -> str:
    """Activates the language for this run of the plugin and returns it."""
    return set_language(resolve(load_choice(settings_dir), config_dir_of(settings_dir)))
