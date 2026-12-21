//! Data model of the board as the plugin passes it to the core.
//!
//! Lengths are nanometres, points pairs `[x, y]`, layers are addressed by
//! their name (`F.Cu`, `In1.Cu`, ...). The core skips fields it does not
//! know. New constraints can thus be added without the interface changing
//! (ARCH-009, ARCH-010, ARCH-011).
//!
//! @relation(ARCH-009, ARCH-010, ARCH-011, scope=file)

use crate::geom::Pt;
use serde::{Deserialize, Serialize};

/// Version of the data model and of the protocol.
pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Board {
    /// Copper layers in the order of the stackup, top first.
    pub layers: Vec<Layer>,
    /// Constraints of the board for routing (RTE-005).
    ///
    /// @relation(RTE-005, scope=function)
    #[serde(default)]
    pub rules: Rules,
    /// Net classes with their constraints.
    #[serde(default)]
    pub classes: Vec<NetClass>,
    /// Board edge and cutouts as polylines without width.
    #[serde(default)]
    pub outline: Vec<Stroke>,
    #[serde(default)]
    pub nets: Vec<Net>,
    #[serde(default)]
    pub components: Vec<Component>,
    #[serde(default)]
    pub pads: Vec<Pad>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub vias: Vec<Via>,
    #[serde(default)]
    pub zones: Vec<Zone>,
    /// Graphics on copper layers that belong to a net.
    #[serde(default)]
    pub graphics: Vec<Graphic>,
    /// Keepout areas of the board and of the footprints (RK-030).
    ///
    /// @relation(RK-030, scope=function)
    #[serde(default)]
    pub keepouts: Vec<Keepout>,
}

/// A keepout area: on its layers tracks, vias or both are forbidden.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Keepout {
    pub id: String,
    /// Layers of the keepout area. The core skips layers that are not copper
    /// layers.
    pub layers: Vec<String>,
    pub polygons: Vec<PolygonData>,
    #[serde(default)]
    pub tracks: bool,
    #[serde(default)]
    pub vias: bool,
}

/// Smallest clearances and dimensions of the board in nanometres.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub min_clearance: i64,
    pub min_copper_edge_clearance: i64,
    pub min_hole_to_hole: i64,
    pub min_hole_clearance: i64,
    pub min_track_width: i64,
    pub min_via_diameter: i64,
    /// The board allows vias that do not connect all layers (RK-020).
    ///
    /// @relation(RK-020, scope=function)
    pub allow_blind_buried_vias: bool,
    /// The board allows microvias between adjacent layers (RK-020).
    ///
    /// @relation(RK-020, scope=function)
    pub allow_microvias: bool,
    pub min_microvia_diameter: i64,
}

impl Default for Rules {
    /// The defaults of KiCad for new boards.
    fn default() -> Self {
        Rules {
            min_clearance: 0,
            min_copper_edge_clearance: 500_000,
            min_hole_to_hole: 250_000,
            min_hole_clearance: 250_000,
            min_track_width: 0,
            min_via_diameter: 0,
            allow_blind_buried_vias: false,
            allow_microvias: false,
            min_microvia_diameter: 0,
        }
    }
}

/// Constraints of a net class. If a value is missing, that of the class
/// `Default` applies and otherwise a fixed default of the core.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NetClass {
    pub name: String,
    #[serde(default)]
    pub clearance: Option<i64>,
    #[serde(default)]
    pub track_width: Option<i64>,
    /// Width of the track on single layers, by the name of the layer
    /// (RK-040). On the other layers `track_width` applies.
    ///
    /// @relation(RK-040, scope=function)
    #[serde(default)]
    pub layer_widths: std::collections::BTreeMap<String, i64>,
    #[serde(default)]
    pub via_diameter: Option<i64>,
    #[serde(default)]
    pub via_drill: Option<i64>,
    /// Dimensions of a microvia (RK-020).
    ///
    /// @relation(RK-020, scope=function)
    #[serde(default)]
    pub microvia_diameter: Option<i64>,
    #[serde(default)]
    pub microvia_drill: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Layer {
    pub name: String,
    /// Distance of the top side and the bottom side of the copper from the
    /// top side of the board in nanometres. From it follows the height of a
    /// via for the track length (RTE-031). If the values are missing, a via
    /// does not count towards the length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Net {
    pub name: String,
    /// Name of the net class.
    #[serde(default)]
    pub class: Option<String>,
    /// Additional constraints for this net (ARCH-010).
    ///
    /// @relation(ARCH-010, scope=function)
    #[serde(default)]
    pub spec: NetSpec,
}

/// Constraints per net.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NetSpec {
    /// Name of the second net of a pair.
    #[serde(default)]
    pub pair: Option<String>,
    /// Length constraint in nanometres.
    #[serde(default)]
    pub length: Option<LengthSpec>,
    /// Order of the connections, as IDs of pads.
    #[serde(default)]
    pub order: Vec<String>,
    /// The net stays in place when shoving, for example because it has to be
    /// as long as other nets (RTE-031).
    #[serde(default)]
    pub fixed: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LengthSpec {
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub max: Option<i64>,
}

/// A component with role and reference target (ARCH-011). Both may be empty.
///
/// @relation(ARCH-011, scope=function)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Component {
    /// Reference designator, for example `U3`.
    pub reference: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
}

/// A polygon: outline and holes as closed polylines.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PolygonData {
    pub outline: Vec<Pt>,
    #[serde(default)]
    pub holes: Vec<Vec<Pt>>,
}

/// Copper on one layer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LayerShape {
    pub layer: String,
    pub polygons: Vec<PolygonData>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pad {
    pub id: String,
    /// Empty if the pad belongs to no net.
    #[serde(default)]
    pub net: String,
    /// Reference designator of the component.
    #[serde(default)]
    pub component: String,
    /// Number or name of the pin.
    #[serde(default)]
    pub number: String,
    pub position: Pt,
    /// Marked as not connected in the schematic (RTE-010).
    ///
    /// @relation(RTE-010, scope=function)
    #[serde(default)]
    pub no_connect: bool,
    /// Copper of the pad per layer.
    #[serde(default)]
    pub shapes: Vec<LayerShape>,
    /// Diameter of the drill hole in x and y, `None` without a drill hole.
    #[serde(default)]
    pub drill: Option<Pt>,
    /// Kind of connection to copper zones (RK-035). Without a value that of
    /// the zone applies.
    ///
    /// @relation(RK-035, scope=function)
    #[serde(default)]
    pub zone_connection: Option<ZoneConnection>,
    /// Clearance of the pad or of its component of its own to foreign copper.
    /// It applies to the pad instead of the clearance of its net class
    /// (RK-074).
    ///
    /// @relation(RK-074, scope=function)
    #[serde(default)]
    pub clearance: Option<i64>,
}

/// How a pad connects to a copper zone of its net (RK-035).
///
/// @relation(RK-035, scope=function)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZoneConnection {
    /// The zone keeps clear, the pad is not connected.
    None,
    /// Through thermal reliefs.
    Thermal,
    /// Solid.
    Solid,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    #[serde(default)]
    pub net: String,
    pub layer: String,
    pub start: Pt,
    pub end: Pt,
    /// Middle point of an arc. Without it the track is straight.
    #[serde(default)]
    pub mid: Option<Pt>,
    pub width: i64,
    #[serde(default)]
    pub locked: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Via {
    pub id: String,
    #[serde(default)]
    pub net: String,
    pub position: Pt,
    pub diameter: i64,
    #[serde(default)]
    pub drill: i64,
    /// First and last layer that the via connects.
    pub layers: (String, String),
    #[serde(default)]
    pub locked: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Zone {
    pub id: String,
    #[serde(default)]
    pub net: String,
    #[serde(default)]
    pub name: String,
    /// Filled copper per layer. Every polygon is an island of its own.
    #[serde(default)]
    pub fills: Vec<LayerShape>,
    #[serde(default)]
    pub locked: bool,
    /// Clearance that the zone keeps to foreign copper. Without a value that
    /// of the net classes applies.
    #[serde(default)]
    pub clearance: Option<i64>,
    /// Minimum width of the fill.
    #[serde(default)]
    pub min_width: Option<i64>,
    /// Kind of connection for pads that name none of their own (RK-035).
    ///
    /// @relation(RK-035, scope=function)
    #[serde(default)]
    pub pad_connection: Option<ZoneConnection>,
}

/// A polyline with a width.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Stroke {
    pub points: Vec<Pt>,
    pub width: i64,
}

/// Graphics on a copper layer: lines, arcs, circles, rectangles, polygons.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Graphic {
    pub id: String,
    #[serde(default)]
    pub net: String,
    pub layer: String,
    /// Filled areas.
    #[serde(default)]
    pub polygons: Vec<PolygonData>,
    /// Lines and outlines.
    #[serde(default)]
    pub strokes: Vec<Stroke>,
    #[serde(default)]
    pub locked: bool,
}
