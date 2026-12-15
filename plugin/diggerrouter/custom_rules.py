"""Constraints from the custom rules of KiCad (RK-040, RTE-031).

KiCad knows only one width per net class. The user sets another width on
single layers through custom rules (file ``<project>.kicad_dru``, in KiCad
under Board Setup, Custom Rules):

    (rule "Inner layers narrow"
      (layer inner)
      (condition "A.NetClass == 'HS'")
      (constraint track_width (min 0.1mm) (opt 0.15mm) (max 0.2mm)))

Track length and length matching are found only there as well:

    (rule "Clock"
      (condition "A.NetName == '/CLK*'")
      (constraint length (min 40mm) (max 45mm)))
    (rule "Bus equal length"
      (condition "A.NetClass == 'DDR'")
      (constraint skew (max 0.5mm)))

This module reads from it what the core needs: per net class and layer the
width (RK-040), per net the allowed length and whether it stays in place when
shoving (RTE-031). It evaluates conditions as far as they distinguish by net
class and net name. Rules with other conditions (zones, components, a second
object) cannot be evaluated without the board: they are named and not applied.

The IPC API does not deliver the custom rules (KiCad 10.0.8), therefore the
plugin reads the file.

@relation(RK-040, RTE-031, scope=file)
"""

from __future__ import annotations

import fnmatch
import re
from collections.abc import Iterable
from dataclasses import dataclass, field

from .i18n import tr


class RuleFileError(Exception):
    """The file with the custom rules cannot be read."""


def parse(text: str) -> list:
    """Splits the file into nested lists. Strings in quotes become ``("str",
    content)`` so that a name like ``"inner"`` is not mistaken for the
    keyword ``inner``.
    """
    stack: list[list] = [[]]
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if c.isspace():
            i += 1
        elif c == "#":
            # Comment up to the end of the line.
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


#: The largest width the plugin takes from a rule: 100 mm.
MAX_WIDTH = 100_000_000

#: The width the core computes with if no net class names one.
CORE_TRACK_WIDTH = 200_000

_UNITS = {"mm": 1_000_000, "um": 1_000, "mil": 25_400, "in": 25_400_000}
_LENGTH = re.compile(r"^([0-9]*\.?[0-9]+)\s*(mm|um|mil|in)$")


#: The largest track length the plugin takes from a rule: 100 m.
MAX_LENGTH = 100_000_000_000


def length(token, limit: int = MAX_WIDTH) -> int | None:
    """A length like ``0.15mm`` or ``6mil`` in nanometres."""
    match = _LENGTH.match((_text(token) or "").strip())
    if not match:
        return None
    value = round(float(match.group(1)) * _UNITS[match.group(2)])
    # More is not a track and would upset the computation of the core.
    return value if value <= limit else None


def _glob(pattern: str, value: str, ignore_case: bool) -> bool:
    """Comparison as in KiCad: ``*`` stands for any number of characters,
    ``?`` for one. Without backtracking over more than one star, so that
    a pattern from a foreign file is decided quickly too."""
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
            # The last star takes one more character.
            mark += 1
            at, spot = mark, star + 1
        else:
            return False
    return at == len(value) and all(c == "*" for c in pattern[spot:])


#: Longest condition and deepest nesting that the plugin evaluates.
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
    """The condition of a rule, as far as it distinguishes by net class and
    net name.

    Understood are ``A.NetClass``, ``A.NetName`` and ``A.Type`` with ``==``
    and ``!=``, ``A.hasNetclass('X')`` and ``A.hasExactNetclass('X')``,
    combined with ``&&``, ``||``, ``!`` and parentheses. Evaluation is as in
    KiCad 10.0.8 (measured at the DRC): ``==`` compares case-insensitively and
    knows ``*`` and ``?``, the functions know ``*`` and ``?`` and are
    case-sensitive.
    """

    def __init__(self, tree: tuple, uses_net: bool) -> None:
        self.tree = tree
        #: The condition asks for the name of the net.
        self.uses_net = uses_net

    @classmethod
    def parse(cls, text: str) -> Condition | None:
        """``None`` if the condition demands more than the plugin knows."""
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
        """The condition applies to tracks of the net."""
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
    # The plugin lays tracks: it queries the rules for them.
    value = {"class": class_name, "net": net, "type": "Track"}[tree[1]]
    return _glob(tree[2], value, True)


@dataclass
class WidthRule:
    """A custom rule with the constraint ``track_width``."""

    name: str
    #: ``None`` for all layers, ``"outer"``, ``"inner"`` or a pattern for the name.
    layer: str | None = None
    #: The layer is a name in quotes and not a keyword.
    layer_quoted: bool = False
    #: ``None`` without a condition: the rule applies to every class.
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
        """The width with which the core lays under this rule: the
        recommended one, otherwise that of the net class within the
        limits of the rule."""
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
    """A custom rule for track length (``length``) or length matching
    (``skew``)."""

    name: str
    condition: Condition | None = None
    #: Limits of the length in nanometres. Both ``None`` means: nets under
    #: this rule stay in place when shoving.
    minimum: int | None = None
    maximum: int | None = None
    fixed: bool = False
    #: Length matching (``skew``) instead of track length (``length``).
    skew: bool = False

    def for_net(self, net: str, class_name: str) -> bool:
        return self.condition is None or self.condition.holds(class_name, net)


@dataclass
class Rules:
    widths: list[WidthRule] = field(default_factory=list)
    #: Rules for track length and length matching, in the order of the file.
    lengths: list[LengthRule] = field(default_factory=list)
    #: Names of the rules for the track width that the plugin cannot evaluate.
    skipped: list[str] = field(default_factory=list)
    #: Names of the rules for length and length matching whose condition the
    #: plugin cannot evaluate.
    skipped_lengths: list[str] = field(default_factory=list)


def _bounds(part: list, limit: int) -> tuple[dict[str, int], bool]:
    """The limits ``min``, ``opt`` and ``max`` of a constraint and whether
    everything about it was understood."""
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
            # For example ``(within_diff_pairs)`` or a propagation delay.
            understood = False
    return found, understood


def read(text: str) -> Rules:
    """The rules for track width, track length and length matching from the
    content of a ``.kicad_dru`` file.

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
                # The core knows the width per net class, not per net.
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
                    # As long as other nets, only on one layer or as a
                    # propagation delay: the core does not verify that.
                    rule.fixed = True
                rules.lengths.append(rule)
    return rules


def layer_widths(rules: Rules, class_name: str, class_width: int | None, layers: list[str]) -> dict[str, int]:
    """The width of the net class per layer, as far as a rule sets it.

    If several rules apply, the one that comes last in the file wins, as in
    KiCad.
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
    """Per net, what the core has to respect when shoving (RTE-031).

    ``nets`` are pairs of net name and net class. For the length, as in KiCad, the
    length rule that comes last in the file applies: the core moves the net only if
    it stays within its limits afterwards. A net under a rule for length matching
    stays in place, so it stays as long as its partners.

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
        # Length and length matching apply side by side. For each constraint
        # the last rule of the file counts.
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
