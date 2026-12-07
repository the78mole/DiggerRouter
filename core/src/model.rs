//! Datenmodell der Platine, wie es das Plugin an den Kern übergibt.
//!
//! Längen sind Nanometer, Punkte Paare `[x, y]`, Lagen werden über ihren
//! Namen angesprochen (`F.Cu`, `In1.Cu`, ...). Felder, die der Kern nicht
//! kennt, überliest er. Neue Vorgaben lassen sich so ergänzen, ohne dass sich
//! die Schnittstelle ändert (ARCH-009, ARCH-010, ARCH-011).
//!
//! @relation(ARCH-009, ARCH-010, ARCH-011, scope=file)

use crate::geom::Pt;
use serde::{Deserialize, Serialize};

/// Version des Datenmodells und des Protokolls.
pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Board {
    /// Kupferlagen in der Reihenfolge des Lagenaufbaus, oben zuerst.
    pub layers: Vec<Layer>,
    /// Vorgaben der Platine für das Routen (RTE-005).
    ///
    /// @relation(RTE-005, scope=function)
    #[serde(default)]
    pub rules: Rules,
    /// Netzklassen mit ihren Vorgaben.
    #[serde(default)]
    pub classes: Vec<NetClass>,
    /// Platinenrand und Ausschnitte als Linienzüge ohne Breite.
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
    /// Grafik auf Kupferlagen, die zu einem Netz gehört.
    #[serde(default)]
    pub graphics: Vec<Graphic>,
    /// Sperrflächen der Platine und der Footprints (RK-030).
    ///
    /// @relation(RK-030, scope=function)
    #[serde(default)]
    pub keepouts: Vec<Keepout>,
}

/// Eine Sperrfläche: Auf ihren Lagen sind Leiterbahnen, Vias oder beides
/// verboten.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Keepout {
    pub id: String,
    /// Lagen der Sperrfläche. Lagen, die keine Kupferlagen sind, überliest
    /// der Kern.
    pub layers: Vec<String>,
    pub polygons: Vec<PolygonData>,
    #[serde(default)]
    pub tracks: bool,
    #[serde(default)]
    pub vias: bool,
}

/// Kleinste Abstände und Maße der Platine in Nanometern.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub min_clearance: i64,
    pub min_copper_edge_clearance: i64,
    pub min_hole_to_hole: i64,
    pub min_hole_clearance: i64,
    pub min_track_width: i64,
    pub min_via_diameter: i64,
    /// Die Platine erlaubt Vias, die nicht alle Lagen verbinden (RK-020).
    ///
    /// @relation(RK-020, scope=function)
    pub allow_blind_buried_vias: bool,
    /// Die Platine erlaubt Microvias zwischen benachbarten Lagen (RK-020).
    ///
    /// @relation(RK-020, scope=function)
    pub allow_microvias: bool,
    pub min_microvia_diameter: i64,
}

impl Default for Rules {
    /// Die Vorgaben von KiCad für neue Platinen.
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

/// Vorgaben einer Netzklasse. Fehlt ein Wert, gilt der der Klasse `Default`
/// und sonst eine feste Vorgabe des Kerns.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NetClass {
    pub name: String,
    #[serde(default)]
    pub clearance: Option<i64>,
    #[serde(default)]
    pub track_width: Option<i64>,
    /// Breite der Leiterbahn auf einzelnen Lagen, nach dem Namen der Lage
    /// (RK-040). Auf den anderen Lagen gilt `track_width`.
    ///
    /// @relation(RK-040, scope=function)
    #[serde(default)]
    pub layer_widths: std::collections::BTreeMap<String, i64>,
    #[serde(default)]
    pub via_diameter: Option<i64>,
    #[serde(default)]
    pub via_drill: Option<i64>,
    /// Maße eines Microvias (RK-020).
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
    /// Abstand der Oberseite und der Unterseite des Kupfers von der
    /// Oberseite der Platine in Nanometern. Daraus ergibt sich die Höhe
    /// eines Vias für die Leitungslänge (RTE-031). Fehlen die Angaben,
    /// zählt ein Via nicht zur Länge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Net {
    pub name: String,
    /// Name der Netzklasse.
    #[serde(default)]
    pub class: Option<String>,
    /// Zusätzliche Vorgaben für dieses Netz (ARCH-010).
    ///
    /// @relation(ARCH-010, scope=function)
    #[serde(default)]
    pub spec: NetSpec,
}

/// Vorgaben je Netz.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NetSpec {
    /// Name des zweiten Netzes eines Paares.
    #[serde(default)]
    pub pair: Option<String>,
    /// Längenvorgabe in Nanometern.
    #[serde(default)]
    pub length: Option<LengthSpec>,
    /// Reihenfolge der Anschlüsse, als IDs von Pads.
    #[serde(default)]
    pub order: Vec<String>,
    /// Das Netz bleibt beim Schieben liegen, zum Beispiel weil es mit
    /// anderen Netzen gleich lang sein muss (RTE-031).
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

/// Ein Bauteil mit Rolle und Bezugsziel (ARCH-011). Beides darf leer sein.
///
/// @relation(ARCH-011, scope=function)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Component {
    /// Referenzbezeichner, zum Beispiel `U3`.
    pub reference: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
}

/// Ein Polygon: Umriss und Löcher als geschlossene Linienzüge.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PolygonData {
    pub outline: Vec<Pt>,
    #[serde(default)]
    pub holes: Vec<Vec<Pt>>,
}

/// Kupfer auf einer Lage.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LayerShape {
    pub layer: String,
    pub polygons: Vec<PolygonData>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pad {
    pub id: String,
    /// Leer, wenn das Pad zu keinem Netz gehört.
    #[serde(default)]
    pub net: String,
    /// Referenzbezeichner des Bauteils.
    #[serde(default)]
    pub component: String,
    /// Nummer oder Name des Pins.
    #[serde(default)]
    pub number: String,
    pub position: Pt,
    /// Im Schaltplan als nicht verbunden markiert (RTE-010).
    ///
    /// @relation(RTE-010, scope=function)
    #[serde(default)]
    pub no_connect: bool,
    /// Kupfer des Pads je Lage.
    #[serde(default)]
    pub shapes: Vec<LayerShape>,
    /// Durchmesser der Bohrung in x und y, `None` ohne Bohrung.
    #[serde(default)]
    pub drill: Option<Pt>,
    /// Anschlussart an Kupferflächen (RK-035). Ohne Angabe gilt die der
    /// Fläche.
    ///
    /// @relation(RK-035, scope=function)
    #[serde(default)]
    pub zone_connection: Option<ZoneConnection>,
    /// Eigener Abstand des Pads oder seines Bauteils zu fremdem Kupfer. Er
    /// gilt für das Pad anstelle des Abstands seiner Netzklasse (RK-074).
    ///
    /// @relation(RK-074, scope=function)
    #[serde(default)]
    pub clearance: Option<i64>,
}

/// Wie ein Pad an eine Kupferfläche seines Netzes anschließt (RK-035).
///
/// @relation(RK-035, scope=function)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZoneConnection {
    /// Die Fläche hält Abstand, das Pad ist nicht angeschlossen.
    None,
    /// Über Wärmefallen.
    Thermal,
    /// Vollflächig.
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
    /// Mittlerer Punkt eines Bogens. Ohne ihn ist die Leiterbahn gerade.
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
    /// Erste und letzte Lage, die das Via verbindet.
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
    /// Gefülltes Kupfer je Lage. Jedes Polygon ist eine eigene Insel.
    #[serde(default)]
    pub fills: Vec<LayerShape>,
    #[serde(default)]
    pub locked: bool,
    /// Abstand, den die Fläche zu fremdem Kupfer hält. Ohne Angabe gilt der
    /// der Netzklassen.
    #[serde(default)]
    pub clearance: Option<i64>,
    /// Mindestbreite der Füllung.
    #[serde(default)]
    pub min_width: Option<i64>,
    /// Anschlussart für Pads, die keine eigene nennen (RK-035).
    ///
    /// @relation(RK-035, scope=function)
    #[serde(default)]
    pub pad_connection: Option<ZoneConnection>,
}

/// Ein Linienzug mit Breite.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Stroke {
    pub points: Vec<Pt>,
    pub width: i64,
}

/// Grafik auf einer Kupferlage: Linien, Bögen, Kreise, Rechtecke, Polygone.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Graphic {
    pub id: String,
    #[serde(default)]
    pub net: String,
    pub layer: String,
    /// Gefüllte Flächen.
    #[serde(default)]
    pub polygons: Vec<PolygonData>,
    /// Linien und Umrisse.
    #[serde(default)]
    pub strokes: Vec<Stroke>,
    #[serde(default)]
    pub locked: bool,
}
