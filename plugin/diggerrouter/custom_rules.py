"""Vorgaben aus den eigenen Regeln von KiCad (RK-040, RTE-031).

KiCad kennt je Netzklasse nur eine Breite. Eine andere Breite auf einzelnen
Lagen gibt der Nutzer über eigene Regeln vor (Datei ``<Projekt>.kicad_dru``,
in KiCad unter Platineneinstellungen, Eigene Regeln):

    (rule "Innenlagen schmal"
      (layer inner)
      (condition "A.NetClass == 'HS'")
      (constraint track_width (min 0.1mm) (opt 0.15mm) (max 0.2mm)))

Auch Leitungslänge und Längengleichheit stehen nur dort:

    (rule "Takt"
      (condition "A.NetName == '/CLK*'")
      (constraint length (min 40mm) (max 45mm)))
    (rule "Bus gleich lang"
      (condition "A.NetClass == 'DDR'")
      (constraint skew (max 0.5mm)))

Dieses Modul liest daraus, was der Kern braucht: je Netzklasse und Lage die
Breite (RK-040), je Netz die erlaubte Länge und ob es beim Schieben liegen
bleibt (RTE-031). Bedingungen wertet es aus, soweit sie nach Netzklasse und
Netzname unterscheiden. Regeln mit anderen Bedingungen (Flächen, Bauteile,
ein zweites Objekt) lassen sich ohne die Platine nicht auswerten: Sie werden
genannt und nicht angewendet.

Die IPC-API liefert die eigenen Regeln nicht (KiCad 10.0.8), deshalb liest
das Plugin die Datei.

@relation(RK-040, RTE-031, scope=file)
"""

from __future__ import annotations

import fnmatch
import re
from collections.abc import Iterable
from dataclasses import dataclass, field

from .i18n import tr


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
                raise RuleFileError(tr("closing parenthesis without an opening one"))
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
                raise RuleFileError(tr("string without an end"))
            stack[-1].append(("str", "".join(out)))
            i = j + 1
        else:
            j = i
            while j < n and not text[j].isspace() and text[j] not in '()"':
                j += 1
            stack[-1].append(text[i:j])
            i = j
    if len(stack) != 1:
        raise RuleFileError(tr("opening parenthesis without a closing one"))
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


#: Die größte Leitungslänge, die das Plugin aus einer Regel übernimmt: 100 m.
MAX_LENGTH = 100_000_000_000


def length(token, limit: int = MAX_WIDTH) -> int | None:
    """Eine Länge wie ``0.15mm`` oder ``6mil`` in Nanometern."""
    match = _LENGTH.match((_text(token) or "").strip())
    if not match:
        return None
    value = round(float(match.group(1)) * _UNITS[match.group(2)])
    # Mehr ist keine Leiterbahn und brächte die Rechnung des Kerns durcheinander.
    return value if value <= limit else None


def _glob(pattern: str, value: str, ignore_case: bool) -> bool:
    """Vergleich wie in KiCad: ``*`` steht für beliebig viele Zeichen, ``?``
    für eines. Ohne Rückverfolgung über mehr als einen Stern, damit auch
    ein Muster aus einer fremden Datei schnell entschieden ist."""
    if ignore_case:
        pattern, value = pattern.casefold(), value.casefold()
    at = spot = 0
    star = -1
    for _ in range((len(pattern) + 1) * (len(value) + 1) + 1):
        if at == len(value):
            break
        here = len(pattern) if spot >= len(pattern) else spot
        if here < len(pattern) and pattern[here] == "*":
            star, spot, mark = here, here + 1, at
        elif here < len(pattern) and pattern[here] in ("?", value[at]):
            at, spot = at + 1, here + 1
        elif star >= 0:
            # Der letzte Stern nimmt ein Zeichen mehr.
            mark += 1
            at, spot = mark, star + 1
        else:
            return False
    return at == len(value) and all(c == "*" for c in pattern[spot:])


#: Längste Bedingung und tiefste Schachtelung, die das Plugin auswertet.
MAX_TOKENS = 400
MAX_DEPTH = 40

_TOKEN = re.compile(
    r"""\s*(?:
        (?P<op>==|!=|&&|\|\||!|\(|\))
      | '(?P<str>[^']*)'
      | (?P<name>[A-Za-z_][A-Za-z_0-9.]*)
    )""",
    re.VERBOSE,
)

_FIELDS = {"a.netclass": "class", "a.netname": "net", "a.type": "type"}
_FUNCTIONS = {"a.hasnetclass": "has", "a.hasexactnetclass": "exact"}


class Condition:
    """Die Bedingung einer Regel, soweit sie nach Netzklasse und Netzname
    unterscheidet.

    Verstanden werden ``A.NetClass``, ``A.NetName`` und ``A.Type`` mit ``==``
    und ``!=``, ``A.hasNetclass('X')`` und ``A.hasExactNetclass('X')``,
    verbunden mit ``&&``, ``||``, ``!`` und Klammern. Ausgewertet wird wie in
    KiCad 10.0.8 (am DRC gemessen): ``==`` vergleicht ohne Groß- und
    Kleinschreibung und kennt ``*`` und ``?``, die Funktionen kennen ``*`` und
    ``?`` und achten auf Groß- und Kleinschreibung.
    """

    def __init__(self, tree: tuple, uses_net: bool) -> None:
        self.tree = tree
        #: Die Bedingung fragt nach dem Namen des Netzes.
        self.uses_net = uses_net

    @classmethod
    def parse(cls, text: str) -> Condition | None:
        """``None``, wenn die Bedingung mehr verlangt, als das Plugin weiß."""
        tokens: list[tuple[str, str]] = []
        at = 0
        text = text.rstrip()
        while at < len(text):
            match = _TOKEN.match(text, at)
            if not match:
                return None
            kind = match.lastgroup or ""
            tokens.append((kind, match.group(kind)))
            at = match.end()
            if len(tokens) > MAX_TOKENS:
                return None
        parser = _Parser(tokens)
        try:
            tree = parser.either()
        except _Unknown:
            return None
        if parser.at != len(tokens):
            return None
        return cls(tree, parser.uses_net)

    def holds(self, class_name: str, net: str = "") -> bool:
        """Die Bedingung trifft auf Leiterbahnen des Netzes zu."""
        return _holds(self.tree, class_name or "Default", net)


class _Unknown(Exception):
    pass


class _Parser:
    def __init__(self, tokens: list[tuple[str, str]]) -> None:
        self.tokens = tokens
        self.at = 0
        self.depth = 0
        self.uses_net = False

    def peek(self) -> tuple[str, str]:
        return self.tokens[self.at] if self.at < len(self.tokens) else ("end", "")

    def take(self, kind: str, value: str | None = None) -> str:
        found = self.peek()
        if found[0] != kind or (value is not None and found[1] != value):
            raise _Unknown
        self.at += 1
        return found[1]

    def either(self) -> tuple:
        tree = self.both()
        while self.peek() == ("op", "||"):
            self.at += 1
            tree = ("or", tree, self.both())
        return tree

    def both(self) -> tuple:
        tree = self.single()
        while self.peek() == ("op", "&&"):
            self.at += 1
            tree = ("and", tree, self.single())
        return tree

    def single(self) -> tuple:
        if self.peek() in (("op", "!"), ("op", "(")):
            self.depth += 1
            if self.depth > MAX_DEPTH:
                raise _Unknown
            try:
                if self.take("op") == "!":
                    return ("not", self.single())
                tree = self.either()
                self.take("op", ")")
                return tree
            finally:
                self.depth -= 1
        name = self.take("name").lower()
        if name in _FUNCTIONS:
            self.take("op", "(")
            value = self.take("str")
            self.take("op", ")")
            return (_FUNCTIONS[name], value)
        if name not in _FIELDS:
            raise _Unknown
        kind, operator = self.peek()
        if kind != "op" or operator not in ("==", "!="):
            raise _Unknown
        self.at += 1
        self.uses_net |= _FIELDS[name] == "net"
        test = ("is", _FIELDS[name], self.take("str"))
        return test if operator == "==" else ("not", test)


def _holds(tree: tuple, class_name: str, net: str) -> bool:
    kind = tree[0]
    if kind == "or":
        return _holds(tree[1], class_name, net) or _holds(tree[2], class_name, net)
    if kind == "and":
        return _holds(tree[1], class_name, net) and _holds(tree[2], class_name, net)
    if kind == "not":
        return not _holds(tree[1], class_name, net)
    if kind == "has":
        return any(_glob(tree[1], part.strip(), False) for part in class_name.split(","))
    if kind == "exact":
        return _glob(tree[1], class_name, False)
    # Das Plugin verlegt Leiterbahnen: Für sie fragt es die Regeln ab.
    value = {"class": class_name, "net": net, "type": "Track"}[tree[1]]
    return _glob(tree[2], value, True)


@dataclass
class WidthRule:
    """Eine eigene Regel mit der Vorgabe ``track_width``."""

    name: str
    #: ``None`` für alle Lagen, ``"outer"``, ``"inner"`` oder ein Muster für den Namen.
    layer: str | None = None
    #: Die Lage ist ein Name in Anführungszeichen und kein Schlüsselwort.
    layer_quoted: bool = False
    #: ``None`` ohne Bedingung: Die Regel gilt für jede Klasse.
    condition: Condition | None = None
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
        return self.condition is None or self.condition.holds(name)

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
class LengthRule:
    """Eine eigene Regel zur Leitungslänge (``length``) oder zur
    Längengleichheit (``skew``)."""

    name: str
    condition: Condition | None = None
    #: Grenzen der Länge in Nanometern. Beide ``None`` heißt: Netze unter
    #: dieser Regel bleiben beim Schieben liegen.
    minimum: int | None = None
    maximum: int | None = None
    fixed: bool = False
    #: Längengleichheit (``skew``) statt Leitungslänge (``length``).
    skew: bool = False

    def for_net(self, net: str, class_name: str) -> bool:
        return self.condition is None or self.condition.holds(class_name, net)


@dataclass
class Rules:
    widths: list[WidthRule] = field(default_factory=list)
    #: Regeln zu Leitungslänge und Längengleichheit, in der Reihenfolge der Datei.
    lengths: list[LengthRule] = field(default_factory=list)
    #: Namen der Regeln zur Leiterbahnbreite, die das Plugin nicht auswerten kann.
    skipped: list[str] = field(default_factory=list)
    #: Namen der Regeln zu Länge und Längengleichheit, deren Bedingung das
    #: Plugin nicht auswerten kann.
    skipped_lengths: list[str] = field(default_factory=list)


def _bounds(part: list, limit: int) -> tuple[dict[str, int], bool]:
    """Die Grenzen ``min``, ``opt`` und ``max`` einer Vorgabe und ob alles
    daran verstanden wurde."""
    found: dict[str, int] = {}
    understood = True
    for bound in part[2:]:
        if isinstance(bound, list) and len(bound) == 2 and bound[0] in ("min", "opt", "max"):
            value = length(bound[1], limit)
            if value is None:
                understood = False
            else:
                found[bound[0]] = value
        else:
            # Zum Beispiel ``(within_diff_pairs)`` oder eine Laufzeit.
            understood = False
    return found, understood


def read(text: str) -> Rules:
    """Die Regeln zu Leiterbahnbreite, Leitungslänge und Längengleichheit aus
    dem Inhalt einer ``.kicad_dru``-Datei.

    @relation(RK-040, RTE-031, scope=function)
    """
    rules = Rules()
    for entry in parse(text):
        if not isinstance(entry, list) or not entry or entry[0] != "rule":
            continue
        name = (_text(entry[1]) if len(entry) > 1 else None) or ""
        layer, layer_quoted = None, False
        condition, known = None, True
        constraints = []
        for part in entry[2:]:
            if not isinstance(part, list) or not part:
                continue
            if part[0] == "constraint" and len(part) > 1:
                constraints.append(part)
            elif part[0] == "layer" and len(part) == 2:
                layer, layer_quoted = _text(part[1]), isinstance(part[1], tuple)
            elif part[0] == "condition" and len(part) == 2:
                condition = Condition.parse(_text(part[1]) or "")
                known = condition is not None
        for part in constraints:
            if part[1] == "track_width":
                bounds, understood = _bounds(part, MAX_WIDTH)
                # Der Kern kennt die Breite je Netzklasse, nicht je Netz.
                if known and understood and bounds and not (condition and condition.uses_net):
                    rules.widths.append(
                        WidthRule(
                            name=name,
                            layer=layer,
                            layer_quoted=layer_quoted,
                            condition=condition,
                            minimum=bounds.get("min"),
                            optimum=bounds.get("opt"),
                            maximum=bounds.get("max"),
                        )
                    )
                else:
                    rules.skipped.append(name)
            elif part[1] in ("length", "skew"):
                if not known:
                    rules.skipped_lengths.append(name)
                    continue
                bounds, understood = _bounds(part, MAX_LENGTH)
                rule = LengthRule(name=name, condition=condition, skew=part[1] == "skew")
                if part[1] == "length" and understood and layer is None:
                    rule.minimum, rule.maximum = bounds.get("min"), bounds.get("max")
                else:
                    # Gleich lang wie andere Netze, nur auf einer Lage oder
                    # als Laufzeit: Das rechnet der Kern nicht nach.
                    rule.fixed = True
                rules.lengths.append(rule)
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


def net_specs(rules: Rules, nets: Iterable[tuple[str, str | None]]) -> dict[str, dict]:
    """Je Netz, was der Kern beim Schieben einhalten muss (RTE-031).

    ``nets`` sind Paare aus Netzname und Netzklasse. Für die Länge gilt wie
    in KiCad die Regel zur Länge, die in der Datei zuletzt steht: Der Kern verschiebt
    das Netz nur, wenn es danach in ihren Grenzen bleibt. Ein Netz unter
    einer Regel zur Längengleichheit bleibt liegen, so bleibt es so lang wie
    seine Partner.

    @relation(RTE-031, scope=function)
    """
    specs: dict[str, dict] = {}
    if not rules.lengths:
        return specs
    for net, class_name in nets:
        matching = [rule for rule in rules.lengths if rule.for_net(net, class_name or "Default")]
        if not matching:
            continue
        spec: dict = {}
        # Länge und Längengleichheit gelten nebeneinander. Je Vorgabe zählt
        # die letzte Regel der Datei.
        limits = [rule for rule in matching if not rule.skew]
        last = limits[-1] if limits else None
        if any(rule.skew for rule in matching) or (last is not None and last.fixed):
            spec["fixed"] = True
        if last is not None and not last.fixed:
            bounds = {"min": last.minimum, "max": last.maximum}
            bounds = {key: value for key, value in bounds.items() if value is not None}
            if bounds:
                spec["length"] = bounds
        if spec:
            specs[net] = spec
    return specs
