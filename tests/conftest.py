"""Shared setup of the Python tests."""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "plugin"))

from diggerrouter import i18n  # noqa: E402


@pytest.fixture(autouse=True)
def german_texts():
    """Most tests compare German texts: they were written before the plugin had two languages.

    Tests of the language itself set the language they need.
    """
    i18n.set_language("de")
    yield
    i18n.set_language("en")
