"""Remembers size, position and "keep on top" of the signal list between
two starts.

@relation(SIG-008, scope=file)
"""

from __future__ import annotations

import json
from pathlib import Path


class WindowState:
    """Size, position and "Keep on top" of the window in a file.

    @relation(SIG-008, scope=class)
    """

    def __init__(self, path: Path | str | None):
        self._path = Path(path) if path else None
        self._data: dict = {}
        if self._path is not None:
            try:
                data = json.loads(self._path.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                data = {}
            self._data = data if isinstance(data, dict) else {}

    def get(self, key: str, default=None):
        return self._data.get(key, default)

    def set(self, key: str, value) -> None:
        self._data[key] = value

    def save(self) -> None:
        if self._path is None:
            return
        try:
            self._path.parent.mkdir(parents=True, exist_ok=True)
            self._path.write_text(json.dumps(self._data, indent=2), encoding="utf-8")
        except OSError:
            pass  # Settings are not important enough for a message.
