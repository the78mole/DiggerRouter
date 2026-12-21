"""Reads the board through the IPC API of KiCad into the data model of the
core.

The result is a ``dict`` that can be passed to ``digger-core`` as JSON. The
structure is described in ``board/src/model.rs``: lengths in nanometres, points
as ``[x, y]``, layers with their fixed name (``F.Cu``, ``In1.Cu``, ...). The
fixed name does not change when the user renames a layer.

@relation(ARCH-001, ARCH-014, scope=file)
"""

from __future__ import annotations

import math
from typing import Any, Iterable

from .project_file import (
    apply_custom_rules,
    apply_length_rules,
    microvias_from_project,
    project_classes,
    read_custom_rules,
    read_project,
    rules_from_project,
)

#: Version of the data model, must match ``SCHEMA`` in the core.
SCHEMA = 1

#: Largest deviation between an arc and its chords in nanometres.
ARC_ERROR_NM = 1_000.0

#: This is how the names of the nets begin that KiCad gives to unconnected
#: pins.
UNCONNECTED_PREFIX = "unconnected-("

Point = list  # [x, y]


def flatten_arc(start: Point, mid: Point, end: Point, max_error: float = ARC_ERROR_NM) -> list[Point]:
    """Approximates the arc from ``start`` over ``mid`` to ``end`` by chords.

    @relation(ARCH-019, scope=function)
    """
    (ax, ay), (bx, by), (cx, cy) = start, mid, end
    d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by))
    if abs(d) < 1.0:
        return [list(start), list(end)]
    a2, b2, c2 = ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy
    ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d
    uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d
    radius = math.hypot(ax - ux, ay - uy)
    a_start = math.atan2(ay - uy, ax - ux)
    ccw_mid = (math.atan2(by - uy, bx - ux) - a_start) % math.tau
    ccw_end = (math.atan2(cy - uy, cx - ux) - a_start) % math.tau
    # Choose the sense of rotation so that the arc runs over the middle point.
    sweep = ccw_end if ccw_mid <= ccw_end else ccw_end - math.tau
    step = 2.0 * math.acos(1.0 - max_error / radius) if max_error < radius else math.pi
    segments = min(max(math.ceil(abs(sweep) / step), 2), 1 << 16)
    points = [list(start)]
    for i in range(1, segments):
        angle = a_start + sweep * i / segments
        points.append([round(ux + radius * math.cos(angle)), round(uy + radius * math.sin(angle))])
    points.append(list(end))
    return points


def _xy(vector: Any) -> Point:
    return [int(vector.x), int(vector.y)]


def _ring(polyline: Any) -> list[Point]:
    """Points of a polyline of KiCad, arcs become chords."""
    points: list[Point] = []

    def add(point: Point) -> None:
        if not points or points[-1] != point:
            points.append(point)

    for node in polyline.nodes:
        if node.has_arc:
            arc = node.arc
            for point in flatten_arc(_xy(arc.start), _xy(arc.mid), _xy(arc.end)):
                add(point)
        else:
            add(_xy(node.point))
    if len(points) > 1 and points[0] == points[-1]:
        points.pop()
    return points


def polygon_to_model(polygon: Any) -> dict | None:
    """A ``PolygonWithHoles`` of KiCad in the data model of the core.

    @relation(ARCH-019, scope=function)
    """
    outline = _ring(polygon.outline)
    if len(outline) < 3:
        return None
    holes = [ring for ring in (_ring(hole) for hole in polygon.holes) if len(ring) >= 3]
    return {"outline": outline, "holes": holes}


def copper_layers(board: Any) -> list[tuple[int, str]]:
    """The copper layers of the board from top to bottom: ``(layer, fixed
    name)``."""
    from kipy.board_types import BoardLayer
    from kipy.util.board_layer import canonical_name, is_copper_layer

    enabled = [layer for layer in board.get_enabled_layers() if is_copper_layer(layer)]
    inner = sorted(
        (layer for layer in enabled if layer not in (BoardLayer.BL_F_Cu, BoardLayer.BL_B_Cu)),
        key=lambda layer: int(canonical_name(layer)[2:-3]),
    )
    ordered = [BoardLayer.BL_F_Cu, *inner, BoardLayer.BL_B_Cu]
    return [(layer, canonical_name(layer)) for layer in ordered if layer in enabled]


def layer_heights(board: Any, layers: list[tuple[int, str]]) -> dict[str, tuple[int, int]]:
    """Per copper layer the distance of its top side and of its bottom side
    from the top side of the topmost copper, from the stackup of the board.

    With it the core counts the height of the vias towards the track length
    (RTE-031), as the DRC of KiCad does: from the copper of one layer to the
    copper of the other, both included. Without a stackup the value stays
    empty.

    @relation(RTE-031, scope=function)
    """
    names = dict(layers)
    try:
        entries = list(board.get_stackup().layers)
    except Exception:  # noqa: BLE001 - without a stackup no via counts towards the length
        return {}
    heights: dict[str, tuple[int, int]] = {}
    depth = 0
    for entry in entries:
        thickness = max(int(getattr(entry, "thickness", 0) or 0), 0)
        name = names.get(getattr(entry, "layer", None))
        if name is not None:
            heights[name] = (depth, depth + thickness)
        elif not heights:
            # Solder mask and silkscreen above the topmost copper.
            continue
        depth += thickness
    return heights if len(heights) == len(layers) else {}


def _pad_polygons(board: Any, pads: list, layer: int) -> dict[str, Any]:
    """Copper of the pads on one layer, by the ID of the pad.

    ``Board.get_pad_shapes_as_polygons`` drops pads without copper on the
    layer from the list. The assignment is lost that way, therefore this
    function evaluates the answer of KiCad itself.
    """
    from kipy.geometry import PolygonWithHoles
    from kipy.proto.board import board_commands_pb2

    command = board_commands_pb2.GetPadShapeAsPolygon()
    command.board.CopyFrom(board.document)
    command.layer = layer
    command.pads.extend(pad.id for pad in pads)
    response = board.client.send(command, board_commands_pb2.PadShapeAsPolygonResponse)
    return {
        pad_id.value: PolygonWithHoles(polygon)
        for pad_id, polygon in zip(response.pads, response.polygons)
    }


def _closed(points: list[Point]) -> list[Point]:
    return [*points, points[0]] if points and points[0] != points[-1] else points


def graphic_to_model(shape: Any, layer_name: str) -> dict | None:
    """Graphics on a copper layer: filled areas and lines with a width.

    @relation(ARCH-019, scope=function)
    """
    from kipy import board_types as bt

    attributes = shape.attributes
    width = max(int(attributes.stroke.width), 0)
    filled = attributes.fill.filled
    polygons: list[dict] = []
    outlines: list[list[Point]] = []
    if isinstance(shape, bt.BoardSegment):
        outlines.append([_xy(shape.start), _xy(shape.end)])
    elif isinstance(shape, bt.BoardArc):
        outlines.append(flatten_arc(_xy(shape.start), _xy(shape.mid), _xy(shape.end)))
    elif isinstance(shape, bt.BoardCircle):
        (cx, cy), radius = _xy(shape.center), shape.radius()
        ring = [
            [round(cx + radius * math.cos(math.tau * i / 64)), round(cy + radius * math.sin(math.tau * i / 64))]
            for i in range(64)
        ]
        outlines.append(_closed(ring))
        if filled:
            polygons.append({"outline": ring, "holes": []})
    elif isinstance(shape, bt.BoardRectangle):
        (x0, y0), (x1, y1) = _xy(shape.top_left), _xy(shape.bottom_right)
        ring = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
        outlines.append(_closed(ring))
        if filled:
            polygons.append({"outline": ring, "holes": []})
    elif isinstance(shape, bt.BoardPolygon):
        for polygon in shape.polygons:
            model = polygon_to_model(polygon)
            if model is None:
                continue
            outlines.extend(_closed(ring) for ring in [model["outline"], *model["holes"]])
            if filled:
                polygons.append(model)
    elif isinstance(shape, bt.BoardBezier):
        p0, p1, p2, p3 = (_xy(p) for p in (shape.start, shape.control1, shape.control2, shape.end))
        curve = []
        for i in range(33):
            t = i / 32
            a, b, c, d = (1 - t) ** 3, 3 * t * (1 - t) ** 2, 3 * t * t * (1 - t), t**3
            curve.append(
                [round(a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0]),
                 round(a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1])]
            )
        outlines.append(curve)
    else:
        return None
    return {
        "id": shape.id.value,
        "net": shape.net.name,
        "layer": layer_name,
        "polygons": polygons,
        "strokes": [{"points": points, "width": width} for points in outlines if width > 0 or not filled],
        "locked": _locked(shape),
    }


def _is_no_connect(pad: Any) -> bool:
    """Is the pad marked as not connected in the schematic (RTE-010)?

    @relation(RTE-010, scope=function)
    """
    from kipy.proto.common.types import base_types_pb2

    try:
        pin = pad.symbol_pin
        if pin.no_connect or pin.type == base_types_pb2.ElectricalPinType.EPT_NO_CONNECT:
            return True
    except AttributeError:
        # Before KiCad 10.0.7 the API does not deliver the pin of the symbol.
        pass
    return pad.net.name.startswith(UNCONNECTED_PREFIX)


def _nm(value: Any) -> int | None:
    """Length in nanometres or ``None`` if KiCad names no value."""
    try:
        number = int(value)
    except (TypeError, ValueError):
        return None
    return number if number > 0 else None


#: Values of ``ZoneConnectionStyle`` of the IPC API (``ZCS_NONE``,
#: ``ZCS_THERMAL``, ``ZCS_FULL``, ``ZCS_PTH_THERMAL``). Unknown and inherited
#: are missing.
# @relation(RK-035, scope=line)
ZONE_CONNECTIONS = {2: "none", 3: "thermal", 4: "solid", 5: "thermal"}


def pad_clearance(pad: Any, footprint: int | None) -> int | None:
    """The clearance of a pad of its own to foreign copper in nanometres
    (RK-074).

    The value at the pad takes precedence over that at the component. Without
    both the clearance of the net class applies: ``None``.

    @relation(RK-074, scope=function)
    """
    own = getattr(pad, "copper_clearance_override", None)
    return own if own is not None else footprint


def zone_connection(settings: Any) -> str | None:
    """Kind of connection to copper zones from the settings of a pad or a zone (RK-035).

    ``None`` means inherited: at the pad the value of the zone then applies. The IPC API does not
    deliver the value at the footprint. Thermal reliefs only for through-hole pads count like
    thermal reliefs, because the pad is connected in both cases.

    @relation(RK-035, scope=function)
    """
    return ZONE_CONNECTIONS.get(getattr(settings, "zone_connection", None))


def netclass_to_model(netclass: Any) -> dict:
    """Constraints of a net class for routing (RTE-005).

    @relation(RTE-005, scope=function)
    """
    return {
        "name": netclass.name,
        "clearance": _nm(netclass.clearance),
        "track_width": _nm(netclass.track_width),
        "via_diameter": _nm(netclass.via_diameter),
        "via_drill": _nm(netclass.via_drill),
        "microvia_diameter": _nm(getattr(netclass, "microvia_diameter", None)),
        "microvia_drill": _nm(getattr(netclass, "microvia_drill", None)),
    }


def text_models(board: Any, layer_names: dict) -> list[dict]:
    """Text on copper layers as graphics without a net.

    The IPC API does not deliver the strokes of a text one by one. The core
    therefore gets the bounding rectangle and keeps clear of it.

    @relation(ARCH-019, scope=function)
    """
    texts = [text for text in board.get_text() if getattr(text, "layer", None) in layer_names]
    if not texts:
        return []
    boxes = board.get_item_bounding_box(texts)
    models = []
    # Without a rectangle the entry is missing in the answer. Then the
    # assignment no longer fits, and every text is asked for separately.
    if len(boxes) != len(texts):
        boxes = [board.get_item_bounding_box(text) for text in texts]
    for text, box in zip(texts, boxes):
        if box is None:
            continue
        (x0, y0), (w, h) = _xy(box.pos), _xy(box.size)
        models.append(
            {
                "id": text.id.value,
                "net": "",
                "layer": layer_names[text.layer],
                "polygons": [{"outline": [[x0, y0], [x0 + w, y0], [x0 + w, y0 + h], [x0, y0 + h]], "holes": []}],
                "strokes": [],
                "locked": _locked(text),
            }
        )
    return models


def keepout_to_model(zone: Any, layer_names: dict) -> dict | None:
    """A keepout area of KiCad in the data model of the core (RK-030).

    Keepout areas that forbid neither tracks nor vias are dropped.
    ``layer_names`` names the copper layers. Other layers are dropped.

    @relation(RK-030, scope=function)
    """
    settings = zone.proto.rule_area_settings
    tracks, vias = bool(settings.keepout_tracks), bool(settings.keepout_vias)
    if not tracks and not vias:
        return None
    layers = [layer_names[layer] for layer in zone.layers if layer in layer_names]
    polygon = polygon_to_model(zone.outline)
    if not layers or polygon is None:
        return None
    return {"id": zone.id.value, "layers": layers, "polygons": [polygon], "tracks": tracks, "vias": vias}


def _length(item: Any, name: str) -> int | None:
    """A length of the item in nanometres. ``None`` if it does not name one."""
    value = getattr(item, name, None)
    return int(value) if isinstance(value, (int, float)) and value > 0 else None


def _locked(item: Any) -> bool:
    return bool(getattr(item, "locked", False))


def _component_models(footprints: list) -> tuple[list[dict], dict[str, str], dict[str, int | None]]:
    """The components, and per pad its reference and the clearance of its component."""
    references: dict[str, str] = {}
    # Clearance of the component of its own, per pad (RK-074).
    footprint_clearance: dict[str, int | None] = {}
    components = []
    for footprint in footprints:
        reference = footprint.reference_field.text.value
        components.append({"reference": reference, "role": None, "target": None})
        for pad in footprint.definition.pads:
            references[pad.id.value] = reference
            footprint_clearance[pad.id.value] = getattr(
                getattr(footprint, "overrides", None), "copper_clearance", None
            )
    return components, references, footprint_clearance


def _net_models(board: Any) -> tuple[list[dict], dict[str, dict], dict | None]:
    """The nets with their class, the net classes by name and the project file.

    The project file adds what the IPC API does not name for a net class.
    """
    nets = [net for net in board.get_nets() if net.name]
    classes = board.get_netclass_for_nets(nets) if nets else {}
    net_models = [
        {"name": net.name, "class": classes[net.name].name if net.name in classes else None}
        for net in nets
    ]
    class_models = {}
    for netclass in [*classes.values(), *project_classes(board)]:
        if netclass.name not in class_models:
            class_models[netclass.name] = netclass_to_model(netclass)
    project = read_project(board)
    for name, sizes in microvias_from_project(project).items():
        if name in class_models:
            for key, value in sizes.items():
                # What the IPC API names takes precedence.
                if class_models[name].get(key) is None:
                    class_models[name][key] = value
    return net_models, class_models, project


def _pad_models(
    board: Any,
    layers: list[tuple[int, str]],
    references: dict[str, str],
    footprint_clearance: dict[str, int | None],
) -> list[dict]:
    pads = list(board.get_pads())
    shapes: dict[str, list[dict]] = {pad.id.value: [] for pad in pads}
    for layer, name in layers:
        # KiCad delivers the shape also for layers on which the pad does not
        # lie at all. Therefore ask only for the pads that have the layer in
        # their padstack.
        on_layer = [pad for pad in pads if layer in pad.padstack.layers]
        if not on_layer:
            continue
        for pad_id, polygon in _pad_polygons(board, on_layer, layer).items():
            model = polygon_to_model(polygon)
            if model is not None:
                shapes[pad_id].append({"layer": name, "polygons": [model]})
    pad_models = []
    for pad in pads:
        drill = pad.padstack.drill.diameter
        pad_models.append(
            {
                "id": pad.id.value,
                "net": pad.net.name,
                "component": references.get(pad.id.value, ""),
                "number": pad.number,
                "position": _xy(pad.position),
                "no_connect": _is_no_connect(pad),
                "shapes": shapes[pad.id.value],
                "drill": _xy(drill) if drill.x > 0 and drill.y > 0 else None,
                "zone_connection": zone_connection(getattr(pad.padstack, "zone_settings", None)),
                "clearance": pad_clearance(pad, footprint_clearance.get(pad.id.value)),
            }
        )
    return pad_models


def _track_models(board: Any, layer_names: dict) -> list[dict]:
    from kipy.board_types import ArcTrack

    track_models = []
    for track in board.get_tracks():
        if track.layer not in layer_names:
            continue
        track_models.append(
            {
                "id": track.id.value,
                "net": track.net.name,
                "layer": layer_names[track.layer],
                "start": _xy(track.start),
                "end": _xy(track.end),
                "mid": _xy(track.mid) if isinstance(track, ArcTrack) else None,
                "width": int(track.width),
                "locked": _locked(track),
            }
        )
    return track_models


def _via_models(board: Any, layers: list[tuple[int, str]], layer_names: dict) -> list[dict]:
    first, last = layers[0][0], layers[-1][0]
    via_models = []
    for via in board.get_vias():
        drill = via.padstack.drill
        start = drill.start_layer if drill.start_layer in layer_names else first
        end = drill.end_layer if drill.end_layer in layer_names else last
        via_models.append(
            {
                "id": via.id.value,
                "net": via.net.name,
                "position": _xy(via.position),
                "diameter": int(via.diameter),
                "drill": int(via.drill_diameter),
                "layers": [layer_names[start], layer_names[end]],
                "locked": _locked(via),
            }
        )
    return via_models


def _keepout_models(board_zones: list, footprints: list, layer_names: dict) -> list[dict]:
    """Keepout areas of the board and of the footprints (RK-030).

    @relation(RK-030, scope=function)
    """
    keepouts = []
    for zone in board_zones:
        if zone.is_rule_area():
            model = keepout_to_model(zone, layer_names)
            if model is not None:
                keepouts.append(model)
    for footprint in footprints:
        # Keepout areas in footprints, for example under antennas (RK-030).
        for item in getattr(footprint.definition, "items", ()):
            is_rule_area = getattr(item, "is_rule_area", None)
            if callable(is_rule_area) and is_rule_area():
                model = keepout_to_model(item, layer_names)
                if model is not None:
                    keepouts.append(model)
    return keepouts


def _zone_models(board_zones: list, layer_names: dict) -> list[dict]:
    """Copper zones with a net and their fills (RK-034).

    @relation(RK-034, scope=function)
    """
    zone_models = []
    for zone in board_zones:
        net = zone.net
        if zone.is_rule_area() or net is None or not net.name:
            continue
        fills = []
        for layer, polygons in zone.filled_polygons.items():
            if layer not in layer_names:
                continue
            models = [m for m in (polygon_to_model(p) for p in polygons) if m is not None]
            if models:
                fills.append({"layer": layer_names[layer], "polygons": models})
        zone_models.append(
            {
                "id": zone.id.value,
                "net": net.name,
                "name": zone.name,
                "fills": fills,
                "locked": _locked(zone),
                # What KiCad leads the zone around foreign copper with at the
                # next fill (RK-034).
                "clearance": _length(zone, "clearance"),
                "min_width": _length(zone, "min_thickness"),
                "pad_connection": zone_connection(getattr(zone, "connection", None)),
            }
        )
    return zone_models


def _graphic_models(board: Any, layer_names: dict) -> tuple[list[dict], list[dict]]:
    """Graphics on copper layers including texts, and the outline of the board."""
    from kipy.board_types import BoardLayer

    graphic_models = []
    outline: list[dict] = []
    for shape in board.get_shapes():
        if shape.layer in layer_names:
            # Graphics without a net too: new tracks have to avoid them.
            model = graphic_to_model(shape, layer_names[shape.layer])
            if model is not None:
                graphic_models.append(model)
        elif shape.layer == BoardLayer.BL_Edge_Cuts:
            # Board edge and cutouts: only the outline counts.
            model = graphic_to_model(shape, "Edge.Cuts")
            if model is not None:
                outline.extend({"points": stroke["points"], "width": 0} for stroke in model["strokes"])

    graphic_models.extend(text_models(board, layer_names))
    return graphic_models, outline


def _layer_models(board: Any, layers: list[tuple[int, str]], net_models: list[dict]) -> list[dict]:
    """The copper layers with their heights in the stackup."""
    heights = layer_heights(board, layers)
    if not heights:
        # Without a stackup the length lacks the height of the vias: nets with
        # a length constraint then stay in place when shoving (RTE-031).
        for net in net_models:
            if "length" in net.get("spec", {}):
                net["spec"]["fixed"] = True
    layer_models = []
    for _, name in layers:
        model = {"name": name}
        if name in heights:
            model["top"], model["bottom"] = heights[name]
        layer_models.append(model)
    return layer_models


def read_board(board: Any) -> dict:
    """Reads everything the core needs from the board.

    @relation(RK-030, RK-034, scope=function)
    """
    layers = copper_layers(board)
    layer_names = dict(layers)
    footprints = list(board.get_footprints())
    components, references, footprint_clearance = _component_models(footprints)
    net_models, class_models, project = _net_models(board)
    pad_models = _pad_models(board, layers, references, footprint_clearance)
    track_models = _track_models(board, layer_names)
    via_models = _via_models(board, layers, layer_names)
    board_zones = list(board.get_zones())
    keepouts = _keepout_models(board_zones, footprints, layer_names)
    zone_models = _zone_models(board_zones, layer_names)
    graphic_models, outline = _graphic_models(board, layer_names)

    custom = read_custom_rules(board)
    apply_custom_rules(class_models, custom, [name for _, name in layers])
    apply_length_rules(net_models, custom)

    layer_models = _layer_models(board, layers, net_models)

    return {
        "layers": layer_models,
        "rules": rules_from_project(project),
        # Custom rules for the track width that the plugin cannot evaluate.
        "skipped_rules": custom.skipped,
        # Custom rules for length and length matching that it cannot evaluate.
        "skipped_length_rules": custom.skipped_lengths,
        "classes": list(class_models.values()),
        "outline": outline,
        "nets": net_models,
        "components": components,
        "pads": pad_models,
        "tracks": track_models,
        "vias": via_models,
        "zones": zone_models,
        "graphics": graphic_models,
        "keepouts": keepouts,
    }


def summarize(nets: Iterable[dict]) -> dict[str, int]:
    """Counts the nets per routing state."""
    counts = {"single": 0, "unrouted": 0, "partial": 0, "routed": 0}
    for net in nets:
        counts[net["state"]] += 1
    return counts
