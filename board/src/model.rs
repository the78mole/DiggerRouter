//! Data model of the board as the plugin passes it to the core.
//!
//! Lengths are nanometres, points pairs `[x, y]`, layers are addressed by
//! their name (`F.Cu`, `In1.Cu`, ...). Reading skips fields it does not
//! know. New constraints can thus be added without the interface changing
//! (ARCH-009, ARCH-010, ARCH-011).
//!
//! The model is plain data: every field is public, and every type reads from
//! and writes to JSON through serde. [`Board::from_json`] and
//! [`Board::to_json`] do both without the caller needing serde (ARCH-021).
//!
//! @relation(ARCH-009, ARCH-010, ARCH-011, ARCH-021, scope=file)

use crate::geom::Pt;
use serde::{Deserialize, Serialize};

/// Version of the data model and of the protocol between plugin and core.
/// It rises when a board written for the previous version would no longer be
/// read the same way. New optional fields do not raise it (ARCH-022).
///
/// @relation(ARCH-022, scope=function)
pub const SCHEMA: u32 = 1;

/// A board: stackup, design rules, nets, components and all copper.
///
/// In JSON only `layers` is required, every list may be missing.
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
    /// The nets with their net class and their constraints. A net that only appears at a pad or at copper need not be listed.
    #[serde(default)]
    pub nets: Vec<Net>,
    /// The components with their role and reference target (ARCH-011).
    #[serde(default)]
    pub components: Vec<Component>,
    /// The pads of all footprints.
    #[serde(default)]
    pub pads: Vec<Pad>,
    /// The tracks, straight ones and arcs.
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// The vias.
    #[serde(default)]
    pub vias: Vec<Via>,
    /// The copper zones with their fill.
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

impl Board {
    /// Reads a board from JSON. Unknown fields are skipped, missing lists are
    /// empty. The error names the place in the text that does not fit.
    pub fn from_json(text: &str) -> Result<Board, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// Writes the board as JSON on one line. [`Board::from_json`] reads it
    /// back unchanged.
    pub fn to_json(&self) -> String {
        // The model holds only numbers, texts and lists of them: writing
        // cannot fail.
        serde_json::to_string(self).expect("a board is always valid JSON")
    }
}

/// A keepout area: on its layers tracks, vias or both are forbidden.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Keepout {
    /// The ID of the keepout area in KiCad.
    pub id: String,
    /// Layers of the keepout area. The core skips layers that are not copper
    /// layers.
    pub layers: Vec<String>,
    /// The area. The keepout applies inside these polygons.
    pub polygons: Vec<PolygonData>,
    /// Tracks are forbidden in the area.
    #[serde(default)]
    pub tracks: bool,
    /// Vias are forbidden in the area.
    #[serde(default)]
    pub vias: bool,
}

/// Smallest clearances and dimensions of the board in nanometres.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// Smallest clearance between copper of different nets.
    pub min_clearance: i64,
    /// Smallest clearance between copper and the board edge.
    pub min_copper_edge_clearance: i64,
    /// Smallest distance between two drill holes.
    pub min_hole_to_hole: i64,
    /// Smallest clearance between a drill hole and foreign copper.
    pub min_hole_clearance: i64,
    /// Smallest width of a track.
    pub min_track_width: i64,
    /// Smallest diameter of a via.
    pub min_via_diameter: i64,
    /// The board allows vias that do not connect all layers (RK-020).
    ///
    /// @relation(RK-020, scope=function)
    pub allow_blind_buried_vias: bool,
    /// The board allows microvias between adjacent layers (RK-020).
    ///
    /// @relation(RK-020, scope=function)
    pub allow_microvias: bool,
    /// Smallest diameter of a microvia.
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
    /// Name of the net class. `Default` is the class of all nets without one.
    pub name: String,
    /// Clearance to copper of other nets.
    #[serde(default)]
    pub clearance: Option<i64>,
    /// Width of a track.
    #[serde(default)]
    pub track_width: Option<i64>,
    /// Width of the track on single layers, by the name of the layer
    /// (RK-040). On the other layers `track_width` applies.
    ///
    /// @relation(RK-040, scope=function)
    #[serde(default)]
    pub layer_widths: std::collections::BTreeMap<String, i64>,
    /// Diameter of a via.
    #[serde(default)]
    pub via_diameter: Option<i64>,
    /// Diameter of the drill hole of a via.
    #[serde(default)]
    pub via_drill: Option<i64>,
    /// Dimensions of a microvia (RK-020).
    ///
    /// @relation(RK-020, scope=function)
    #[serde(default)]
    pub microvia_diameter: Option<i64>,
    /// Diameter of the drill hole of a microvia.
    #[serde(default)]
    pub microvia_drill: Option<i64>,
}

/// A copper layer of the stackup.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Layer {
    /// Name of the layer as in KiCad: `F.Cu`, `In1.Cu`, ..., `B.Cu`.
    pub name: String,
    /// Distance of the top side and the bottom side of the copper from the
    /// top side of the board in nanometres. From it follows the height of a
    /// via for the track length (RTE-031). If the values are missing, a via
    /// does not count towards the length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<i64>,
    /// See `top`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<i64>,
}

/// A net with its net class and its constraints.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Net {
    /// Name of the net.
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

/// The length a net has to keep, in nanometres. Each bound may be missing.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LengthSpec {
    /// Smallest length.
    #[serde(default)]
    pub min: Option<i64>,
    /// Largest length.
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
    /// Role of the component, for example protection or decoupling.
    #[serde(default)]
    pub role: Option<String>,
    /// What the role refers to, for example the pin the capacitor decouples.
    #[serde(default)]
    pub target: Option<String>,
}

/// A polygon: outline and holes as closed polylines.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PolygonData {
    /// The outer boundary. The polyline closes by itself: the last point need not repeat the first.
    pub outline: Vec<Pt>,
    /// Cutouts inside the outline, each a closed polyline.
    #[serde(default)]
    pub holes: Vec<Vec<Pt>>,
}

/// Copper on one layer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LayerShape {
    /// Name of the copper layer.
    pub layer: String,
    /// The copper on this layer.
    pub polygons: Vec<PolygonData>,
}

/// A pad of a footprint.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pad {
    /// The ID of the pad in KiCad.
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
    /// Position of the pad as KiCad names it.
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

/// A track: a straight segment or an arc with round ends.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Track {
    /// The ID of the track in KiCad.
    pub id: String,
    /// Name of the net, empty without a net.
    #[serde(default)]
    pub net: String,
    /// Name of the copper layer.
    pub layer: String,
    /// Start of the centre line.
    pub start: Pt,
    /// End of the centre line.
    pub end: Pt,
    /// Middle point of an arc. Without it the track is straight.
    #[serde(default)]
    pub mid: Option<Pt>,
    /// Width of the track.
    pub width: i64,
    /// Locked in KiCad.
    #[serde(default)]
    pub locked: bool,
}

/// A via.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Via {
    /// The ID of the via in KiCad.
    pub id: String,
    /// Name of the net, empty without a net.
    #[serde(default)]
    pub net: String,
    /// Centre of the via.
    pub position: Pt,
    /// Diameter of the copper.
    pub diameter: i64,
    /// Diameter of the drill hole.
    #[serde(default)]
    pub drill: i64,
    /// First and last layer that the via connects.
    pub layers: (String, String),
    /// Locked in KiCad.
    #[serde(default)]
    pub locked: bool,
}

/// A copper zone with its fill as KiCad computed it last.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Zone {
    /// The ID of the zone in KiCad.
    pub id: String,
    /// Name of the net, empty without a net.
    #[serde(default)]
    pub net: String,
    /// The name the user gave the zone, often empty.
    #[serde(default)]
    pub name: String,
    /// Filled copper per layer. Every polygon is an island of its own.
    #[serde(default)]
    pub fills: Vec<LayerShape>,
    /// Locked in KiCad.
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
    /// The points of the centre line.
    pub points: Vec<Pt>,
    /// Width of the line. 0 for a line without width such as the board edge.
    pub width: i64,
}

/// Graphics on a copper layer: lines, arcs, circles, rectangles, polygons.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Graphic {
    /// The ID of the graphic in KiCad.
    pub id: String,
    /// Name of the net, empty without a net.
    #[serde(default)]
    pub net: String,
    /// Name of the copper layer.
    pub layer: String,
    /// Filled areas.
    #[serde(default)]
    pub polygons: Vec<PolygonData>,
    /// Lines and outlines.
    #[serde(default)]
    pub strokes: Vec<Stroke>,
    /// Locked in KiCad.
    #[serde(default)]
    pub locked: bool,
}
