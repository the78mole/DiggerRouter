"""Leiterbahnbreite je Netzklasse und Lage aus den eigenen Regeln von KiCad (RK-040).

KiCad kennt je Netzklasse nur eine Breite. Eine andere Breite auf einzelnen
Lagen gibt der Nutzer über eigene Regeln vor (Datei ``<Projekt>.kicad_dru``,
in KiCad unter Platineneinstellungen, Eigene Regeln):

    (rule "Innenlagen schmal"
      (layer inner)
      (condition "A.NetClass == 'HS'")
      (constraint track_width (min 0.1mm) (opt 0.15mm) (max 0.2mm)))

Dieses Modul liest daraus, was der Kern braucht: je Netzklasse und Lage die
Breite. Ausgewertet werden Regeln mit der Vorgabe ``track_width``, die
höchstens nach Lage und Netzklasse unterscheiden. Regeln mit anderen
Bedingungen (Flächen, Längen, Bauteile) lassen sich ohne die Platine nicht
auswerten: Sie werden genannt und nicht angewendet.

Die IPC-API liefert die eigenen Regeln nicht (KiCad 10.0.8), deshalb liest
das Plugin die Datei.

@relation(RK-040, scope=file)
"""

from __future__ import annotations

import fnmatch
import re
from dataclasses import dataclass, field


class RuleFileError(Exception):
    """Die Datei mit den eigenen Regeln lässt sich nicht lesen."""


def parse(text: str) -> list:
    """Zerlegt die Datei in verschachtelte Listen. Zeichenketten in
    Anführungszeichen werden zu ``("str", Inhalt)``, damit ein Name wie
    ``"inner"`` nicht mit dem Schlüsselwort ``inner`` verwechselt wird.
    """
    stack: list[list] = [[]]
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if c.isspace():
            i += 1
        elif c == "#":
            # Kommentar bis zum Ende der Zeile.
            end = text.find("\n", i)
            i = n if end < 0 else end
        elif c == "(":
            stack.append([])
            i += 1
        elif c == ")":
            if len(stack) < 2:
                raise RuleFileError("schließende Klammer ohne öffnende")
            done = stack.pop()
            stack[-1].append(done)
            i += 1
        elif c == '"':
            j, out = i + 1, []
            while j < n and text[j] != '"':
                if text[j] == "\\" and j + 1 < n:
                    j += 1
                out.append(text[j])
                j += 1
            if j >= n:
                raise RuleFileError("Zeichenkette ohne Ende")
            stack[-1].append(("str", "".join(out)))
            i = j + 1
        else:
            j = i
            while j < n and not text[j].isspace() and text[j] not in '()"':
                j += 1
            stack[-1].append(text[i:j])
            i = j
    if len(stack) != 1:
        raise RuleFileError("öffnende Klammer ohne schließende")
    return stack[0]


def _text(token) -> str | None:
    if isinstance(token, tuple):
        return token[1]
    return token if isinstance(token, str) else None


#: Die größte Breite, die das Plugin aus einer Regel übernimmt: 100 mm.
MAX_WIDTH = 100_000_000

#: Die Breite, mit der der Kern rechnet, wenn keine Netzklasse eine nennt.
CORE_TRACK_WIDTH = 200_000

_UNITS = {"mm": 1_000_000, "um": 1_000, "mil": 25_400, "in": 25_400_000}
_LENGTH = re.compile(r"^([0-9]*\.?[0-9]+)\s*(mm|um|mil|in)$")


def length(token) -> int | None:
    """Eine Länge wie ``0.15mm`` oder ``6mil`` in Nanometern."""
    match = _LENGTH.match((_text(token) or "").strip())
    if not match:
        return None
    value = round(float(match.group(1)) * _UNITS[match.group(2)])
    # Mehr ist keine Leiterbahn und brächte die Rechnung des Kerns durcheinander.
    return value if value <= MAX_WIDTH else None


@dataclass
class WidthRule:
    """Eine eigene Regel mit der Vorgabe ``track_width``."""

    name: str
    #: ``None`` für alle Lagen, ``"outer"``, ``"inner"`` oder ein Muster für den Namen.
    layer: str | None = None
    #: Die Lage ist ein Name in Anführungszeichen und kein Schlüsselwort.
    layer_quoted: bool = False
    #: Je Alternative der Bedingung die Netzklassen, die alle zutreffen
    #: müssen. ``None`` ohne Bedingung: Die Regel gilt für jede Klasse.
    classes: list[list[tuple[str, str]]] | None = None
    minimum: int | None = None
    optimum: int | None = None
    maximum: int | None = None

    def on_layer(self, name: str, index: int, count: int) -> bool:
        if self.layer is None:
            return True
        if not self.layer_quoted and self.layer in ("outer", "inner"):
            outer = index in (0, count - 1)
            return outer == (self.layer == "outer")
        return fnmatch.fnmatchcase(name, self.layer)

    def for_class(self, name: str) -> bool:
        if self.classes is None:
            return True
        members = {part.strip() for part in name.split(",")}

        def holds(test: tuple[str, str]) -> bool:
            kind, value = test
            if kind == "is":
                return name == value
            if kind == "is_not":
                return name != value
            return value in members  # "has"

        return any(all(holds(test) for test in group) for group in self.classes)

    def width(self, class_width: int | None) -> int:
        """Die Breite, mit der der Kern unter dieser Regel verlegt: die
        empfohlene, sonst die der Netzklasse in den Grenzen der Regel."""
        if self.optimum is not None:
            return self.optimum
        width = class_width if class_width else CORE_TRACK_WIDTH
        if self.minimum is not None:
            width = max(width, self.minimum)
        if self.maximum is not None:
            width = min(width, self.maximum)
        return width


@dataclass
class Rules:
    widths: list[WidthRule] = field(default_factory=list)
    #: Namen der Regeln zur Leiterbahnbreite, die das Plugin nicht auswerten kann.
    skipped: list[str] = field(default_factory=list)


_CLASS_IS = re.compile(r"""^A\.NetClass\s*(==|!=)\s*(['"])(.*)\2$""")
_CLASS_HAS = re.compile(r"""^A\.hasNetclass\(\s*(['"])(.*)\1\s*\)$""")
_IS_TRACK = re.compile(r"""^A\.Type\s*==\s*(['"])track\1$""", re.IGNORECASE)


def condition_classes(condition: str) -> list[list[tuple[str, str]]] | None:
    """Die Netzklassen einer Bedingung, ``None``, wenn sie mehr verlangt.

    Verstanden werden ``A.NetClass == 'X'``, ``A.NetClass != 'X'``,
    ``A.hasNetclass('X')`` und ``A.Type == 'track'``, verbunden mit ``&&``
    und ``||`` ohne Klammern.
    """
    groups = []
    for alternative in condition.split("||"):
        tests: list[tuple[str, str]] = []
        for atom in alternative.split("&&"):
            atom = atom.strip()
            if match := _CLASS_IS.match(atom):
                tests.append(("is" if match.group(1) == "==" else "is_not", match.group(3)))
            elif match := _CLASS_HAS.match(atom):
                tests.append(("has", match.group(2)))
            elif _IS_TRACK.match(atom):
                continue
            else:
                return None
        groups.append(tests)
    return groups


def read(text: str) -> Rules:
    """Die Regeln zur Leiterbahnbreite aus dem Inhalt einer ``.kicad_dru``-Datei."""
    rules = Rules()
    for entry in parse(text):
        if not isinstance(entry, list) or not entry or entry[0] != "rule":
            continue
        name = _text(entry[1]) if len(entry) > 1 else None
        rule = WidthRule(name=name or "")
        understood, found = True, False
        for part in entry[2:]:
            if not isinstance(part, list) or not part:
                continue
            if part[0] == "constraint" and len(part) > 1 and part[1] == "track_width":
                found = True
                for bound in part[2:]:
                    if isinstance(bound, list) and len(bound) == 2 and bound[0] in ("min", "opt", "max"):
                        value = length(bound[1])
                        if value is None:
                            understood = False
                        elif bound[0] == "min":
                            rule.minimum = value
                        elif bound[0] == "opt":
                            rule.optimum = value
                        else:
                            rule.maximum = value
            elif part[0] == "layer" and len(part) == 2:
                rule.layer = _text(part[1])
                rule.layer_quoted = isinstance(part[1], tuple)
            elif part[0] == "condition" and len(part) == 2:
                rule.classes = condition_classes(_text(part[1]) or "")
                understood = understood and rule.classes is not None
        if not found:
            continue
        if understood and (rule.minimum, rule.optimum, rule.maximum) != (None, None, None):
            rules.widths.append(rule)
        else:
            rules.skipped.append(rule.name)
    return rules


def layer_widths(rules: Rules, class_name: str, class_width: int | None, layers: list[str]) -> dict[str, int]:
    """Die Breite der Netzklasse je Lage, soweit eine Regel sie vorgibt.

    Treffen mehrere Regeln zu, gilt wie in KiCad die, die in der Datei
    zuletzt steht.
    """
    found: dict[str, int] = {}
    for index, layer in enumerate(layers):
        for rule in reversed(rules.widths):
            if rule.on_layer(layer, index, len(layers)) and rule.for_class(class_name):
                width = rule.width(class_width)
                if width is not None and width > 0:
                    found[layer] = width
                break
    return found
