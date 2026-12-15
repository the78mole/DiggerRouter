"""Tests for the language of the user interface."""

from __future__ import annotations

import ast
import json
import string
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "plugin"))

from diggerrouter import actions, i18n, routing_options, signal_list  # noqa: E402
from diggerrouter.locale_de import TEXTS  # noqa: E402

#: Texts that read the same in both languages.
SAME = {"Minimal [mm]", "Pad", "Via"}


def texts_in_code() -> dict[str, str]:
    """Every text that the plugin passes to ``tr`` or ``N_``, with the place it stands at."""
    found: dict[str, str] = {}
    for path in sorted((ROOT / "plugin").rglob("*.py")):
        if path.name == "locale_de.py":
            continue
        for node in ast.walk(ast.parse(path.read_text(encoding="utf-8"))):
            if not isinstance(node, ast.Call) or not node.args:
                continue
            name = getattr(node.func, "id", getattr(node.func, "attr", None))
            first = node.args[0]
            if name in ("tr", "N_") and isinstance(first, ast.Constant) and isinstance(first.value, str):
                found.setdefault(first.value, f"{path.relative_to(ROOT)}:{node.lineno}")
    return found


def placeholders(text: str) -> set[str]:
    return {name for _, name, _, _ in string.Formatter().parse(text) if name}


def test_every_text_has_a_german_translation():
    """@relation(ARCH-020, scope=function)"""
    code = texts_in_code()
    assert len(code) > 200
    missing = {text: place for text, place in code.items() if text not in TEXTS and text not in SAME}
    assert not missing
    # An entry that no code uses any more is a leftover.
    assert not set(TEXTS) - set(code)


def test_translations_keep_the_placeholders():
    """@relation(ARCH-020, scope=function)"""
    for english, german in TEXTS.items():
        assert german.strip(), english
        assert placeholders(english) == placeholders(german), english


def test_tr_translates_and_falls_back_to_english():
    """@relation(ARCH-020, scope=function)"""
    i18n.set_language("de")
    assert i18n.tr("rip up") == "auflösen"
    assert i18n.tr("Routing {count} nets …", count=3) == "Route 3 Netze …"
    assert i18n.tr("no such text {x}", x=1) == "no such text 1"
    assert i18n.decimal("1.50") == "1,50"
    i18n.set_language("en")
    assert i18n.tr("rip up") == "rip up"
    assert i18n.tr("Routing {count} nets …", count=3) == "Routing 3 nets …"
    assert i18n.decimal("1.50") == "1.50"
    # A language without texts shows English.
    assert i18n.set_language("fr") == "en"


def test_texts_of_the_plugin_follow_the_language():
    """@relation(UR-035, ARCH-020, scope=function)"""
    i18n.set_language("en")
    assert signal_list.format_length(1_500_000) == "1.50"
    assert actions.commit_message("route", ["A"]) == "DiggerRouter: route A"
    english = [i18n.tr(label) for _, label in routing_options.LEVELS]
    i18n.set_language("de")
    assert signal_list.format_length(1_500_000) == "1,50"
    german = [i18n.tr(label) for _, label in routing_options.LEVELS]
    assert english == ["no intervention", "shove", "rip up"]
    assert german == ["kein Eingriff", "schieben", "auflösen"]


@pytest.mark.parametrize(
    ("tag", "expected"),
    [
        ("de_DE.UTF-8", "de"),
        ("de-AT", "de"),
        ("de", "de"),
        ("German_Germany.1252", "de"),
        ("en_US.UTF-8", "en"),
        ("English_United States", "en"),
        ("fr_FR.UTF-8", "en"),
        ("C", None),
        ("POSIX", None),
        ("C.UTF-8", None),
        ("", None),
        (None, None),
    ],
)
def test_language_from_tag(tag, expected):
    """@relation(ARCH-020, scope=function)"""
    assert i18n.language_from_tag(tag) == expected


def kicad_config(tmp_path: Path, content: object) -> Path:
    (tmp_path / "kicad_common.json").write_text(
        content if isinstance(content, str) else json.dumps(content), encoding="utf-8"
    )
    return tmp_path


def test_language_of_kicad(tmp_path):
    """@relation(ARCH-020, scope=function)"""
    assert i18n.kicad_language(None) is None
    assert i18n.kicad_language(tmp_path) is None  # no file
    assert i18n.kicad_language(kicad_config(tmp_path, {"system": {"language": "Deutsch"}})) == "de"
    assert i18n.kicad_language(kicad_config(tmp_path, {"system": {"language": "English"}})) == "en"
    assert i18n.kicad_language(kicad_config(tmp_path, {"system": {"language": "Français"}})) == "en"
    # "Default" means: KiCad follows the system.
    assert i18n.kicad_language(kicad_config(tmp_path, {"system": {"language": "Default"}})) is None
    assert i18n.kicad_language(kicad_config(tmp_path, {"system": {}})) is None
    assert i18n.kicad_language(kicad_config(tmp_path, {"system": {"language": 7}})) is None
    assert i18n.kicad_language(kicad_config(tmp_path, "{ broken")) is None


def test_language_of_the_system():
    """@relation(ARCH-020, scope=function)"""
    assert i18n.system_language({"LANG": "de_DE.UTF-8"}, "linux") == "de"
    assert i18n.system_language({"LANG": "en_GB.UTF-8"}, "linux") == "en"
    # The order is LANGUAGE, LC_ALL, LC_MESSAGES, LANG.
    assert i18n.system_language({"LANGUAGE": "de:en", "LANG": "en_US.UTF-8"}, "linux") == "de"
    assert i18n.system_language({"LC_ALL": "de_DE", "LC_MESSAGES": "en_US", "LANG": "en_US"}, "linux") == "de"
    assert i18n.system_language({"LC_MESSAGES": "de_DE", "LANG": "en_US"}, "linux") == "de"
    # "C" says nothing, the next source decides.
    assert i18n.system_language({"LC_ALL": "C", "LANG": "de_DE.UTF-8"}, "linux") == "de"


def test_system_language_on_windows_and_macos(monkeypatch):
    """@relation(ARCH-020, scope=function)"""
    monkeypatch.setattr(i18n, "_windows_tag", lambda: "de_DE")
    monkeypatch.setattr(i18n, "_macos_tag", lambda: "de_CH")
    monkeypatch.setattr(i18n.locale, "getlocale", lambda: (None, None))
    assert i18n.system_language({}, "win32") == "de"
    assert i18n.system_language({}, "darwin") == "de"
    # Without any answer the language is English.
    assert i18n.system_language({}, "linux") == "en"
    # The environment wins over the setting of the system.
    assert i18n.system_language({"LANG": "en_US.UTF-8"}, "win32") == "en"


def test_choice_wins_over_kicad_and_kicad_over_the_system(tmp_path):
    """@relation(UR-035, ARCH-020, scope=function)"""
    german_kicad = kicad_config(tmp_path, {"system": {"language": "Deutsch"}})
    english_system = {"LANG": "en_US.UTF-8"}
    assert i18n.resolve("en", german_kicad, {"LANG": "de_DE.UTF-8"}) == "en"
    assert i18n.resolve("de", None, english_system) == "de"
    assert i18n.resolve(i18n.AUTO, german_kicad, english_system) == "de"
    follows = tmp_path / "follows"
    follows.mkdir()
    kicad_config(follows, {"system": {"language": "Default"}})
    assert i18n.resolve(i18n.AUTO, follows, {"LANG": "de_DE.UTF-8"}) == "de"
    assert i18n.resolve(i18n.AUTO, follows, english_system) == "en"
    # An unknown choice counts as automatic.
    assert i18n.resolve("xx", german_kicad, english_system) == "de"


def test_choice_is_stored(tmp_path):
    """@relation(SIG-042, scope=function)"""
    settings = tmp_path / "10.0" / "plugins" / "com.github.the78mole.diggerrouter"
    assert i18n.load_choice(settings) == i18n.AUTO
    assert i18n.load_choice(None) == i18n.AUTO
    i18n.save_choice(settings, "de")
    assert json.loads((settings / i18n.FILE_NAME).read_text(encoding="utf-8")) == {"language": "de"}
    assert i18n.load_choice(settings) == "de"
    i18n.save_choice(settings, i18n.AUTO)
    assert i18n.load_choice(settings) == i18n.AUTO
    (settings / i18n.FILE_NAME).write_text('{"language": "xx"}', encoding="utf-8")
    assert i18n.load_choice(settings) == i18n.AUTO
    (settings / i18n.FILE_NAME).write_text("broken", encoding="utf-8")
    assert i18n.load_choice(settings) == i18n.AUTO
    i18n.save_choice(None, "de")  # nowhere to store: no error


def test_setup_activates_the_language(tmp_path, monkeypatch):
    """@relation(UR-035, ARCH-020, scope=function)"""
    settings = tmp_path / "10.0" / "plugins" / "com.github.the78mole.diggerrouter"
    assert i18n.config_dir_of(settings) == tmp_path / "10.0"
    assert i18n.config_dir_of(tmp_path) is None
    assert i18n.config_dir_of(None) is None
    settings.mkdir(parents=True)
    kicad_config(tmp_path / "10.0", {"system": {"language": "Deutsch"}})
    for name in ("LANGUAGE", "LC_ALL", "LC_MESSAGES"):
        monkeypatch.delenv(name, raising=False)
    monkeypatch.setenv("LANG", "en_US.UTF-8")
    i18n.set_language("en")
    assert i18n.setup(settings) == "de"
    assert i18n.language() == "de"
    i18n.save_choice(settings, "en")
    assert i18n.setup(settings) == "en"
    assert i18n.tr("rip up") == "rip up"
