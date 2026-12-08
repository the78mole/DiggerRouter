//! Wegsuche für neue Leiterbahnen und Vias, Stufe "kein Eingriff" (RTE-001).
//!
//! Der Kern ergänzt die fehlenden Verbindungen eines Netzes und lässt alles
//! Vorhandene stehen. Er arbeitet ohne Raster (RK-001):
//!
//! - Jedes fremde Kupfer, jede Bohrung und der Platinenrand wird durch ein
//!   umschließendes Achteck beschrieben, dessen Seiten waagerecht, senkrecht
//!   oder unter 45° liegen. Um den nötigen Abstand vergrößert ergibt das die
//!   Fläche, in der die Mittellinie einer neuen Leiterbahn nicht liegen darf.
//!   Das Achteck umschließt den Kreis mit diesem Abstand, die Rechnung liegt
//!   deshalb immer auf der sicheren Seite (RK-005).
//! - Die Seiten dieser Achtecke und die Geraden durch die Anschlusspunkte
//!   bilden die Linien, auf denen eine Leiterbahn laufen kann. Ihre
//!   Schnittpunkte sind die Knoten der Suche. Eine Leiterbahn kann so genau
//!   im kleinsten Abstand an einem Hindernis entlanglaufen.
//! - A* sucht darauf den Weg mit den geringsten Kosten aus Länge, Knicken
//!   und Vias (RK-003).
//!
//! Alle Rechnungen sind ganzzahlig in Nanometern.
//!
//! Ein Lauf besteht aus Stufen (`Stage`) in den Abschnitten Vorbereitung,
//! Wegsuche, Nachbearbeitung und Prüfung (ARCH-012). Die Kosten der Suche
//! setzen sich aus Anteilen zusammen (`CostTerm`).
//!
//! @relation(RTE-001, RK-001, RK-005, RK-003, ARCH-012, scope=file)

#![allow(clippy::needless_range_loop)]

use crate::connectivity::{self, ModelError, NetCopper, Source};
use crate::geom::{flatten_arc, point_near_segment, BBox, Polygon, Pt};
use crate::model::Board;
use crate::planes::{self, Copper, Plane};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Zuschlag auf jeden Abstand, damit Rundungen in KiCad nichts verletzen.
const MARGIN: i64 = 1_000;
/// Kantenlänge der Zellen des Suchgitters für Hindernisse.
const CELL: i64 = 1_000_000;
/// Schräge Leiterbahnen in anderen Winkeln zerfallen in Stücke dieser Länge.
const PIECE: i64 = 150_000;
/// Jedes wievielte Stück einer neuen schrägen Leiterbahn der Suche Linien gibt.
const LINE_EVERY: usize = 7;
/// Größte Abweichung zwischen einem Bogen und seinen Sehnen.
const ARC_ERROR_NM: f64 = 1_000.0;

/// Vorgaben, wenn weder die Netzklasse noch `Default` einen Wert nennt.
const DEFAULT_CLEARANCE: i64 = 200_000;
const DEFAULT_TRACK_WIDTH: i64 = 200_000;
const DEFAULT_VIA_DIAMETER: i64 = 600_000;
const DEFAULT_VIA_DRILL: i64 = 300_000;

/// Kosten in Nanometern Leiterbahnlänge.
const BEND_45: u64 = 150_000;
const BEND_90: u64 = 600_000;
const VIA_COST: u64 = 5_000_000;

/// Höchstzahl der Anschlusspunkte je Suche, die nächsten gewinnen.
const MAX_ANCHORS: usize = 96;
/// Ein SMD-Pad, dessen kurze Seite so viele Via-Durchmesser misst, gilt als
/// großflächig.
const LARGE_PAD: i64 = 3;
/// Höchstzahl untersuchter Knoten je Suche im Fenster und auf der Platine.
const BUDGET_WINDOW: usize = 250_000;
const BUDGET_BOARD: usize = 1_000_000;
/// So oft versucht der Kern dieselbe Verbindung höchstens (RK-073). Jeder
/// weitere Versuch sucht gründlicher: mit doppeltem Budget und mit Linien,
/// die doppelt so weit um ihr Hindernis herum gelten.
///
/// @relation(RK-073, scope=function)
const MAX_TRIES: u32 = 3;
/// Nach so vielen Knoten prüft die Suche, ob sie enden soll.
const STOP_CHECK: usize = 4096;
/// So weit um ein Hindernis bilden seine Linien Knoten der Suche.
const LOCAL: i64 = 2_000_000;

/// So weit muss eine Leiterbahn von einem Anschlusspunkt aus frei laufen
/// können, damit die Richtung als Austritt zählt (RK-051): in Vielfachen
/// von Breite plus Abstand.
///
/// @relation(RK-051, scope=function)
const EXIT_REACH: i64 = 3;
/// Gewicht der Länge einer Verbindung in der Reihenfolge, zu dem die Zahl
/// der freien Austritte kommt (RK-051): Ein Netz mit einem Austritt kommt
/// vor einem freien Netz, das weniger als halb so lang ist. Gemessen auf
/// einer dichten Platine: Zählen die Austritte allein vor der Länge,
/// bleibt deutlich mehr offen.
///
/// @relation(RK-051, scope=function)
const EXIT_BASE: u64 = 4;
/// Mehr freie Austritte unterscheidet die Reihenfolge nicht (RK-051).
///
/// @relation(RK-051, scope=function)
const MAX_EXITS: u32 = 8;

const NO_NET: u32 = u32::MAX;

/// So viele Kupferlagen kennt der Kern höchstens (RK-092).
const MAX_LAYERS: usize = 32;
const NO_DIR: u8 = 8;
/// Wie `NO_DIR`, aber der Punkt ist über ein Via erreicht: Von hier geht
/// kein zweites Via an derselben Stelle weiter.
const VIA_DIR: u8 = 9;

/// Die acht Richtungen, im Kreis geordnet.
const DIRS: [(i64, i64); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

// ---------------------------------------------------------------------------
// Ergebnis

#[derive(Clone, Debug, Serialize)]
pub struct NewTrack {
    pub net: String,
    pub layer: String,
    pub start: Pt,
    pub end: Pt,
    pub width: i64,
}

/// Art eines Vias (RK-020): durch alle Lagen, zwischen zwei beliebigen
/// Lagen oder als Microvia zwischen zwei benachbarten.
///
/// @relation(RK-020, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViaKind {
    #[default]
    Through,
    Blind,
    Micro,
}

/// Ein Via-Typ, den die Netzklasse erlaubt, mit seinen Maßen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ViaSpec {
    kind: ViaKind,
    diameter: i64,
    drill: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct NewVia {
    pub net: String,
    pub position: Pt,
    pub diameter: i64,
    pub drill: i64,
    pub kind: ViaKind,
    /// Erste und letzte Lage, die das Via verbindet.
    pub layers: (String, String),
}

/// Ein Endpunkt mit Bauteil und Pin (RK-072).
///
/// @relation(RK-072, scope=function)
#[derive(Clone, Debug, Serialize)]
pub struct PadRef {
    pub pad: String,
    pub component: String,
    pub pin: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OpenConnection {
    pub from: PadRef,
    pub to: PadRef,
}

#[derive(Clone, Debug, Serialize)]
pub struct NetReport {
    pub name: String,
    /// Die Platine kennt das Netz. Sonst gilt es nicht als vollständig.
    pub found: bool,
    /// Alle Endpunkte des Netzes sind verbunden.
    pub complete: bool,
    /// Mindestens eine Suche endete an ihrer Grenze, nicht mit dem Beweis,
    /// dass es keinen Weg gibt.
    pub search_limit: bool,
    /// Zahl der neuen Leiterbahnen und Vias.
    pub tracks: usize,
    pub vias: usize,
    /// Verbindungen, die offen geblieben sind (RTE-006).
    ///
    /// @relation(RTE-006, scope=function)
    pub open: Vec<OpenConnection>,
    /// Die Netzklasse ist vom Routing ausgeschlossen (RK-043): Der Kern hat
    /// das Netz nicht angefasst.
    ///
    /// @relation(RK-043, scope=function)
    pub excluded: bool,
}

/// Warum das Routing geendet hat (RK-070).
///
/// @relation(RK-070, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// Alle Verbindungen sind hergestellt.
    #[default]
    Complete,
    /// Die größte Zahl von Durchgängen ist erreicht, oder jede offene
    /// Verbindung ist so oft versucht, wie der Kern es zulässt (RK-073).
    ///
    /// @relation(RK-073, scope=function)
    Passes,
    /// Mehrere Durchgänge in Folge haben nichts verbessert.
    Stagnation,
    /// Das Zeitlimit ist abgelaufen.
    TimeLimit,
    /// Der Nutzer hat abgebrochen (RTE-041).
    ///
    /// @relation(RTE-041, scope=function)
    Cancelled,
}

/// Einstellungen eines Laufs.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Größte Zahl von Durchgängen.
    pub max_passes: u32,
    /// Nach so vielen Durchgängen in Folge ohne neue Verbindung endet der Lauf.
    pub stagnation_passes: u32,
    /// Zeitlimit in Millisekunden, ohne Angabe keines.
    pub time_limit_ms: Option<u64>,
    /// Vorgaben je Lage (RTE-020 bis RTE-023). Eine Lage ohne Eintrag ist
    /// normal nutzbar und hat keine Vorzugsrichtung.
    ///
    /// @relation(RTE-020, RTE-021, RTE-022, RTE-023, scope=function)
    pub layers: Vec<LayerOption>,
    pub vias: ViaOptions,
    /// Winkel der Leiterbahnen (RK-002), mit Ausnahmen je Netzklasse und je
    /// Netz. Das Netz geht vor der Netzklasse.
    ///
    /// @relation(RK-002, scope=function)
    pub angles: Angles,
    pub class_angles: BTreeMap<String, Angles>,
    pub net_angles: BTreeMap<String, Angles>,
    /// Netzklassen, deren Netze der Kern nicht routet (RK-043).
    ///
    /// @relation(RK-043, scope=function)
    pub exclude_classes: Vec<String>,
    /// Netzklassen mit Vorrang: Ihre Netze routet der Kern zuerst (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub priority_classes: Vec<String>,
    /// Was es kostet, ein Stück Kupfer eines Netzes mit Vorrang aufzulösen,
    /// als Länge einer Leiterbahn in Nanometern (RK-042). Wie bei den
    /// anderen Netzen wächst der Wert von Durchgang zu Durchgang.
    ///
    /// @relation(RK-042, scope=function)
    pub priority_rip_cost: u64,
    /// Leiterbahnen durch Kupferflächen fremder Netze (RK-033).
    ///
    /// @relation(RK-033, scope=function)
    pub zones: ZoneOptions,
    /// Netzklassen, deren Leiterbahnen der Kern nicht strafft (RK-056).
    ///
    /// @relation(RK-056, scope=function)
    pub loose_classes: Vec<String>,
    /// Netzklassen, deren Netze der Kern auch dort mit Leiterbahnen
    /// verbindet, wo eine Kupferfläche sie schon verbindet (RK-036).
    ///
    /// @relation(RK-036, scope=function)
    pub loop_classes: Vec<String>,
    /// Größte Zahl der Durchgänge der Nachoptimierung (RK-057), 0 für keine.
    ///
    /// @relation(RK-057, scope=function)
    pub optimize_passes: u32,
    /// Eingriffstiefe (RTE-030).
    ///
    /// @relation(RTE-030, scope=function)
    pub level: Level,
    /// Wie lang die Kette beim Schieben werden darf (RK-054): Kupfer, das
    /// weichen muss, darf so oft weiteres verdrängen.
    ///
    /// @relation(RK-054, scope=function)
    pub shove_depth: u32,
    /// Netzklassen, deren Kupfer der Kern nicht verschiebt (RK-055).
    ///
    /// @relation(RK-055, scope=function)
    pub fixed_classes: Vec<String>,
    /// Auch gesperrte Leiterbahnen und Vias dürfen weichen (RTE-035).
    ///
    /// @relation(RTE-035, scope=function)
    pub shove_locked: bool,
    /// So oft wiederholt der Kern das Routing höchstens mit einer
    /// Ausweichstrategie, wenn Verbindungen offen bleiben (RK-059). 0 für
    /// keine Wiederholung.
    ///
    /// @relation(RK-059, scope=function)
    pub fallback_runs: u32,
}

/// Was der Kern mit vorhandenem Kupfer anderer Netze tun darf (RTE-030).
///
/// @relation(RTE-030, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Kein Eingriff: Vorhandenes bleibt, wie es ist.
    #[default]
    None,
    /// Schieben: Fremdes Kupfer darf ausweichen, bleibt aber verbunden
    /// und regelkonform (RTE-031).
    ///
    /// @relation(RTE-031, scope=function)
    Shove,
    /// Auflösen: Fremdes Kupfer darf zusätzlich ganz weichen. Der Kern
    /// routet die betroffenen Netze danach neu (RTE-032, RTE-034).
    ///
    /// @relation(RTE-032, RTE-034, scope=function)
    Dissolve,
}

/// Was eine Leiterbahn in der Kupferfläche eines fremden Netzes kostet
/// (RK-033). Die Angabe an der Fläche geht vor der am Netz, die am Netz vor
/// der Vorgabe.
///
/// @relation(RK-033, scope=function)
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ZoneOptions {
    /// Vorgabe für alle Flächen.
    pub cost: ZoneCost,
    /// Je Netz der Fläche.
    pub nets: BTreeMap<String, ZoneCost>,
    /// Je Fläche, nach ihrer ID.
    pub areas: BTreeMap<String, ZoneCost>,
}

impl Default for ZoneOptions {
    fn default() -> ZoneOptions {
        ZoneOptions {
            cost: ZoneCost::Factor(1.0),
            nets: BTreeMap::new(),
            areas: BTreeMap::new(),
        }
    }
}

/// Ein Kostenfaktor oder das Wort `"obstacle"`.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum ZoneCost {
    /// Die Länge in der Fläche zählt so viele Male. 1 heißt: wie überall.
    Factor(f64),
    /// Keine fremde Leiterbahn und kein fremdes Via in der Fläche.
    Obstacle(ObstacleWord),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObstacleWord {
    Obstacle,
}

/// Größter Kostenfaktor einer Fläche. Darüber hilft nur noch das Hindernis.
pub const MAX_ZONE_FACTOR: f64 = 100.0;

impl ZoneCost {
    /// Aufschlag auf die Länge in Hundertsteln, `None` für das Hindernis.
    fn extra(self) -> Option<u64> {
        match self {
            ZoneCost::Factor(f) if f.is_finite() => {
                Some(((f.clamp(1.0, MAX_ZONE_FACTOR) - 1.0) * 100.0).round() as u64)
            }
            ZoneCost::Factor(_) => Some(0),
            ZoneCost::Obstacle(_) => None,
        }
    }
}

/// In welchen Winkeln der Kern Leiterbahnen verlegt (RK-002).
///
/// @relation(RK-002, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Angles {
    /// In Schritten von 45°.
    #[default]
    #[serde(rename = "45")]
    Octilinear,
    /// Nur waagrecht und senkrecht.
    #[serde(rename = "90")]
    Right,
    /// In beliebigen Winkeln: Der Kern sucht in 45°-Schritten und zieht den
    /// Weg danach gerade, wo nichts im Weg ist.
    #[serde(rename = "any")]
    Any,
}

/// Wie der Kern eine Lage nutzen darf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Usage {
    #[default]
    Normal,
    /// Leiterbahnen vorrangig hier (RTE-022).
    ///
    /// @relation(RTE-022, scope=function)
    Prefer,
    /// Nur nutzen, wenn es ohne die Lage keine Verbindung gibt (RTE-021).
    ///
    /// @relation(RTE-021, scope=function)
    Avoid,
    /// Keine Leiterbahn auf dieser Lage (RTE-020).
    ///
    /// @relation(RTE-020, scope=function)
    Exclude,
}

/// Vorzugsrichtung einer Lage (RTE-023).
///
/// @relation(RTE-023, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    None,
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LayerOption {
    pub name: String,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub direction: Direction,
}

/// Einstellungen für Vias.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ViaOptions {
    /// Der Kern darf Vias setzen (RK-024).
    ///
    /// @relation(RK-024, scope=function)
    pub allowed: bool,
    /// Kosten eines durchgehenden Vias als Länge einer Leiterbahn in
    /// Nanometern (RK-022): Ein Via lohnt sich, wenn es mehr Umweg spart.
    ///
    /// @relation(RK-022, scope=function)
    pub cost: u64,
    /// Kosten der anderen Via-Typen (RK-022). Ohne Angabe das Anderthalbfache
    /// eines durchgehenden Vias: Sie sind in der Fertigung teurer. Bei
    /// gleichen Kosten gilt die Reihenfolge durchgehend, blind, Microvia
    /// (RK-020).
    ///
    /// @relation(RK-020, RK-022, scope=function)
    pub blind_cost: Option<u64>,
    pub micro_cost: Option<u64>,
    /// Ein Via darf in einem SMD-Pad des eigenen Netzes sitzen (RK-016).
    ///
    /// @relation(RK-016, scope=function)
    pub in_pad: bool,
}

impl Default for ViaOptions {
    fn default() -> ViaOptions {
        ViaOptions {
            allowed: true,
            cost: VIA_COST,
            blind_cost: None,
            micro_cost: None,
            in_pad: false,
        }
    }
}

impl Default for Options {
    fn default() -> Options {
        Options {
            max_passes: 4,
            stagnation_passes: 1,
            time_limit_ms: None,
            layers: Vec::new(),
            vias: ViaOptions::default(),
            angles: Angles::default(),
            class_angles: BTreeMap::new(),
            net_angles: BTreeMap::new(),
            exclude_classes: Vec::new(),
            priority_classes: Vec::new(),
            priority_rip_cost: PRIORITY_RIP_COST,
            zones: ZoneOptions::default(),
            loose_classes: Vec::new(),
            loop_classes: Vec::new(),
            optimize_passes: 1,
            level: Level::None,
            shove_depth: 3,
            fixed_classes: Vec::new(),
            shove_locked: false,
            fallback_runs: FALLBACKS.len() as u32,
        }
    }
}

/// Stand des Laufs, gemeldet vor jedem Netz (SIG-006).
///
/// @relation(SIG-006, scope=function)
#[derive(Clone, Debug, Serialize)]
pub struct Progress<'a> {
    /// Nummer des Laufs, ab 1. Ab dem zweiten wiederholt der Kern das
    /// Routing (RK-071, RK-059).
    ///
    /// @relation(RK-059, scope=function)
    pub attempt: u32,
    /// Nummer des Durchgangs, ab 1.
    pub pass: u32,
    /// Das Netz, das der Kern jetzt routet.
    pub net: &'a str,
    /// Stelle des Netzes in diesem Durchgang, ab 1, und ihre Zahl.
    pub index: usize,
    pub count: usize,
    /// Zahl der Netze, die schon vollständig sind, und Zahl aller Netze.
    pub complete: usize,
    pub total: usize,
    /// Der Kern routet nicht mehr, er verbessert das Ergebnis (RK-057).
    ///
    /// @relation(RK-057, scope=function)
    pub optimizing: bool,
}

/// Verbindung des Laufs nach außen: Abbruch und Meldungen zum Stand.
pub struct Control<'a> {
    /// Auf `true` gesetzt, beendet der Kern den Lauf mit dem erreichten Stand.
    pub cancel: &'a AtomicBool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RouteResult {
    pub tracks: Vec<NewTrack>,
    pub vias: Vec<NewVia>,
    pub nets: Vec<NetReport>,
    /// Zahl der begonnenen Durchgänge (RK-050).
    ///
    /// @relation(RK-050, scope=function)
    pub passes: u32,
    /// Zahl der Läufe: mehr als einer, wenn der Kern das Routing mit der
    /// Stufe "auflösen" oder mit einer Ausweichstrategie wiederholt hat
    /// (RK-059). Das Ergebnis ist das des besten Laufs.
    ///
    /// @relation(RK-059, scope=function)
    pub attempts: u32,
    pub end: End,
    /// Das Netz, an dem der Kern arbeitete, als der Lauf vorzeitig endete,
    /// wenn es unvollständig geblieben ist (RTE-042).
    ///
    /// @relation(RTE-042, scope=function)
    pub active: Option<String>,
    /// Netze fremder Kupferflächen, durch die neue Leiterbahnen oder Vias
    /// laufen. Nach dem nächsten Füllen weicht die Fläche dort aus, was
    /// ihre Verbindungen trennen kann.
    pub crossed_zones: Vec<String>,
    /// Inseln von Kupferflächen, von denen neues Kupfer Pads abtrennt
    /// (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    pub cut_zones: Vec<CutZone>,
    /// IDs der Leiterbahnen und Vias der Platine, die beim Schieben
    /// weichen mussten. Ihr Ersatz steht bei den neuen (RTE-031).
    ///
    /// @relation(RTE-031, scope=function)
    pub removed_tracks: Vec<String>,
    pub removed_vias: Vec<String>,
    /// Netze, deren Kupfer der Kern verschoben hat.
    pub shoved: Vec<String>,
    /// IDs gesperrter Leiterbahnen und Vias, die einer offenen Verbindung
    /// im Weg sind und mit Erlaubnis weichen könnten (RTE-035).
    ///
    /// @relation(RTE-035, scope=function)
    pub locked_in_way: Vec<String>,
    /// Netze, deren Kupfer der Kern aufgelöst hat (RTE-032). Er routet sie
    /// selbst neu (RTE-034): Auch die nicht gewählten stehen in `nets`.
    ///
    /// @relation(RTE-032, RTE-034, scope=function)
    pub dissolved: Vec<String>,
    /// Abstandsverletzungen, die die Platine schon vor dem Routen enthielt
    /// (RK-074). Sie sind keine Fehler dieses Laufs, und neues Kupfer hält
    /// auch zu diesen Stellen den Abstand.
    ///
    /// @relation(RK-074, scope=function)
    pub existing_violations: Vec<crate::violations::Violation>,
}

/// Eine Insel einer Kupferfläche, die nach dem nächsten Füllen zerfällt.
#[derive(Clone, Debug, Serialize)]
pub struct CutZone {
    pub net: String,
    /// Name der Fläche, sonst ihre Kennung.
    pub zone: String,
    pub layer: String,
    /// Pads, die den Anschluss an den Rest der Insel verlieren.
    pub pads: Vec<PadRef>,
}

// ---------------------------------------------------------------------------
// Achtecke

/// Koordinaten eines Punktes in den vier Richtungen: x, y, x + y, x - y.
fn coords(p: Pt) -> [i64; 4] {
    [p.x, p.y, p.x + p.y, p.x - p.y]
}

/// `d * sqrt(2)`, aufgerundet, mit einem Nanometer Reserve.
fn diagonal(d: i64) -> i64 {
    ((d as i128 * 1_414_213_563 + 999_999_999) / 1_000_000_000) as i64 + 1
}

/// Ein Achteck mit Seiten in den acht Richtungen, als Schranken für
/// x, y, x + y und x - y.
#[derive(Clone, Copy, Debug)]
struct Oct {
    lo: [i64; 4],
    hi: [i64; 4],
}

impl Oct {
    fn of_points<I: IntoIterator<Item = Pt>>(points: I) -> Option<Oct> {
        let mut result: Option<Oct> = None;
        for p in points {
            let c = coords(p);
            match &mut result {
                None => result = Some(Oct { lo: c, hi: c }),
                Some(oct) => {
                    for i in 0..4 {
                        oct.lo[i] = oct.lo[i].min(c[i]);
                        oct.hi[i] = oct.hi[i].max(c[i]);
                    }
                }
            }
        }
        result
    }

    /// Umschließt alle Punkte, die höchstens `r` von der Strecke entfernt sind.
    fn capsule(a: Pt, b: Pt, r: i64) -> Oct {
        Oct::of_points([a, b])
            .expect("zwei Punkte")
            .inflated(r.max(0))
    }

    /// Um `d` nach allen Seiten vergrößert. Enthält jeden Punkt, der weniger
    /// als `d` vom Achteck entfernt ist.
    fn inflated(&self, d: i64) -> Oct {
        let e = diagonal(d);
        let by = [d, d, e, e];
        let mut result = *self;
        for i in 0..4 {
            result.lo[i] -= by[i];
            result.hi[i] += by[i];
        }
        result
    }

    fn bbox(&self) -> BBox {
        BBox {
            min: Pt::new(self.lo[0], self.lo[1]),
            max: Pt::new(self.hi[0], self.hi[1]),
        }
    }

    /// Liegt der Punkt im Inneren?
    fn contains(&self, c: [i64; 4]) -> bool {
        (0..4).all(|i| self.lo[i] < c[i] && c[i] < self.hi[i])
    }

    /// Läuft die Strecke durch das Innere? Sie beginnt bei `c` und ändert
    /// ihre Koordinaten in `n` Schritten um je `rate`.
    fn hit_by(&self, c: [i64; 4], rate: [i64; 4], n: i64) -> bool {
        // Offenes Intervall der Schritte im Inneren, in halben Schritten.
        let (mut from, mut to) = (i64::MIN, i64::MAX);
        for i in 0..4 {
            let r = rate[i];
            if r == 0 {
                if c[i] <= self.lo[i] || c[i] >= self.hi[i] {
                    return false;
                }
                continue;
            }
            let scale = 2 / r.abs();
            let (a, b) = if r > 0 {
                ((self.lo[i] - c[i]) * scale, (self.hi[i] - c[i]) * scale)
            } else {
                ((c[i] - self.hi[i]) * scale, (c[i] - self.lo[i]) * scale)
            };
            from = from.max(a);
            to = to.min(b);
        }
        from < to && from < 2 * n && to > 0
    }

    /// Läuft die Strecke von `a` nach `b` durch das Innere? Für Strecken in
    /// beliebigem Winkel, mit Brüchen gerechnet und damit ohne Rundung.
    fn crossed_by(&self, a: Pt, b: Pt) -> bool {
        let (ca, cb) = (coords(a), coords(b));
        // Offenes Intervall des Streckenanteils im Inneren, als Brüche.
        let (mut from, mut to) = ((0i128, 1i128), (1i128, 1i128));
        for i in 0..4 {
            let d = (cb[i] - ca[i]) as i128;
            if d == 0 {
                if ca[i] <= self.lo[i] || ca[i] >= self.hi[i] {
                    return false;
                }
                continue;
            }
            // Eintritt und Austritt als Brüche mit positivem Nenner.
            let (lo, hi) = ((self.lo[i] - ca[i]) as i128, (self.hi[i] - ca[i]) as i128);
            let (enter, leave) = if d > 0 {
                ((lo, d), (hi, d))
            } else {
                ((-hi, -d), (-lo, -d))
            };
            if enter.0 * from.1 > from.0 * enter.1 {
                from = enter;
            }
            if leave.0 * to.1 < to.0 * leave.1 {
                to = leave;
            }
        }
        from.0 * to.1 < to.0 * from.1
    }
}

// ---------------------------------------------------------------------------
// Hindernisse

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Copper,
    /// Kupfer eines SMD-Pads: Das eigene Netz setzt hier kein Via (RK-016).
    ///
    /// @relation(RK-016, scope=function)
    SmdPad,
    Edge,
    Hole,
    /// Sperrfläche (RK-030), für Leiterbahnen, Vias oder beides. Sie gilt
    /// für jedes Netz und ohne Abstand: Nichts darf in sie hineinragen.
    ///
    /// @relation(RK-030, scope=function)
    Keepout {
        tracks: bool,
        vias: bool,
    },
    /// Kupferfläche, die der Nutzer zum Hindernis erklärt hat (RK-033). Sie
    /// gilt für fremde Netze und ohne Abstand, wie eine Sperrfläche.
    ///
    /// @relation(RK-033, scope=function)
    Plane,
}

/// Insel einer fremden Kupferfläche, in der Leiterbahnen mehr kosten (RK-033).
///
/// @relation(RK-033, scope=function)
struct Costly {
    polygon: Polygon,
    layer: usize,
    net: u32,
    /// Aufschlag auf die Länge in Hundertsteln.
    extra: u64,
}

/// In diesen Abständen prüft die Suche, ob eine Strecke in einer Fläche liegt.
const ZONE_SAMPLE: i64 = 250_000;

struct Obstacle {
    oct: Oct,
    /// Lagen als Bitmaske.
    layers: u32,
    net: u32,
    /// Eigener Abstand des Pads oder seines Bauteils (RK-074), 0 ohne.
    own: i64,
    kind: Kind,
}

/// Kosten der Suche, aus den Einstellungen des Laufs.
struct Tune {
    /// Kosten eines Schritts von 1 nm je Lage und Richtung, in
    /// Zehntausendsteln. 0 sperrt die Lage für Leiterbahnen.
    rate: Vec<[u64; 8]>,
    /// Die Kosten des billigsten Via-Typs: untere Schranke für die Suche.
    via_cost: u64,
    /// Kosten je Via-Typ in der Reihenfolge von `ViaKind` (RK-022).
    ///
    /// @relation(RK-022, scope=function)
    via_costs: [u64; 3],
}

/// Spielraum, mit dem ein Leiterbahnende als ganz im Kupfer einer Fläche
/// liegend gilt.
const FIT_SLACK: i64 = 1_000;

/// Größte Kosten eines Schritts von 1 nm, in Zehntausendsteln: das
/// Tausendfache der Länge.
const MAX_RATE: u64 = 10_000_000;
/// Größte Kosten eines Vias: 1000 m Leiterbahn.
const MAX_VIA_COST: u64 = 1_000_000_000_000;
/// Aufschlag in Prozent für Lagen, die nicht bevorzugt sind, wenn es
/// bevorzugte gibt (RTE-022).
///
/// @relation(RTE-022, scope=function)
const OTHER_LAYER: u64 = 200;
/// Aufschlag für eine Lage, die zu meiden ist, sobald sie doch nötig wird.
const AVOIDED_LAYER: u64 = 400;
/// Aufschlag quer zur Vorzugsrichtung und schräg zu ihr (RTE-023).
///
/// @relation(RTE-023, scope=function)
const ACROSS: u64 = 200;
const SLANTED: u64 = 150;

/// Ein Anteil an den Kosten der Wegsuche (ARCH-012). Die Anteile wirken
/// als Faktoren in Prozent: 100 ändert nichts, mehr verteuert. Zusammen
/// kosten sie nie weniger als die Länge. Ein neuer Anteil
/// kommt in die Liste von `cost_terms`, ohne dass sich die anderen ändern.
///
/// @relation(ARCH-012, ARCH-009, scope=function)
trait CostTerm {
    /// Faktor für einen Schritt auf der Lage in Richtung `(dx, dy)`. 0
    /// sperrt die Lage für Leiterbahnen.
    fn track(&self, _layer: usize, _dir: (i64, i64)) -> u64 {
        100
    }

    /// Faktor für ein Via des Typs, in der Reihenfolge von `ViaKind`. Ein
    /// Faktor sperrt keinen Typ: Welche Typen erlaubt sind, legen die
    /// Einstellungen fest (RK-021).
    fn via(&self, _kind: usize) -> u64 {
        100
    }

    /// Flächen, in denen Leiterbahnen fremder Netze mehr kosten. So wirkt
    /// ein Anteil, der vom Ort abhängt.
    fn areas(&self) -> Vec<Costly> {
        Vec::new()
    }
}

/// Fremde Kupferflächen mit Aufschlag (RK-033).
///
/// @relation(RK-033, scope=function)
struct ForeignPlanes<'a> {
    board: &'a Board,
    planes: &'a [Plane],
    /// Netz und Abstand je Insel.
    rules: &'a [(u32, i64)],
    zones: &'a ZoneOptions,
}

impl ForeignPlanes<'_> {
    /// Was die Einstellungen für die Fläche vorgeben.
    fn cost(&self, plane: &Plane) -> ZoneCost {
        let zone = &self.board.zones[plane.zone];
        self.zones
            .areas
            .get(&zone.id)
            .or_else(|| self.zones.nets.get(&zone.net))
            .copied()
            .unwrap_or(self.zones.cost)
    }
}

impl CostTerm for ForeignPlanes<'_> {
    fn areas(&self) -> Vec<Costly> {
        self.planes
            .iter()
            .zip(self.rules)
            .filter_map(|(plane, &(net, _))| match self.cost(plane).extra() {
                Some(extra) if extra > 0 => Some(Costly {
                    polygon: plane.polygon.clone(),
                    layer: plane.layer,
                    net,
                    extra,
                }),
                _ => None,
            })
            .collect()
    }
}

/// Bevorzugte, gemiedene und gesperrte Lagen (RTE-021, RTE-022).
struct LayerUsage<'a> {
    usage: &'a [Usage],
    /// Auch die Lagen, die zu meiden sind, sind nutzbar.
    relaxed: bool,
}

impl CostTerm for LayerUsage<'_> {
    fn track(&self, layer: usize, _dir: (i64, i64)) -> u64 {
        let preferred = self.usage.contains(&Usage::Prefer);
        match self.usage[layer] {
            Usage::Exclude => 0,
            Usage::Avoid if !self.relaxed => 0,
            Usage::Avoid => AVOIDED_LAYER,
            Usage::Normal if preferred => OTHER_LAYER,
            Usage::Normal | Usage::Prefer => 100,
        }
    }
}

/// Vorzugsrichtung je Lage (RTE-023).
struct PreferredDirection<'a> {
    direction: &'a [Direction],
}

impl CostTerm for PreferredDirection<'_> {
    fn track(&self, layer: usize, (dx, dy): (i64, i64)) -> u64 {
        let across = match self.direction[layer] {
            Direction::None => 0,
            Direction::Horizontal => dy,
            Direction::Vertical => dx,
        };
        let slanted = dx != 0 && dy != 0;
        match (across != 0, slanted) {
            (false, _) => 100,
            (true, true) => SLANTED,
            (true, false) => ACROSS,
        }
    }
}

impl Tune {
    /// Die Kosten aus den Anteilen für Lagen und Vorzugsrichtung.
    /// `relaxed`: Auch die Lagen, die zu meiden sind, sind nutzbar.
    #[cfg(test)]
    fn new(
        count: usize,
        usage: &[Usage],
        direction: &[Direction],
        via_costs: [u64; 3],
        relaxed: bool,
    ) -> Tune {
        let terms: [&dyn CostTerm; 2] = [
            &LayerUsage { usage, relaxed },
            &PreferredDirection { direction },
        ];
        Tune::from_terms(count, via_costs, &terms)
    }

    /// Die Kosten aus ihren Anteilen (ARCH-012).
    ///
    /// @relation(ARCH-012, scope=function)
    fn from_terms(count: usize, via_costs: [u64; 3], terms: &[&dyn CostTerm]) -> Tune {
        let rate = (0..count)
            .map(|layer| {
                let mut rates = [0; 8];
                for (k, &dir) in DIRS.iter().enumerate() {
                    let slanted = dir.0 != 0 && dir.1 != 0;
                    let length = if slanted { 14_142 } else { 10_000 };
                    let factors = terms.iter().map(|term| term.track(layer, dir));
                    let open = factors.clone().all(|factor| factor != 0);
                    let rate = factors.fold(length, |rate: u64, factor| {
                        rate.saturating_mul(factor) / 100
                    });
                    // Gesperrt ist die Richtung nur, wenn ein Anteil sie
                    // sperrt. Sonst kostet sie mindestens ihre Länge: Darauf
                    // baut die Schätzung der Suche. Nach oben begrenzt,
                    // damit die Summe der Kosten nie überläuft.
                    rates[k] = if open {
                        rate.clamp(length, MAX_RATE)
                    } else {
                        0
                    };
                }
                rates
            })
            .collect();
        let mut kind = 0;
        let via_costs = via_costs.map(|cost| {
            let cost = terms
                .iter()
                .fold(cost, |cost, term| cost.saturating_mul(term.via(kind)) / 100);
            kind += 1;
            // Begrenzt, damit die Summe der Kosten nie überläuft.
            cost.min(MAX_VIA_COST)
        });
        Tune {
            rate,
            via_cost: via_costs.into_iter().min().unwrap_or(0),
            via_costs,
        }
    }

    /// Lagen, auf denen Leiterbahnen laufen dürfen, als Bitmaske.
    fn open(&self) -> u32 {
        self.rate
            .iter()
            .enumerate()
            .filter(|(_, rates)| rates.iter().any(|&rate| rate != 0))
            .fold(0, |mask, (layer, _)| mask | 1 << layer)
    }
}

/// Vorgaben für das Netz, das gerade geroutet wird.
#[derive(Clone, Copy)]
struct Params {
    net: u32,
    clearance: i64,
    /// Breite der Leiterbahn je Lage (RK-040).
    ///
    /// @relation(RK-040, scope=function)
    widths: [i64; MAX_LAYERS],
    via_diameter: i64,
    via_drill: i64,
    /// Die Via-Typen des Netzes in der Reihenfolge, in der der Kern sie
    /// bei gleichen Kosten bevorzugt (RK-020). Der erste ist das
    /// durchgehende Via mit `via_diameter` und `via_drill`.
    ///
    /// @relation(RK-020, scope=function)
    via_types: [Option<ViaSpec>; 3],
    angles: Angles,
    /// Der Kern strafft die Leiterbahnen des Netzes (RK-056).
    ///
    /// @relation(RK-056, scope=function)
    tighten: bool,
    /// Kupferflächen zählen für das Netz nicht als Verbindung (RK-036).
    ///
    /// @relation(RK-036, scope=function)
    plane_loops: bool,
}

impl Params {
    /// Breite der Leiterbahn auf der Lage (RK-040).
    ///
    /// @relation(RK-040, scope=function)
    fn width(&self, layer: usize) -> i64 {
        self.widths[layer.min(MAX_LAYERS - 1)]
    }

    /// Halbe Breite der Leiterbahn auf der Lage, aufgerundet.
    fn half(&self, layer: usize) -> i64 {
        let width = self.width(layer);
        width / 2 + width % 2
    }

    /// Die größte Breite auf den Lagen der Maske.
    fn widest(&self, layers: u32) -> i64 {
        (0..MAX_LAYERS)
            .filter(|&l| layers & 1 << l != 0)
            .map(|l| self.widths[l])
            .max()
            .unwrap_or(self.widths[0])
    }
}

#[derive(Default)]
struct Fx(u64);

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0c95);
    }
    fn write_i64(&mut self, v: i64) {
        self.write_u64(v as u64);
    }
    fn write_u16(&mut self, v: u16) {
        self.write_u64(v as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

struct World {
    obstacles: Vec<Obstacle>,
    grid: FxMap<(i64, i64), Vec<u32>>,
    /// Größter Abstand, um den ein Hindernis je vergrößert wird.
    reach: i64,
    /// Abstand der Netzklasse je Netz.
    clearance: Vec<i64>,
    min_clearance: i64,
    edge_clearance: i64,
    hole_clearance: i64,
    hole_to_hole: i64,
    layer_count: usize,
    bounds: Option<BBox>,
    /// Vias dürfen in SMD-Pads des eigenen Netzes sitzen (RK-016).
    ///
    /// @relation(RK-016, scope=function)
    via_in_pad: bool,
    /// Hindernisse, die der Suche keine Linien geben.
    quiet: std::collections::BTreeSet<u32>,
    /// Flächen mit Aufschlag für fremde Leiterbahnen (RK-033).
    ///
    /// @relation(RK-033, scope=function)
    costly: Vec<Costly>,
    /// Je Hindernis das Stück Kupfer, zu dem es gehört, oder `NO_UNIT`.
    unit_of: Vec<u32>,
    /// Das Stück, zu dem neue Hindernisse gehören.
    current: u32,
    /// Leiterbahnen und Vias, die sich als Ganzes herausnehmen lassen.
    units: Vec<Unit>,
    /// Die Suche geht durch verschiebbares Kupfer hindurch (RK-054).
    ///
    /// @relation(RK-054, scope=function)
    ghost: Option<Ghost>,
    /// Netze, an denen das Schieben gerade arbeitet: Ihr Kupfer bleibt.
    busy: Vec<u32>,
    /// Paare (Netz, fremdes Netz): Das erste darf das Kupfer des zweiten
    /// nicht mehr auflösen (RK-053).
    ///
    /// @relation(RK-053, scope=function)
    banned: BTreeSet<(u32, u32)>,
    /// Netze mit Vorrang: Ihr Kupfer aufzulösen kostet mehr (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    priority: BTreeSet<u32>,
    /// Netze, die beim Schieben liegen bleiben (RTE-031): auch mit dem,
    /// was der Lauf für sie neu verlegt.
    held: BTreeSet<u32>,
}

/// Kein Stück: Das Hindernis lässt sich nicht herausnehmen.
const NO_UNIT: u32 = u32::MAX;
/// Was ein Stück fremdes Kupfer kostet, durch das die Suche beim Schieben
/// geht: so viel wie dieser Umweg.
const SHOVE_COST: u64 = 3_000_000;
/// Was es im ersten Durchgang kostet, ein Stück Kupfer eines anderen Netzes
/// aufzulösen, als Länge einer Leiterbahn. Jeder Durchgang legt so viel
/// darauf (RK-052).
///
/// @relation(RK-052, scope=function)
const RIP_COST: u64 = 2_000_000;

/// Vorgabe für das Auflösen eines Stücks eines Netzes mit Vorrang (RK-042):
/// das Fünfzigfache, also erst, wenn der Umweg sehr lang würde.
///
/// @relation(RK-042, scope=function)
const PRIORITY_RIP_COST: u64 = 50 * RIP_COST;

/// Die Kosten für das Auflösen eines Stücks im genannten Durchgang.
fn rip_cost(pass: u32) -> u64 {
    RIP_COST * pass.max(1) as u64
}

/// Woher ein Stück Kupfer stammt.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// Leiterbahn der Platine, als Index.
    Track(usize),
    /// Via der Platine, als Index.
    Via(usize),
    /// Vom Kern gelegt: seine Leiterbahnen und Vias im Ergebnis, von und bis.
    New {
        tracks: (usize, usize),
        vias: (usize, usize),
    },
}

/// Eine Leiterbahn oder ein Via der Platine oder eine Verbindung, die der
/// Kern gelegt hat.
struct Unit {
    net: u32,
    origin: Origin,
    /// Seine Hindernisse, von und bis.
    obstacles: (usize, usize),
    /// Der Nutzer hat es gesperrt (RTE-035).
    ///
    /// @relation(RTE-035, scope=function)
    locked: bool,
    /// Es darf nicht verschoben werden (RK-055).
    ///
    /// @relation(RK-055, scope=function)
    fixed: bool,
    /// Herausgenommen: die Lagen seiner Hindernisse zum Zurücklegen.
    gone: Option<Vec<u32>>,
    /// Stücke, die sich Kupferflächen von ihm gemerkt haben.
    pieces: Vec<(Pt, Pt)>,
}

/// Die Suche beim Schieben.
#[derive(Clone, Copy)]
struct Ghost {
    /// Stücke ab dieser Nummer bleiben: Sie sind eben erst entstanden.
    floor: usize,
    /// Auch gesperrtes Kupfer gilt als verschiebbar.
    locked: bool,
    /// Was es kostet, ein Stück zu verdrängen, als Länge einer Leiterbahn.
    cost: u64,
    /// Dasselbe für ein Stück eines Netzes mit Vorrang (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    dear: u64,
}

impl World {
    /// Lässt sich das Stück für eine Verbindung mit `p` beiseite schieben?
    fn soft(&self, unit: u32, p: &Params) -> bool {
        let Some(ghost) = self.ghost else {
            return false;
        };
        if unit == NO_UNIT || unit as usize >= ghost.floor {
            return false;
        }
        let unit = &self.units[unit as usize];
        unit.net != p.net
            && unit.net != NO_NET
            && !unit.fixed
            && (!unit.locked || ghost.locked)
            && !self.busy.contains(&unit.net)
            && !self.banned.contains(&(p.net, unit.net))
    }

    /// Beginnt ein Stück: Was bis `end_unit` dazukommt, gehört zu ihm.
    fn begin_unit(&mut self, net: u32, origin: Origin) -> usize {
        self.units.push(Unit {
            net,
            origin,
            obstacles: (self.obstacles.len(), self.obstacles.len()),
            locked: false,
            fixed: self.held.contains(&net),
            gone: None,
            pieces: Vec::new(),
        });
        self.current = self.units.len() as u32 - 1;
        self.units.len() - 1
    }

    fn end_unit(&mut self) {
        if let Some(unit) = self.units.get_mut(self.current as usize) {
            unit.obstacles.1 = self.obstacles.len();
        }
        self.current = NO_UNIT;
    }

    /// Nimmt ein Stück heraus: Seine Hindernisse liegen auf keiner Lage mehr.
    fn take(&mut self, unit: usize) {
        let (from, to) = self.units[unit].obstacles;
        let layers = self.obstacles[from..to]
            .iter_mut()
            .map(|o| std::mem::take(&mut o.layers))
            .collect();
        self.units[unit].gone = Some(layers);
    }

    /// Legt ein herausgenommenes Stück zurück.
    fn put_back(&mut self, unit: usize) {
        let (from, to) = self.units[unit].obstacles;
        if let Some(layers) = self.units[unit].gone.take() {
            for (obstacle, layers) in self.obstacles[from..to].iter_mut().zip(layers) {
                obstacle.layers = layers;
            }
        }
    }

    /// Die verschiebbaren Stücke, die eine Leiterbahn von `a` nach `b` auf
    /// der Lage oder (ohne Lage) ein Via bei `a` verdrängte.
    fn soft_hits(
        &self,
        p: &Params,
        layer: Option<usize>,
        via_layers: u32,
        a: Pt,
        b: Pt,
        out: &mut Vec<u32>,
    ) {
        let n = (b.x - a.x).abs().max((b.y - a.y).abs());
        let (dx, dy) = ((b.x - a.x).signum(), (b.y - a.y).signum());
        let rate = [dx, dy, dx + dy, dx - dy];
        let c = coords(a);
        let straight = octilinear(a, b);
        let bbox = BBox::of_points([a, b]).expect("zwei Punkte");
        for cell in self.cells(bbox) {
            for &id in cell {
                let unit = self.unit_of[id as usize];
                if !self.soft(unit, p) || out.contains(&unit) {
                    continue;
                }
                let obstacle = &self.obstacles[id as usize];
                let hit = match layer {
                    Some(layer) => {
                        obstacle.layers & 1 << layer != 0
                            && self.track_reach(obstacle, p, layer).is_some_and(|d| {
                                let oct = obstacle.oct.inflated(d);
                                if straight {
                                    oct.hit_by(c, rate, n)
                                } else {
                                    oct.crossed_by(a, b)
                                }
                            })
                    }
                    // Ein Via trifft nur, was auf seinen Lagen liegt.
                    None => {
                        obstacle.layers & via_layers != 0
                            && self
                                .via_reach(obstacle, p)
                                .is_some_and(|d| obstacle.oct.inflated(d).contains(c))
                    }
                };
                if hit {
                    out.push(unit);
                }
            }
        }
    }

    fn add(&mut self, obstacle: Obstacle) {
        let id = self.obstacles.len() as u32;
        let wide = obstacle.oct.inflated(self.reach);
        let bbox = wide.bbox();
        self.bounds = Some(match self.bounds {
            Some(bounds) => bounds.union(bbox),
            None => bbox,
        });
        for cy in bbox.min.y.div_euclid(CELL)..=bbox.max.y.div_euclid(CELL) {
            for cx in bbox.min.x.div_euclid(CELL)..=bbox.max.x.div_euclid(CELL) {
                // Zellen, die das Achteck nur mit ihrer Hülle streifen, bleiben leer.
                let (x0, y0) = (cx * CELL, cy * CELL);
                let (x1, y1) = (x0 + CELL, y0 + CELL);
                if x1 + y1 < wide.lo[2]
                    || x0 + y0 > wide.hi[2]
                    || x1 - y0 < wide.lo[3]
                    || x0 - y1 > wide.hi[3]
                {
                    continue;
                }
                self.grid.entry((cx, cy)).or_default().push(id);
            }
        }
        self.obstacles.push(obstacle);
        self.unit_of.push(self.current);
    }

    /// Wie `add`, aber ohne eigene Linien für die Suche. Eine schräge
    /// Leiterbahn zerfällt in viele kurze Stücke. Bildete jedes davon Linien,
    /// wüchse die Suche um ein Vielfaches, ohne bessere Wege zu finden.
    fn add_quiet(&mut self, obstacle: Obstacle) {
        self.quiet.insert(self.obstacles.len() as u32);
        self.add(obstacle);
    }

    /// Nimmt alle Hindernisse ab der Nummer `len` wieder heraus.
    fn truncate(&mut self, len: usize) {
        for ids in self.grid.values_mut() {
            while ids.last().is_some_and(|&id| id as usize >= len) {
                ids.pop();
            }
        }
        self.obstacles.truncate(len);
        self.unit_of.truncate(len);
        while self.units.last().is_some_and(|unit| {
            matches!(unit.origin, Origin::New { .. }) && unit.obstacles.0 >= len
        }) {
            self.units.pop();
        }
        self.quiet.retain(|&id| (id as usize) < len);
    }

    fn clearance_to(&self, obstacle: &Obstacle, p: &Params) -> i64 {
        let other = if obstacle.net == NO_NET {
            0
        } else {
            self.clearance[obstacle.net as usize]
        };
        // Der eigene Abstand eines Pads gilt in KiCad statt dem der
        // Netzklassen. Der größte der drei ist für beide Fälle genug.
        p.clearance
            .max(other)
            .max(obstacle.own)
            .max(self.min_clearance)
            + MARGIN
    }

    /// Abstand, den die Mittellinie einer Leiterbahn vom Hindernis halten muss.
    fn track_reach(&self, obstacle: &Obstacle, p: &Params, layer: usize) -> Option<i64> {
        let half = p.half(layer);
        match obstacle.kind {
            Kind::Copper | Kind::SmdPad => {
                (obstacle.net != p.net).then(|| self.clearance_to(obstacle, p) + half)
            }
            Kind::Edge => Some(self.edge_clearance + MARGIN + half),
            Kind::Hole => (obstacle.net != p.net).then(|| self.hole_clearance + MARGIN + half),
            Kind::Keepout { tracks, .. } => tracks.then_some(MARGIN + half),
            Kind::Plane => (obstacle.net != p.net).then_some(MARGIN + half),
        }
    }

    /// Abstand, den die Mitte eines Vias vom Hindernis halten muss.
    ///
    /// @relation(RK-023, scope=function)
    fn via_reach(&self, obstacle: &Obstacle, p: &Params) -> Option<i64> {
        let half = p.via_diameter / 2 + p.via_diameter % 2;
        match obstacle.kind {
            Kind::Copper => (obstacle.net != p.net).then(|| self.clearance_to(obstacle, p) + half),
            Kind::SmdPad if obstacle.net == p.net => (!self.via_in_pad).then_some(half),
            Kind::SmdPad => Some(self.clearance_to(obstacle, p) + half),
            Kind::Edge => Some(self.edge_clearance + MARGIN + half),
            Kind::Hole => {
                // Bohrung zu Bohrung gilt auch im eigenen Netz (RK-023).
                let holes = self.hole_to_hole + MARGIN + p.via_drill / 2 + p.via_drill % 2;
                Some(if obstacle.net == p.net {
                    holes
                } else {
                    holes.max(self.hole_clearance + MARGIN + half)
                })
            }
            Kind::Keepout { vias, .. } => vias.then_some(MARGIN + half),
            Kind::Plane => (obstacle.net != p.net).then_some(MARGIN + half),
        }
    }

    fn cells(&self, bbox: BBox) -> impl Iterator<Item = &Vec<u32>> + '_ {
        let ys = bbox.min.y.div_euclid(CELL)..=bbox.max.y.div_euclid(CELL);
        ys.flat_map(move |cy| {
            let xs = bbox.min.x.div_euclid(CELL)..=bbox.max.x.div_euclid(CELL);
            xs.filter_map(move |cx| self.grid.get(&(cx, cy)))
        })
    }

    fn track_blocked(&self, p: &Params, layer: usize, a: Pt, b: Pt) -> bool {
        let n = (b.x - a.x).abs().max((b.y - a.y).abs());
        let (dx, dy) = ((b.x - a.x).signum(), (b.y - a.y).signum());
        let rate = [dx, dy, dx + dy, dx - dy];
        let c = coords(a);
        let bbox = BBox::of_points([a, b]).expect("zwei Punkte");
        let bit = 1u32 << layer;
        for cell in self.cells(bbox) {
            for &id in cell {
                let obstacle = &self.obstacles[id as usize];
                if obstacle.layers & bit == 0 {
                    continue;
                }
                if self.ghost.is_some() && self.soft(self.unit_of[id as usize], p) {
                    continue;
                }
                if let Some(d) = self.track_reach(obstacle, p, layer) {
                    if obstacle.oct.inflated(d).hit_by(c, rate, n) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Aufschlag für die Strecke von `a` nach `b` in fremden Kupferflächen,
    /// in Hundertsteln ihrer Länge mal `steps` (RK-033). Die Strecke wird
    /// dazu in Abständen abgetastet. Streift nur der Rand der Leiterbahn mit
    /// der halben Breite `half` die Fläche, zählt das wie ein Stück in ihr.
    ///
    /// @relation(RK-033, scope=function)
    fn zone_extra(
        &self,
        costly: &[&Costly],
        half: i64,
        layer: usize,
        a: Pt,
        b: Pt,
        steps: u64,
    ) -> u64 {
        if costly.is_empty() {
            return 0;
        }
        let bbox = BBox::of_points([a, b]).expect("zwei Punkte").expanded(half);
        let n = ((b.x - a.x).abs().max((b.y - a.y).abs()) / ZONE_SAMPLE + 1) as i128;
        let mut sum = 0u128;
        for zone in costly {
            if zone.layer != layer || !zone.polygon.bbox().intersects(&bbox) {
                continue;
            }
            let hits = (0..n)
                .filter(|&i| {
                    // Mitte des i-ten von n gleichen Stücken.
                    let at = |from: i64, to: i64| {
                        (from as i128 + (to - from) as i128 * (2 * i + 1) / (2 * n)) as i64
                    };
                    zone.polygon.contains(Pt::new(at(a.x, b.x), at(a.y, b.y)))
                })
                .count() as u128;
            let hits = match hits {
                0 => u128::from(zone.polygon.near_segment(a, b, half)),
                hits => hits,
            };
            sum += steps as u128 * hits * zone.extra as u128 / n as u128;
        }
        (sum / 100) as u64
    }

    /// Wie `track_blocked`, für eine Strecke in beliebigem Winkel.
    fn segment_blocked(&self, p: &Params, layer: usize, a: Pt, b: Pt) -> bool {
        let bbox = BBox::of_points([a, b]).expect("zwei Punkte");
        let bit = 1u32 << layer;
        for cell in self.cells(bbox) {
            for &id in cell {
                let obstacle = &self.obstacles[id as usize];
                if obstacle.layers & bit == 0 {
                    continue;
                }
                if self.ghost.is_some() && self.soft(self.unit_of[id as usize], p) {
                    continue;
                }
                if let Some(d) = self.track_reach(obstacle, p, layer) {
                    if obstacle.oct.inflated(d).crossed_by(a, b) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Das günstigste Via des Netzes, das an dieser Stelle von der einen
    /// Lage auf die andere führt (RK-020, RK-022): der Typ, die Lagen, die
    /// er belegt, und seine Kosten. `None`, wenn keines passt.
    ///
    /// @relation(RK-020, RK-022, scope=function)
    fn via_choice(
        &self,
        p: &Params,
        costs: &[u64; 3],
        at: Pt,
        from: usize,
        to: usize,
    ) -> Option<(ViaSpec, u32, u64)> {
        let (lo, hi) = (from.min(to), from.max(to));
        let mut best: Option<(ViaSpec, u32, u64)> = None;
        for spec in p.via_types.iter().flatten() {
            let layers = match spec.kind {
                ViaKind::Through => range_mask(0, self.layer_count.max(1) - 1),
                // Über alle Lagen ist es ein durchgehendes Via.
                ViaKind::Blind if lo == 0 && hi + 1 >= self.layer_count => continue,
                ViaKind::Blind => range_mask(lo, hi),
                ViaKind::Micro if hi - lo == 1 => range_mask(lo, hi),
                ViaKind::Micro => continue,
            };
            let cost = costs[spec.kind as usize];
            // Bei gleichen Kosten bleibt es beim früheren Typ.
            if best.is_some_and(|(_, _, known)| known <= cost) {
                continue;
            }
            let sized = Params {
                via_diameter: spec.diameter,
                via_drill: spec.drill,
                ..*p
            };
            if !self.via_blocked(&sized, at, layers) {
                best = Some((*spec, layers, cost));
            }
        }
        best
    }

    /// Die Lagen, die das Via eines Lagenwechsels belegt.
    fn via_span(&self, p: &Params, costs: &[u64; 3], at: Pt, from: usize, to: usize) -> u32 {
        self.via_choice(p, costs, at, from, to).map_or(
            range_mask(0, self.layer_count.max(1) - 1),
            |(_, layers, _)| layers,
        )
    }

    /// Ein Via belegt die Lagen von `layers`, ein durchgehendes alle.
    fn via_blocked(&self, p: &Params, at: Pt, layers: u32) -> bool {
        let c = coords(at);
        for cell in self.cells(BBox { min: at, max: at }) {
            for &id in cell {
                let obstacle = &self.obstacles[id as usize];
                // Herausgenommenes Kupfer liegt auf keiner Lage mehr.
                if obstacle.layers & layers == 0 {
                    continue;
                }
                if self.ghost.is_some() && self.soft(self.unit_of[id as usize], p) {
                    continue;
                }
                if let Some(d) = self.via_reach(obstacle, p) {
                    if obstacle.oct.inflated(d).contains(c) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Wie weit eine Rundung über den Linienzug hinausragt, der sie annähert.
///
/// KiCad liefert runde Pads als Vieleck, dessen Ecken auf der Rundung
/// liegen. Das Kupfer reicht zwischen zwei Ecken um die Pfeilhöhe weiter
/// (RK-005). Sie folgt aus der Länge der Sehne und dem Winkel an der Ecke.
///
/// @relation(RK-005, scope=function)
fn curve_slack(outline: &[Pt]) -> i64 {
    let n = outline.len();
    if n <= 4 {
        return 0;
    }
    let mut slack: f64 = 0.0;
    for i in 0..n {
        let (a, b, c) = (outline[(i + n - 1) % n], outline[i], outline[(i + 1) % n]);
        let (ux, uy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let (vx, vy) = ((c.x - b.x) as f64, (c.y - b.y) as f64);
        let (lu, lv) = (ux.hypot(uy), vx.hypot(vy));
        if lu == 0.0 || lv == 0.0 {
            continue;
        }
        let turn = (ux * vy - uy * vx).atan2(ux * vx + uy * vy).abs();
        // Scharfe Ecken sind echte Ecken, keine Rundung.
        if turn > 0.0 && turn < 0.6 {
            slack = slack.max(lu.max(lv) / 2.0 * (turn / 4.0).tan());
        }
    }
    slack.ceil() as i64
}

/// Achteck um ein Vieleck samt der Rundungen, die es annähert.
fn polygon_oct(outline: &[Pt]) -> Option<Oct> {
    let oct = Oct::of_points(outline.iter().copied())?;
    Some(match curve_slack(outline) {
        0 => oct,
        slack => oct.inflated(slack),
    })
}

/// Höchste Höhe eines Streifens mit schrägen Seiten in `area_octs`.
const BAND: i64 = 500_000;
/// Mehr Achtecke als diese bildet `area_octs` für ein Vieleck nicht.
const MAX_AREA_OCTS: usize = 4096;

/// Achtecke, die zusammen die Fläche eines Vielecks überdecken.
///
/// Das Vieleck zerfällt in waagerechte Streifen zwischen den Höhen seiner
/// Ecken. Jeder Streifen besteht aus Trapezen, um jedes liegt ein Achteck.
/// Bei senkrechten Seiten und Seiten unter 45° ist das genau, sonst ragt es
/// um einen Bruchteil der Streifenhöhe über. Die Überdeckung ist nie zu klein.
fn area_octs(outline: &[Pt], out: &mut Vec<Oct>) {
    area_octs_with_holes(outline, &[], out);
}

/// Wie `area_octs`, ohne die Löcher mit den Kanten `holes`.
fn area_octs_with_holes(outline: &[Pt], holes: &[(Pt, Pt)], out: &mut Vec<Oct>) {
    let n = outline.len();
    let start = out.len();
    let whole = |out: &mut Vec<Oct>| {
        out.truncate(start);
        out.extend(polygon_oct(outline));
    };
    if n < 3 {
        return;
    }
    let edges: Vec<(Pt, Pt)> = (0..n)
        .map(|i| (outline[i], outline[(i + 1) % n]))
        .chain(holes.iter().copied())
        .filter(|(a, b)| a.y != b.y)
        .map(|(a, b)| if a.y < b.y { (a, b) } else { (b, a) })
        .collect();
    let mut ys: Vec<i64> = outline
        .iter()
        .map(|p| p.y)
        .chain(holes.iter().map(|(a, _)| a.y))
        .collect();
    ys.sort_unstable();
    ys.dedup();
    let x_at = |(a, b): (Pt, Pt), y: i64| {
        a.x + ((b.x - a.x) as i128 * (y - a.y) as i128 / (b.y - a.y) as i128) as i64
    };
    for pair in ys.windows(2) {
        let (top, bottom) = (pair[0], pair[1]);
        let mut crossing: Vec<(Pt, Pt)> = edges
            .iter()
            .copied()
            .filter(|(a, b)| a.y <= top && b.y >= bottom)
            .collect();
        if crossing.len() & 1 == 1 {
            // Kein einfaches Vieleck: lieber zu viel sperren.
            return whole(out);
        }
        crossing.sort_by_key(|&e| x_at(e, top) + x_at(e, bottom));
        let slanted = crossing
            .iter()
            .any(|&(a, b)| a.x != b.x && (b.x - a.x).abs() != b.y - a.y);
        let pieces = if slanted {
            ((bottom - top) / BAND).max(1)
        } else {
            1
        };
        for i in 0..pieces {
            let y0 = top + (bottom - top) * i / pieces;
            let y1 = top + (bottom - top) * (i + 1) / pieces;
            for sides in crossing.chunks(2) {
                let corners = [
                    Pt::new(x_at(sides[0], y0), y0),
                    Pt::new(x_at(sides[1], y0), y0),
                    Pt::new(x_at(sides[0], y1), y1),
                    Pt::new(x_at(sides[1], y1), y1),
                ];
                out.extend(Oct::of_points(corners));
                if out.len() - start > MAX_AREA_OCTS {
                    return whole(out);
                }
            }
        }
    }
    // Rundungen, die das Vieleck annähert, ragen über seine Sehnen hinaus.
    let slack = curve_slack(outline);
    if slack > 0 {
        for oct in &mut out[start..] {
            *oct = oct.inflated(slack);
        }
    }
}

fn octilinear(a: Pt, b: Pt) -> bool {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    dx == 0 || dy == 0 || dx.abs() == dy.abs()
}

/// Achtecke um eine Strecke mit Radius `r`. Strecken in anderen Winkeln
/// zerfallen in kurze Stücke, damit die Achtecke eng anliegen.
fn capsules(a: Pt, b: Pt, r: i64, out: &mut Vec<Oct>) {
    if octilinear(a, b) {
        out.push(Oct::capsule(a, b, r));
        return;
    }
    let pieces = ((a.dist(b) / PIECE as f64).ceil() as i64).max(1);
    let at = |i: i64| {
        Pt::new(
            a.x + ((b.x - a.x) as i128 * i as i128 / pieces as i128) as i64,
            a.y + ((b.y - a.y) as i128 * i as i128 / pieces as i128) as i64,
        )
    };
    for i in 0..pieces {
        out.push(Oct::capsule(at(i), at(i + 1), r));
    }
}

struct Layers<'a> {
    index: HashMap<&'a str, usize>,
}

impl<'a> Layers<'a> {
    fn get(&self, name: &str, item: &str) -> Result<usize, ModelError> {
        self.index
            .get(name)
            .copied()
            .ok_or_else(|| ModelError::UnknownLayer {
                layer: name.to_string(),
                item: item.to_string(),
            })
    }
}

fn range_mask(a: usize, b: usize) -> u32 {
    let (lo, hi) = (a.min(b), a.max(b));
    (lo..=hi).fold(0, |mask, l| mask | 1 << l)
}

struct Nets {
    ids: HashMap<String, u32>,
    params: Vec<Params>,
}

impl Nets {
    fn id(&mut self, name: &str, fallback: Params) -> u32 {
        if name.is_empty() {
            return NO_NET;
        }
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = self.params.len() as u32;
        self.params.push(Params {
            net: id,
            ..fallback
        });
        self.ids.insert(name.to_string(), id);
        id
    }
}

fn net_params(board: &Board) -> Nets {
    let class = |name: &str| board.classes.iter().find(|c| c.name == name);
    let default = class("Default");
    let rules = &board.rules;
    let resolve = |name: Option<&str>| {
        let own = name.and_then(class);
        let pick = |get: fn(&crate::model::NetClass) -> Option<i64>, fallback: i64| {
            own.and_then(get)
                .or_else(|| default.and_then(get))
                .filter(|&v| v > 0)
                .unwrap_or(fallback)
        };
        let via_diameter =
            pick(|c| c.via_diameter, DEFAULT_VIA_DIAMETER).max(rules.min_via_diameter);
        let via_drill = pick(|c| c.via_drill, DEFAULT_VIA_DRILL);
        let through = ViaSpec {
            kind: ViaKind::Through,
            diameter: via_diameter,
            drill: via_drill,
        };
        // Vias über einen Teil der Lagen gibt es erst ab drei Lagen.
        let blind = (rules.allow_blind_buried_vias && board.layers.len() > 2).then_some(ViaSpec {
            kind: ViaKind::Blind,
            ..through
        });
        let micro = ViaSpec {
            kind: ViaKind::Micro,
            diameter: pick(|c| c.microvia_diameter, 0).max(rules.min_microvia_diameter),
            drill: pick(|c| c.microvia_drill, 0),
        };
        // Ohne brauchbare Maße gibt es für das Netz kein Microvia.
        let micro = (rules.allow_microvias && micro.drill > 0 && micro.drill < micro.diameter)
            .then_some(micro);
        Params {
            net: NO_NET,
            clearance: pick(|c| c.clearance, DEFAULT_CLEARANCE).max(rules.min_clearance),
            widths: std::array::from_fn(|l| {
                // Die Breite der Lage aus der eigenen Klasse, dann die Breite
                // der Klasse, dann dasselbe aus `Default` (RK-040).
                let on_layer = |c: &crate::model::NetClass| {
                    board
                        .layers
                        .get(l)
                        .and_then(|layer| c.layer_widths.get(&layer.name).copied())
                        .filter(|&w| w > 0)
                };
                let class_width =
                    |c: &crate::model::NetClass| on_layer(c).or(c.track_width.filter(|&w| w > 0));
                own.and_then(class_width)
                    .or_else(|| default.and_then(class_width))
                    .unwrap_or(DEFAULT_TRACK_WIDTH)
                    .max(rules.min_track_width)
            }),
            via_diameter,
            via_drill,
            via_types: [Some(through), blind, micro],
            angles: Angles::default(),
            tighten: true,
            plane_loops: false,
        }
    };
    let mut nets = Nets {
        ids: HashMap::new(),
        params: Vec::new(),
    };
    for net in &board.nets {
        nets.id(&net.name, resolve(net.class.as_deref()));
    }
    // Netze, die nur an Elementen stehen, bekommen die Vorgaben von `Default`.
    let fallback = resolve(None);
    let names = board
        .pads
        .iter()
        .map(|p| &p.net)
        .chain(board.tracks.iter().map(|t| &t.net))
        .chain(board.vias.iter().map(|v| &v.net))
        .chain(board.graphics.iter().map(|g| &g.net));
    for name in names {
        nets.id(name, fallback);
    }
    nets
}

/// @relation(RK-016, scope=function)
fn build_world(board: &Board, nets: &Nets, layers: &Layers) -> Result<World, ModelError> {
    let rules = &board.rules;
    // Der größte Abstand, um den ein Hindernis je vergrößert wird: der
    // größte Abstand irgendeiner Klasse oder Regel plus der größte Radius.
    // Beides kann aus verschiedenen Klassen stammen.
    let clearance = nets
        .params
        .iter()
        .map(|p| p.clearance)
        .max()
        .unwrap_or(DEFAULT_CLEARANCE)
        .max(rules.min_copper_edge_clearance)
        .max(rules.min_hole_clearance)
        .max(rules.min_hole_to_hole)
        .max(rules.min_clearance)
        .max(
            board
                .pads
                .iter()
                .filter_map(|p| p.clearance)
                .max()
                .unwrap_or(0),
        );
    let radius = nets
        .params
        .iter()
        .map(|p| p.widest(u32::MAX).max(p.via_diameter) / 2 + 1)
        .max()
        .unwrap_or(DEFAULT_VIA_DIAMETER);
    let layer_count = board.layers.len();
    let all = range_mask(0, layer_count.max(1) - 1);
    let mut world = World {
        obstacles: Vec::new(),
        grid: FxMap::default(),
        reach: clearance + radius + MARGIN,
        clearance: nets.params.iter().map(|p| p.clearance).collect(),
        min_clearance: rules.min_clearance,
        edge_clearance: rules.min_copper_edge_clearance,
        hole_clearance: rules.min_hole_clearance,
        hole_to_hole: rules.min_hole_to_hole,
        layer_count,
        bounds: None,
        via_in_pad: false,
        quiet: Default::default(),
        costly: Vec::new(),
        unit_of: Vec::new(),
        current: NO_UNIT,
        units: Vec::new(),
        ghost: None,
        busy: Vec::new(),
        banned: BTreeSet::new(),
        priority: BTreeSet::new(),
        held: BTreeSet::new(),
    };
    let net_id = |name: &str| {
        if name.is_empty() {
            NO_NET
        } else {
            nets.ids[name]
        }
    };
    let mut octs = Vec::new();

    for pad in &board.pads {
        let net = net_id(&pad.net);
        // In ein großes Pad passt ein Via des eigenen Netzes mit Rand ringsum:
        // Das ist ein thermisches Pad, dort ist ein Via immer erlaubt (RK-016).
        // Gemessen wird jedes Stück Kupfer für sich, und nur, wenn es sein
        // umschließendes Rechteck ausfüllt: Ein schmales gedrehtes Pad ist
        // nicht groß.
        let large = |polygon: &crate::model::PolygonData| {
            let via = nets
                .params
                .get(net as usize)
                .map_or(DEFAULT_VIA_DIAMETER, |p| p.via_diameter);
            let short = rect_like(&polygon.outline)
                .map_or(0, |b| (b.max.x - b.min.x).min(b.max.y - b.min.y));
            short >= LARGE_PAD * via
        };
        let smd = pad.drill.is_none();
        for shape in &pad.shapes {
            let layer = layers.get(&shape.layer, &pad.id)?;
            for polygon in &shape.polygons {
                let kind = if smd && !large(polygon) {
                    Kind::SmdPad
                } else {
                    Kind::Copper
                };
                if let Some(oct) = polygon_oct(&polygon.outline) {
                    world.add(Obstacle {
                        oct,
                        layers: 1 << layer,
                        net,
                        own: pad.clearance.unwrap_or(0),
                        kind,
                    });
                }
            }
        }
        if let Some(drill) = pad.drill {
            world.add(Obstacle {
                oct: Oct::capsule(pad.position, pad.position, drill.x.max(drill.y) / 2),
                layers: all,
                net,
                own: 0,
                kind: Kind::Hole,
            });
        }
    }

    for (index, track) in board.tracks.iter().enumerate() {
        let layer = layers.get(&track.layer, &track.id)?;
        let unit = world.begin_unit(net_id(&track.net), Origin::Track(index));
        world.units[unit].locked = track.locked;
        // Bögen verschiebt der Kern nicht.
        world.units[unit].fixed = track.mid.is_some();
        let points = match track.mid {
            Some(mid) => flatten_arc(track.start, mid, track.end, ARC_ERROR_NM).points,
            None => vec![track.start, track.end],
        };
        octs.clear();
        for pair in points.windows(2) {
            capsules(
                pair[0],
                pair[1],
                track.width / 2 + track.width % 2,
                &mut octs,
            );
        }
        for &oct in &octs {
            world.add(Obstacle {
                oct,
                layers: 1 << layer,
                net: net_id(&track.net),
                own: 0,
                kind: Kind::Copper,
            });
        }
        world.end_unit();
    }

    for (index, via) in board.vias.iter().enumerate() {
        let a = layers.get(&via.layers.0, &via.id)?;
        let b = layers.get(&via.layers.1, &via.id)?;
        let net = net_id(&via.net);
        let unit = world.begin_unit(net, Origin::Via(index));
        world.units[unit].locked = via.locked;
        world.add(Obstacle {
            oct: Oct::capsule(
                via.position,
                via.position,
                via.diameter / 2 + via.diameter % 2,
            ),
            layers: range_mask(a, b),
            net,
            own: 0,
            kind: Kind::Copper,
        });
        world.add(Obstacle {
            oct: Oct::capsule(via.position, via.position, via.drill / 2 + via.drill % 2),
            layers: range_mask(a, b),
            net,
            own: 0,
            kind: Kind::Hole,
        });
        world.end_unit();
    }

    for graphic in &board.graphics {
        let layer = layers.get(&graphic.layer, &graphic.id)?;
        let net = net_id(&graphic.net);
        octs.clear();
        for polygon in &graphic.polygons {
            octs.extend(polygon_oct(&polygon.outline));
        }
        for stroke in &graphic.strokes {
            let r = stroke.width / 2 + stroke.width % 2;
            if let [only] = stroke.points[..] {
                octs.push(Oct::capsule(only, only, r));
            }
            for pair in stroke.points.windows(2) {
                capsules(pair[0], pair[1], r, &mut octs);
            }
        }
        for &oct in &octs {
            world.add(Obstacle {
                oct,
                layers: 1 << layer,
                net,
                own: 0,
                kind: Kind::Copper,
            });
        }
    }

    for keepout in &board.keepouts {
        if !keepout.tracks && !keepout.vias {
            continue;
        }
        // Sperrflächen liegen in KiCad oft auch auf Lagen ohne Kupfer. Hier
        // zählen nur die Kupferlagen der Platine.
        let mask = keepout
            .layers
            .iter()
            .filter_map(|name| layers.index.get(name.as_str()))
            .fold(0, |mask, &layer| mask | 1 << layer);
        if mask == 0 {
            continue;
        }
        octs.clear();
        for polygon in &keepout.polygons {
            area_octs(&polygon.outline, &mut octs);
        }
        for &oct in &octs {
            world.add(Obstacle {
                oct,
                layers: mask,
                net: NO_NET,
                own: 0,
                kind: Kind::Keepout {
                    tracks: keepout.tracks,
                    vias: keepout.vias,
                },
            });
        }
    }

    octs.clear();
    for stroke in &board.outline {
        for pair in stroke.points.windows(2) {
            capsules(pair[0], pair[1], 0, &mut octs);
        }
    }
    for &oct in &octs {
        world.add(Obstacle {
            oct,
            layers: all,
            net: NO_NET,
            own: 0,
            kind: Kind::Edge,
        });
    }
    Ok(world)
}

// ---------------------------------------------------------------------------
// Suche

/// Ein Punkt, an dem eine Verbindung beginnen oder enden kann, mit den Lagen
/// als Bitmaske.
#[derive(Clone, Copy)]
struct Anchor {
    at: Pt,
    layers: u32,
    /// Richtungen als Bitmaske über `DIRS`, in denen eine Leiterbahn den
    /// Punkt verlassen darf. Ankommen darf sie aus der Gegenrichtung.
    dirs: u8,
}

/// Jede Richtung ist erlaubt.
const ANY: u8 = 0xFF;

type Key = (i64, i64, u16);

fn key(p: Pt, layer: usize, dir: u8) -> Key {
    (p.x, p.y, (layer as u16) << 4 | dir as u16)
}

/// Das Via, das die Suche für einen Lagenwechsel wählt.
#[derive(Clone, Copy)]
struct ViaStep {
    cost: u64,
    layers: u32,
    drill: i64,
}

#[derive(Clone, Copy)]
struct Node {
    cost: u64,
    parent: Key,
    closed: bool,
    /// Das letzte Via auf dem Weg hierher: Ort und Bohrung.
    via: Option<(i64, i64, i64)>,
}

/// Eine Linie, auf der eine Leiterbahn laufen kann.
#[derive(Clone, Copy)]
struct Line {
    /// Wert der Koordinate, die auf der Linie gleich bleibt.
    at: i64,
    /// Nur hier ist eine Kreuzung mit der Linie ein Knoten der Suche. Weit
    /// weg von ihrem Hindernis hilft eine Linie nicht und kostet nur Zeit.
    active: BBox,
}

const EVERYWHERE: BBox = BBox {
    min: Pt::new(i64::MIN, i64::MIN),
    max: Pt::new(i64::MAX, i64::MAX),
};

/// Ergebnis einer Suche.
enum Outcome {
    Found(Vec<(Pt, usize)>),
    /// Es gibt keinen Weg.
    Blocked,
    /// Die Suche hat ihr Budget an Knoten verbraucht.
    Limit,
    /// Der Lauf soll enden.
    Stopped,
}

/// Insel einer Kupferfläche des eigenen Netzes. Eine Leiterbahn oder ein
/// Via, das in ihr endet, ist angeschlossen (RK-032).
///
/// @relation(RK-032, scope=function)
#[derive(Clone)]
struct Area {
    layer: usize,
    polygon: Polygon,
}

impl Area {
    /// Liegt das Ende einer Leiterbahn mit Radius `r` ganz im Kupfer?
    fn holds(&self, p: Pt, r: i64) -> bool {
        self.polygon.bbox().contains(p)
            && self.polygon.contains(p)
            && !self.polygon.boundary_near(p, r)
    }
}

struct Search<'a> {
    world: &'a World,
    tune: &'a Tune,
    params: Params,
    /// Flächen, in denen die Suche enden darf.
    areas: Vec<&'a Area>,
    /// Fremde Flächen, in denen die Leiterbahn mehr kostet (RK-033).
    ///
    /// @relation(RK-033, scope=function)
    costly: Vec<&'a Costly>,
    /// Linien je Richtung: x, y, x + y, x - y. Nach `at` sortiert.
    lines: [Vec<Line>; 4],
    window: BBox,
    goals: FxMap<(i64, i64), Vec<(u32, u8)>>,
    /// Die Startpunkte mit ihren Lagen und Richtungen.
    starts: FxMap<(i64, i64), Vec<(u32, u8)>>,
    goal_list: Vec<Anchor>,
    via_checked: FxMap<(i64, i64, u8, u8), Option<ViaStep>>,
    /// Mehr darf der Weg nicht kosten.
    ceiling: u64,
}

/// Darf eine Leiterbahn, die in Richtung `dir` läuft, an einem Punkt mit den
/// Austrittsrichtungen `dirs` enden?
fn arrives(dirs: u8, dir: u8) -> bool {
    dirs == ANY || (dir != NO_DIR && dirs & 1 << ((dir + 4) % 8) != 0)
}

/// Die Richtung `k` und die beiden Schrägen daneben als Bitmaske.
fn exit_dirs(k: u8) -> u8 {
    1 << k | 1 << ((k + 1) % 8) | 1 << ((k + 7) % 8)
}

/// Richtung von `a` nach `b` als Index in `DIRS`.
fn direction(a: Pt, b: Pt) -> u8 {
    let d = ((b.x - a.x).signum(), (b.y - a.y).signum());
    DIRS.iter()
        .position(|&k| k == d)
        .map_or(NO_DIR, |k| k as u8)
}

fn octile(a: Pt, b: Pt) -> u64 {
    let (dx, dy) = ((a.x - b.x).unsigned_abs(), (a.y - b.y).unsigned_abs());
    let (long, short) = (dx.max(dy), dx.min(dy));
    long - short + short * 14_142 / 10_000
}

impl<'a> Search<'a> {
    /// `local`: Wie weit um ein Hindernis herum seine Linien Knoten bilden.
    ///
    /// @relation(RK-010, scope=function)
    #[allow(clippy::too_many_arguments)]
    fn new(
        world: &'a World,
        tune: &'a Tune,
        params: Params,
        sources: &[Anchor],
        goals: &[Anchor],
        areas: Vec<&'a Area>,
        window: BBox,
        allow_via: bool,
        local: i64,
    ) -> Search<'a> {
        let mut lines: [Vec<Line>; 4] = Default::default();
        for (id, obstacle) in world.obstacles.iter().enumerate() {
            if world.quiet.contains(&(id as u32)) || obstacle.layers == 0 {
                continue;
            }
            // Mit Vias zählen auch die Linien, auf denen ein Via gerade noch
            // Platz hat. Sonst fände die Suche in engen Lagen keine Stelle.
            let via = if allow_via {
                world.via_reach(obstacle, &params)
            } else {
                None
            };
            // Je Breite der Leiterbahn auf den Lagen des Hindernisses eigene
            // Linien (RK-040).
            let mut reaches: Vec<i64> = (0..MAX_LAYERS)
                .filter(|&l| obstacle.layers & 1 << l != 0)
                .filter_map(|l| world.track_reach(obstacle, &params, l))
                .chain(via)
                .collect();
            reaches.sort_unstable();
            reaches.dedup();
            for d in reaches {
                let oct = obstacle.oct.inflated(d);
                if !oct.bbox().intersects(&window) {
                    continue;
                }
                let active = oct.bbox().expanded(local);
                for (i, set) in lines.iter_mut().enumerate() {
                    set.push(Line {
                        at: oct.lo[i],
                        active,
                    });
                    set.push(Line {
                        at: oct.hi[i],
                        active,
                    });
                }
            }
        }
        // Um eine Fläche mit Aufschlag herum führen Linien, damit die Suche
        // auch den Weg außen herum kennt.
        let costly: Vec<&Costly> = world
            .costly
            .iter()
            .filter(|zone| zone.net != params.net && zone.polygon.bbox().intersects(&window))
            .collect();
        for zone in &costly {
            let half = params.half(zone.layer);
            if let Some(oct) = polygon_oct(&zone.polygon.outline()) {
                let oct = oct.inflated(MARGIN + half);
                let active = oct.bbox().expanded(local);
                for (i, set) in lines.iter_mut().enumerate() {
                    for at in [oct.lo[i], oct.hi[i]] {
                        set.push(Line { at, active });
                    }
                }
            }
        }
        for anchor in sources.iter().chain(goals) {
            // Vor einem Punkt mit festem Austritt liegt ein zweiter Punkt,
            // an dem die Leiterbahn abbiegen kann, sobald sie das Pad
            // verlassen hat (RK-010).
            let turn = (0..8)
                .find(|&k| anchor.dirs != ANY && anchor.dirs == exit_dirs(k))
                .map(|k| {
                    let (dx, dy) = DIRS[k as usize];
                    let t = 2 * params.widest(anchor.layers);
                    Pt::new(anchor.at.x + dx * t, anchor.at.y + dy * t)
                });
            for at in std::iter::once(anchor.at).chain(turn) {
                let c = coords(at);
                for (i, set) in lines.iter_mut().enumerate() {
                    set.push(Line {
                        at: c[i],
                        active: EVERYWHERE,
                    });
                }
            }
        }
        for set in &mut lines {
            set.sort_unstable_by_key(|l| (l.at, l.active.min.x, l.active.min.y));
        }
        let mut goal_map: FxMap<(i64, i64), Vec<(u32, u8)>> = FxMap::default();
        for goal in goals {
            goal_map
                .entry((goal.at.x, goal.at.y))
                .or_default()
                .push((goal.layers, goal.dirs));
        }
        let mut starts: FxMap<(i64, i64), Vec<(u32, u8)>> = FxMap::default();
        for source in sources {
            starts
                .entry((source.at.x, source.at.y))
                .or_default()
                .push((source.layers, source.dirs));
        }
        Search {
            tune,
            world,
            params,
            lines,
            window,
            areas,
            costly,
            goals: goal_map,
            starts,
            goal_list: goals.to_vec(),
            via_checked: FxMap::default(),
            ceiling: u64::MAX,
        }
    }

    /// Beim Schieben: was es kostet, dass die Strecke (oder ohne Lage das
    /// Via) fremdes Kupfer verdrängt.
    fn ghost_cost(&self, layer: Option<usize>, via_layers: u32, a: Pt, b: Pt) -> u64 {
        if self.world.ghost.is_none() {
            return 0;
        }
        let mut hits = Vec::new();
        self.world
            .soft_hits(&self.params, layer, via_layers, a, b, &mut hits);
        let Some(ghost) = self.world.ghost else {
            return 0;
        };
        hits.iter()
            .map(|&unit| {
                let net = self.world.units[unit as usize].net;
                if self.world.priority.contains(&net) {
                    ghost.dear
                } else {
                    ghost.cost
                }
            })
            .fold(0, u64::saturating_add)
    }

    fn heuristic(&self, p: Pt, layer: usize) -> u64 {
        let bit = 1u32 << layer;
        let via = self.tune.via_cost;
        let points = self
            .goal_list
            .iter()
            .map(|g| octile(p, g.at) + if g.layers & bit == 0 { via } else { 0 });
        // Bis zu einer Fläche mindestens der Weg bis zu ihrem Rechteck.
        let areas = self.areas.iter().map(|a| {
            let b = a.polygon.bbox();
            let nearest = Pt::new(p.x.clamp(b.min.x, b.max.x), p.y.clamp(b.min.y, b.max.y));
            octile(p, nearest) + if a.layer == layer { 0 } else { via }
        });
        points.chain(areas).min().unwrap_or(0)
    }

    /// Der erste Schritt vor `t`, nach dem der Weg von `p` in Richtung
    /// `(dx, dy)` ganz in einer Fläche des Netzes liegt.
    fn entry(&self, p: Pt, layer: usize, dx: i64, dy: i64, t: i64) -> Option<i64> {
        let r = self.params.width(layer) / 2;
        let inset = r + 2 * MARGIN;
        self.areas
            .iter()
            .filter(|a| a.layer == layer)
            .filter_map(|a| {
                let b = a.polygon.bbox();
                let q = Pt::new(p.x + dx * t, p.y + dy * t);
                if !b.intersects(&BBox::of_points([p, q])?) {
                    return None;
                }
                std::iter::once(0)
                    .chain(a.polygon.crossings(p, dx, dy, t))
                    .map(|s| s + inset)
                    .find(|&s| s < t && a.holds(Pt::new(p.x + dx * s, p.y + dy * s), r))
            })
            .min()
    }

    fn at_goal(&self, p: Pt, layer: usize, dir: u8) -> bool {
        if let Some(goals) = self.goals.get(&(p.x, p.y)) {
            if goals
                .iter()
                .any(|&(layers, dirs)| layers & 1 << layer != 0 && arrives(dirs, dir))
            {
                return true;
            }
        }
        let r = self.params.width(layer) / 2;
        self.areas.iter().any(|a| a.layer == layer && a.holds(p, r))
    }

    /// Liegt der Punkt auf einer Linie der Richtung `i`?
    fn on_line(&self, i: usize, value: i64) -> bool {
        let set = &self.lines[i];
        let start = set.partition_point(|l| l.at < value);
        set.get(start).is_some_and(|l| l.at == value)
    }

    /// Schritte von `p` in Richtung `(dx, dy)` bis zur nächsten Linie, die
    /// den Weg kreuzt und dort Knoten bildet.
    fn next_step(&self, p: Pt, dx: i64, dy: i64) -> Option<i64> {
        let c = coords(p);
        let rate = [dx, dy, dx + dy, dx - dy];
        let mut best: Option<i64> = None;
        for i in 0..4 {
            let r = rate[i];
            if r == 0 {
                continue;
            }
            let set = &self.lines[i];
            let step = r.abs();
            let check = |line: &Line, best: &mut Option<i64>| -> bool {
                let distance = (line.at - c[i]).abs();
                if best.is_some_and(|b| distance >= b * step) {
                    return false;
                }
                if distance % step == 0 {
                    let t = distance / step;
                    if line.active.contains(Pt::new(p.x + dx * t, p.y + dy * t)) {
                        *best = Some(t);
                        return false;
                    }
                }
                true
            };
            if r > 0 {
                let start = set.partition_point(|l| l.at <= c[i]);
                for line in &set[start..] {
                    if !check(line, &mut best) {
                        break;
                    }
                }
            } else {
                let end = set.partition_point(|l| l.at < c[i]);
                for line in set[..end].iter().rev() {
                    if !check(line, &mut best) {
                        break;
                    }
                }
            }
        }
        best
    }

    /// Kosten des günstigsten Vias von der einen Lage auf die andere an
    /// dieser Stelle, `None`, wenn keines passt.
    fn via_step(&mut self, p: Pt, from: usize, to: usize) -> Option<ViaStep> {
        let key = (p.x, p.y, from.min(to) as u8, from.max(to) as u8);
        if let Some(&known) = self.via_checked.get(&key) {
            return known;
        }
        let step = self
            .world
            .via_choice(&self.params, &self.tune.via_costs, p, from, to)
            .map(|(spec, layers, cost)| ViaStep {
                cost,
                layers,
                drill: spec.drill,
            });
        self.via_checked.insert(key, step);
        step
    }

    /// Alle Vias des Wegs halten untereinander den Abstand von Bohrung zu
    /// Bohrung (RK-023).
    ///
    /// @relation(RK-023, scope=function)
    fn holes_apart(&mut self, path: &[(Pt, usize)]) -> bool {
        let mut vias: Vec<(Pt, i64)> = Vec::new();
        for pair in path.windows(2) {
            let ((a, la), (_, lb)) = (pair[0], pair[1]);
            if la == lb {
                continue;
            }
            let drill = self
                .via_step(a, la, lb)
                .map_or(self.params.via_drill, |via| via.drill);
            for &(at, other) in &vias {
                let reach =
                    (self.world.hole_to_hole + MARGIN + (drill + 1) / 2 + (other + 1) / 2) as i128;
                let (dx, dy) = ((at.x - a.x) as i128, (at.y - a.y) as i128);
                if dx * dx + dy * dy < reach * reach {
                    return false;
                }
            }
            vias.push((a, drill));
        }
        true
    }

    /// Der günstigste Weg von einem der Startpunkte zu einem Ziel, als Folge
    /// von Punkten mit Lage. `None`, wenn es keinen gibt oder die Suche zu
    /// groß wird.
    ///
    /// @relation(RK-010, scope=function)
    fn run(
        &mut self,
        sources: &[Anchor],
        allow_via: bool,
        budget: usize,
        stop: &dyn Fn() -> bool,
    ) -> Outcome {
        let layer_count = self.world.layer_count;
        let mut nodes: FxMap<Key, Node> = FxMap::default();
        let mut heap: BinaryHeap<Reverse<(u64, u64, Key)>> = BinaryHeap::new();
        for source in sources {
            for layer in 0..layer_count {
                if source.layers & 1 << layer == 0 {
                    continue;
                }
                let k = key(source.at, layer, NO_DIR);
                nodes.insert(
                    k,
                    Node {
                        cost: 0,
                        parent: k,
                        closed: false,
                        via: None,
                    },
                );
                heap.push(Reverse((self.heuristic(source.at, layer), u64::MAX, k)));
            }
        }
        let mut expanded = 0;
        while let Some(Reverse((estimate, _, current))) = heap.pop() {
            // Teurer darf der Weg nicht werden, und billiger wird ab hier keiner.
            if estimate > self.ceiling {
                return Outcome::Blocked;
            }
            let node = nodes.get_mut(&current).expect("Knoten ist bekannt");
            if node.closed {
                continue;
            }
            node.closed = true;
            let cost = node.cost;
            let last_via = node.via;
            let p = Pt::new(current.0, current.1);
            let layer = (current.2 >> 4) as usize;
            let by_via = (current.2 & 15) as u8 == VIA_DIR;
            let dir = if by_via {
                NO_DIR
            } else {
                (current.2 & 15) as u8
            };

            if cost > 0 && self.at_goal(p, layer, dir) {
                let mut path = vec![(p, layer)];
                let mut at = current;
                loop {
                    let parent = nodes[&at].parent;
                    if parent == at {
                        break;
                    }
                    at = parent;
                    path.push((Pt::new(at.0, at.1), (at.2 >> 4) as usize));
                }
                path.reverse();
                // Auch weiter zurückliegende Vias des Wegs halten den
                // Abstand der Bohrungen, sonst gilt diese Ankunft nicht.
                if !self.holes_apart(&path) {
                    continue;
                }
                return Outcome::Found(path);
            }
            expanded += 1;
            if expanded > budget {
                return Outcome::Limit;
            }
            if expanded % STOP_CHECK == 0 && stop() {
                return Outcome::Stopped;
            }

            let c = coords(p);
            // Zwei Vias desselben Wegs halten den Abstand von Bohrung zu
            // Bohrung (RK-023): Die Suche kennt das frühere noch nicht als
            // Hindernis, deshalb merkt sich jeder Knoten das letzte Via.
            let hole_gap = self.world.hole_to_hole + MARGIN;
            let near_own_via = |drill: i64| {
                last_via.is_some_and(|(x, y, other)| {
                    let reach = (hole_gap + (drill + 1) / 2 + (other + 1) / 2) as i128;
                    let (dx, dy) = ((x - p.x) as i128, (y - p.y) as i128);
                    dx * dx + dy * dy < reach * reach
                })
            };
            let step_via = std::cell::Cell::new(last_via);
            let mut relax = |this: &Self, next: Key, q: Pt, l: usize, total: u64| {
                let better = nodes.get(&next).is_none_or(|n| total < n.cost);
                if better {
                    nodes.insert(
                        next,
                        Node {
                            cost: total,
                            parent: current,
                            closed: false,
                            via: step_via.get(),
                        },
                    );
                    heap.push(Reverse((
                        total + this.heuristic(q, l),
                        u64::MAX - total,
                        next,
                    )));
                }
            };
            // Am Start gelten die Richtungen des Anschlusspunkts (RK-010).
            let leave = match (cost, self.starts.get(&(p.x, p.y))) {
                (0, Some(starts)) => {
                    let here = starts
                        .iter()
                        .filter(|&&(layers, _)| layers & 1 << layer != 0)
                        .fold(0, |mask, &(_, dirs)| mask | dirs);
                    // Ein Lagenwechsel am Start führt auf eine Lage, für die
                    // der Punkt nichts vorgibt.
                    if here == 0 {
                        ANY
                    } else {
                        here
                    }
                }
                _ => ANY,
            };
            for (k, &(dx, dy)) in DIRS.iter().enumerate() {
                if leave & 1 << k == 0 {
                    continue;
                }
                let per = self.tune.rate[layer][k];
                if per == 0 || (k % 2 == 1 && self.params.angles == Angles::Right) {
                    continue;
                }
                let bend = if dir == NO_DIR {
                    0
                } else {
                    let diff = (k as u8 + 8 - dir) % 8;
                    match diff.min(8 - diff) {
                        0 => 0,
                        1 => BEND_45,
                        2 => BEND_90,
                        _ => continue,
                    }
                };
                let rate = [dx, dy, dx + dy, dx - dy];
                // Nur entlang einer Linie laufen, auf der der Punkt liegt.
                let along = (0..4).find(|&i| rate[i] == 0).expect("eine Richtung ruht");
                if !self.on_line(along, c[along]) {
                    continue;
                }
                let Some(t) = self.next_step(p, dx, dy) else {
                    continue;
                };
                let q = Pt::new(p.x + dx * t, p.y + dy * t);
                let length = |steps: i64| {
                    let plain = steps as u64 * per / 10_000;
                    let to = Pt::new(p.x + dx * steps, p.y + dy * steps);
                    let half = self.params.half(layer);
                    plain
                        + self
                            .world
                            .zone_extra(&self.costly, half, layer, p, to, plain)
                        + self.ghost_cost(Some(layer), 0, p, to)
                };
                // Unterwegs in eine Fläche des Netzes: Dort darf der Weg enden.
                if let Some(s) = self.entry(p, layer, dx, dy, t) {
                    let e = Pt::new(p.x + dx * s, p.y + dy * s);
                    if self.window.contains(e)
                        && !self.world.track_blocked(&self.params, layer, p, e)
                    {
                        relax(
                            self,
                            key(e, layer, k as u8),
                            e,
                            layer,
                            cost + length(s) + bend,
                        );
                    }
                }
                if !self.window.contains(q) || self.world.track_blocked(&self.params, layer, p, q) {
                    continue;
                }
                relax(
                    self,
                    key(q, layer, k as u8),
                    q,
                    layer,
                    cost + length(t) + bend,
                );
            }
            let free = leave == ANY || self.world.via_in_pad;
            if allow_via && layer_count > 1 && free && !by_via {
                for other in 0..layer_count {
                    if other == layer {
                        continue;
                    }
                    let Some(via) = self.via_step(p, layer, other) else {
                        continue;
                    };
                    if near_own_via(via.drill) {
                        continue;
                    }
                    // Verdrängt wird nur, was auf den Lagen des Vias liegt.
                    let ghost = self.ghost_cost(None, via.layers, p, p);
                    step_via.set(Some((p.x, p.y, via.drill)));
                    relax(
                        self,
                        key(p, other, VIA_DIR),
                        p,
                        other,
                        cost + via.cost + ghost,
                    );
                    step_via.set(last_via);
                }
            }
        }
        Outcome::Blocked
    }
}

// ---------------------------------------------------------------------------
// Netze

/// Warum eine Gruppe keinen Anschluss fand.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stuck {
    /// Die Suche hat alle Wege geprüft.
    Blocked,
    /// Die Suche hat ihr Budget verbraucht. Es kann einen Weg geben.
    Limit,
    /// Der Lauf endete während der Suche.
    Stopped,
}

/// Kupfer eines Netzes, das schon zusammenhängt.
#[derive(Clone)]
struct Component {
    anchors: Vec<Anchor>,
    /// Endpunkte als Index in die Pads der Platine.
    pads: Vec<usize>,
    /// Inseln von Kupferflächen, die zur Gruppe gehören.
    areas: Vec<Area>,
    /// Von hier aus fand die Suche zuletzt keinen Weg.
    stuck: Option<Stuck>,
    /// Zahl der Versuche ohne Erfolg (RK-073).
    ///
    /// @relation(RK-073, scope=function)
    tries: u32,
    /// In diesem Durchgang nicht mehr versuchen.
    skip: bool,
    /// Die Gruppe ist ein einzelnes SMD-Pad: seine Maße.
    lone: Option<Lone>,
    /// Zahl der Kupferstücke der Gruppe.
    items: usize,
    /// Bei diesem Stand des Laufs ist das Schieben für die Gruppe
    /// gescheitert: Zahl der Hindernisse und der gewichenen Stücke.
    shove_failed: Option<(usize, usize)>,
}

/// Ein SMD-Pad, an dem noch nichts hängt.
#[derive(Clone, Copy)]
struct Lone {
    /// Das umschließende Rechteck des Pads.
    bbox: BBox,
    layer: usize,
}

impl Lone {
    fn short(&self) -> i64 {
        (self.bbox.max.x - self.bbox.min.x).min(self.bbox.max.y - self.bbox.min.y)
    }

    /// Schritte von `a` in Richtung `(dx, dy)` bis zum Rand des Rechtecks.
    fn exit(&self, a: Pt, dx: i64, dy: i64) -> i64 {
        let side = |d: i64, at: i64, lo: i64, hi: i64| match d {
            1 => hi - at,
            -1 => at - lo,
            _ => i64::MAX,
        };
        side(dx, a.x, self.bbox.min.x, self.bbox.max.x)
            .min(side(dy, a.y, self.bbox.min.y, self.bbox.max.y))
            .max(0)
    }
}

/// Schrittweite, in der ein Stummel mit Verjüngung wächst.
const NECK_STEP: i64 = 50_000;
/// Länger wird ein Stummel mit Verjüngung nicht.
const NECK_MAX: i64 = 5_000_000;

/// @relation(RK-032, RK-011, RK-015, scope=function)
fn components(
    board: &Board,
    copper: &NetCopper,
    layers: &Layers,
    world: &World,
    params: Params,
) -> Result<Vec<Component>, ModelError> {
    let mut by_group: std::collections::BTreeMap<usize, Component> = Default::default();
    for (item, &group) in copper.items.iter().zip(&copper.group) {
        let component = by_group.entry(group).or_insert_with(|| Component {
            anchors: Vec::new(),
            pads: Vec::new(),
            areas: Vec::new(),
            stuck: None,
            tries: 0,
            shove_failed: None,
            skip: false,
            lone: None,
            items: 0,
        });
        component.items += 1;
        match item.source {
            Source::Pad(i) => {
                let pad = &board.pads[i];
                // Der Anschlusspunkt muss im Kupfer liegen. Bei Pads, deren
                // Kupfer neben ihrem Ursprung liegt, ist es die Mitte der Form.
                for shape in &pad.shapes {
                    let layer = layers.get(&shape.layer, &pad.id)?;
                    let bbox = BBox::of_points(
                        shape
                            .polygons
                            .iter()
                            .flat_map(|p| p.outline.iter().copied()),
                    );
                    let smd = pad.drill.is_none();
                    for (at, dirs) in pad_anchors(pad, shape, world, &params, layer) {
                        match component
                            .anchors
                            .iter_mut()
                            .find(|a| a.at == at && a.dirs == dirs)
                        {
                            Some(anchor) => anchor.layers |= 1 << layer,
                            None => component.anchors.push(Anchor {
                                at,
                                layers: 1 << layer,
                                dirs,
                            }),
                        }
                    }
                    if let (true, Some(bbox)) = (smd, bbox) {
                        component.lone = Some(Lone { bbox, layer });
                    }
                }
                if !pad.no_connect {
                    component.pads.push(i);
                }
            }
            Source::Track(i) => {
                let track = &board.tracks[i];
                let mask = 1 << layers.get(&track.layer, &track.id)?;
                if track.mid.is_none() {
                    track_anchors(track.start, track.end, mask, &mut component.anchors);
                } else if let Some(mid) = track.mid {
                    // Auf einem Bogen die Punkte der Näherung, höchstens 17.
                    let points = flatten_arc(track.start, mid, track.end, ARC_ERROR_NM).points;
                    let step = points.len().div_ceil(16).max(1);
                    let last = points.len() - 1;
                    for (i, &at) in points.iter().enumerate() {
                        if i % step == 0 || i == last {
                            component.anchors.push(Anchor {
                                at,
                                layers: mask,
                                dirs: ANY,
                            });
                        }
                    }
                }
            }
            Source::Via(i) => {
                let via = &board.vias[i];
                let a = layers.get(&via.layers.0, &via.id)?;
                let b = layers.get(&via.layers.1, &via.id)?;
                component.anchors.push(Anchor {
                    at: via.position,
                    layers: range_mask(a, b),
                    dirs: ANY,
                });
            }
            Source::Zone(_) => {
                if let Some((layer, polygon)) = item.island() {
                    component.areas.push(Area {
                        layer,
                        polygon: polygon.clone(),
                    });
                }
            }
            Source::Graphic(_) => {}
        }
    }
    // Kupfer ohne Endpunkt muss nicht angeschlossen werden. Eine Fläche
    // ohne Endpunkt bleibt als Ziel, an das Pads anschließen können (RK-032).
    Ok(by_group
        .into_values()
        .filter(|c| (!c.pads.is_empty() && !c.anchors.is_empty()) || !c.areas.is_empty())
        .map(|mut c| {
            // Nur ein einzelnes SMD-Pad ohne weiteres Kupfer bekommt einen
            // Stummel (RK-011, RK-015).
            if c.items != 1 || c.pads.len() != 1 {
                c.lone = None;
            }
            c
        })
        .collect())
}

/// Das Kupfer eines Netzes, wie es das Routen sieht. Für eine Netzklasse
/// mit Schleifen über Kupferflächen zählen die Flächen nicht: Der Kern
/// verbindet mit Leiterbahnen, was nur die Fläche verbindet (RK-036).
///
/// @relation(RK-036, scope=function)
fn without_planes(mut items: Vec<connectivity::Item>, params: &Params) -> Vec<connectivity::Item> {
    if params.plane_loops {
        items.retain(|item| !matches!(item.source, Source::Zone(_)));
    }
    items
}

/// Ein Punkt im Kupfer eines Pads auf einer Lage: sein Ursprung, wenn der im
/// Kupfer liegt, sonst die Mitte einer Form.
fn pad_anchor(position: Pt, polygons: &[crate::model::PolygonData]) -> Option<Pt> {
    let shapes: Vec<Polygon> = polygons
        .iter()
        .filter_map(|p| {
            let mut rings = vec![p.outline.clone()];
            rings.extend(p.holes.iter().cloned());
            Polygon::new(&rings)
        })
        .collect();
    if shapes.iter().any(|s| s.contains(position)) {
        return Some(position);
    }
    polygons.iter().zip(&shapes).find_map(|(data, shape)| {
        let n = data.outline.len() as i64;
        let middle = Pt::new(
            data.outline.iter().map(|p| p.x).sum::<i64>() / n,
            data.outline.iter().map(|p| p.y).sum::<i64>() / n,
        );
        shape.contains(middle).then_some(middle)
    })
}

/// Das umschließende Rechteck des Vielecks, wenn es dieses zu mindestens
/// drei Vierteln ausfüllt. Gedrehte und verwinkelte Formen tun das nicht.
fn rect_like(outline: &[Pt]) -> Option<BBox> {
    let b = BBox::of_points(outline.iter().copied())?;
    let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
    let n = outline.len();
    let area: i128 = (0..n)
        .map(|i| {
            let (p, q) = (outline[i], outline[(i + 1) % n]);
            p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128
        })
        .sum();
    (area.abs() / 2 * 4 >= w as i128 * h as i128 * 3).then_some(b)
}

/// Ein gedrehtes Rechteck: Mitte, Richtung der langen Seite als
/// Einheitsvektor und die Maße.
struct Slanted {
    center: Pt,
    axis: (f64, f64),
    long: i64,
    short: i64,
}

/// Das gedrehte Rechteck um das Vieleck, ausgerichtet an dessen längster
/// Kante, wenn das Vieleck es zu mindestens drei Vierteln ausfüllt (RK-010).
/// Abgerundete Ecken stören dabei nicht.
///
/// @relation(RK-010, scope=function)
fn slanted_rect(outline: &[Pt]) -> Option<Slanted> {
    let n = outline.len();
    let (a, b) = (0..n)
        .map(|i| (outline[i], outline[(i + 1) % n]))
        .max_by_key(|&(a, b)| a.dist2(b))?;
    let length = a.dist(b);
    if length <= 0.0 {
        return None;
    }
    let u = ((b.x - a.x) as f64 / length, (b.y - a.y) as f64 / length);
    let v = (-u.1, u.0);
    let along = |p: Pt, d: (f64, f64)| p.x as f64 * d.0 + p.y as f64 * d.1;
    let span = |d: (f64, f64)| {
        outline
            .iter()
            .map(|&p| along(p, d))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                (lo.min(x), hi.max(x))
            })
    };
    let ((u0, u1), (v0, v1)) = (span(u), span(v));
    let area: i128 = (0..n)
        .map(|i| {
            let (p, q) = (outline[i], outline[(i + 1) % n]);
            p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128
        })
        .sum();
    if (area.abs() / 2) as f64 * 4.0 < (u1 - u0) * (v1 - v0) * 3.0 {
        return None;
    }
    let (mu, mv) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
    let center = Pt::new(
        (mu * u.0 + mv * v.0).round() as i64,
        (mu * u.1 + mv * v.1).round() as i64,
    );
    // Die längste Kante eines Rechtecks ist seine lange Seite.
    Some(Slanted {
        center,
        axis: u,
        long: (u1 - u0).round() as i64,
        short: (v1 - v0).round() as i64,
    })
}

/// Die Richtungen, in denen eine Leiterbahn ein gedrehtes Pad an den beiden
/// Enden seiner Achse verlässt (RK-010): Liegt die Achse auf einer der acht
/// Richtungen, diese und die beiden daneben. Sonst die beiden Richtungen,
/// zwischen denen sie liegt.
///
/// @relation(RK-010, scope=function)
fn slanted_dirs(axis: (f64, f64)) -> (u8, u8) {
    let turns = axis.1.atan2(axis.0) / std::f64::consts::FRAC_PI_4;
    let nearest = turns.round();
    let ahead = if (turns - nearest).abs() < 0.02 {
        exit_dirs(nearest.rem_euclid(8.0) as u8)
    } else {
        let low = turns.floor().rem_euclid(8.0) as u8;
        1 << low | 1 << ((low + 1) % 8)
    };
    // Am anderen Ende dieselben Richtungen, um 180° gedreht.
    (ahead, ahead.rotate_left(4))
}

/// Ab diesem Verhältnis von langer zu kurzer Seite gilt ein Pad als länglich.
const ELONGATED: (i64, i64) = (3, 2);

/// Die Anschlusspunkte eines Pads auf einer Lage mit ihren Richtungen.
///
/// Ein längliches rechteckiges SMD-Pad bekommt je schmaler Seite einen Punkt,
/// den eine Leiterbahn nur nach außen verlässt (RK-010). Liegt ein Punkt zu
/// nah am Platinenrand, weicht er ins Innere der Platine aus, soweit das
/// Kupfer des Pads reicht (RK-019).
///
/// @relation(RK-010, RK-019, scope=function)
fn pad_anchors(
    pad: &crate::model::Pad,
    shape: &crate::model::LayerShape,
    world: &World,
    params: &Params,
    layer: usize,
) -> Vec<(Pt, u8)> {
    let Some(center) = pad_anchor(pad.position, &shape.polygons) else {
        return Vec::new();
    };
    // Ein Anschlusspunkt muss im Kupfer liegen, auch bei Löchern und Kerben.
    let shapes: Vec<Polygon> = shape
        .polygons
        .iter()
        .filter_map(|p| {
            let mut rings = vec![p.outline.clone()];
            rings.extend(p.holes.iter().cloned());
            Polygon::new(&rings)
        })
        .collect();
    let copper = |at: Pt| shapes.iter().any(|s| s.contains(at));
    let free = |at: Pt| !world.track_blocked(params, layer, at, at);
    let mut anchors = Vec::new();
    if let (None, [polygon]) = (pad.drill, shape.polygons.as_slice()) {
        if let Some(b) = rect_like(&polygon.outline) {
            let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
            let (short, long) = (w.min(h), w.max(h));
            if short > 0 && long * ELONGATED.1 >= short * ELONGATED.0 {
                let inset = (params.width(layer) / 2).min(short / 4);
                let (cx, cy) = ((b.min.x + b.max.x) / 2, (b.min.y + b.max.y) / 2);
                let ends = if w > h {
                    [
                        (Pt::new(b.max.x - inset, cy), exit_dirs(0)),
                        (Pt::new(b.min.x + inset, cy), exit_dirs(4)),
                    ]
                } else {
                    [
                        (Pt::new(cx, b.max.y - inset), exit_dirs(2)),
                        (Pt::new(cx, b.min.y + inset), exit_dirs(6)),
                    ]
                };
                anchors.extend(ends.into_iter().filter(|&(at, _)| copper(at) && free(at)));
            }
        } else if let Some(slanted) = slanted_rect(&polygon.outline) {
            // Ein gedrehtes Pad: dasselbe entlang seiner eigenen Achse.
            let Slanted {
                center,
                axis,
                long,
                short,
            } = slanted;
            if short > 0 && long * ELONGATED.1 >= short * ELONGATED.0 {
                let inset = (params.width(layer) / 2).min(short / 4);
                let reach = (long / 2 - inset) as f64;
                let end = |sign: f64| {
                    Pt::new(
                        center.x + (sign * reach * axis.0).round() as i64,
                        center.y + (sign * reach * axis.1).round() as i64,
                    )
                };
                let (ahead, back) = slanted_dirs(axis);
                let ends = [(end(1.0), ahead), (end(-1.0), back)];
                anchors.extend(ends.into_iter().filter(|&(at, _)| copper(at) && free(at)));
            }
        }
    }
    if !anchors.is_empty() {
        return anchors;
    }
    // Sind beide schmalen Seiten versperrt, etwa am Platinenrand, bleibt
    // nur der Punkt in der Mitte ohne feste Richtung: Die Verbindung geht
    // dann vor (RK-019).
    if free(center) {
        return vec![(center, ANY)];
    }
    // Der Punkt im Kupfer, der dem Ursprung am nächsten liegt und an dem
    // eine Leiterbahn enden darf.
    let moved = shapes
        .iter()
        .flat_map(|polygon| {
            let b = polygon.bbox();
            const STEPS: i64 = 8;
            (0..=STEPS).flat_map(move |i| {
                (0..=STEPS).map(move |j| {
                    Pt::new(
                        b.min.x + (b.max.x - b.min.x) * i / STEPS,
                        b.min.y + (b.max.y - b.min.y) * j / STEPS,
                    )
                })
            })
        })
        .filter(|&at| copper(at) && free(at))
        .min_by_key(|&at| (at.dist2(center), at.x, at.y));
    vec![(moved.unwrap_or(center), ANY)]
}

/// Anschlusspunkte einer geraden Leiterbahn: die Enden und Punkte unterwegs,
/// damit ein Abzweig nicht bis zum Ende laufen muss (RK-004).
///
/// @relation(RK-004, scope=function)
fn track_anchors(start: Pt, end: Pt, layers: u32, out: &mut Vec<Anchor>) {
    let pieces = ((start.dist(end) / 1e6) as i64).clamp(1, 64);
    for i in 0..=pieces {
        out.push(Anchor {
            at: Pt::new(
                start.x + (end.x - start.x) * i / pieces,
                start.y + (end.y - start.y) * i / pieces,
            ),
            layers,
            dirs: ANY,
        });
    }
}

fn anchor_bbox(anchors: &[Anchor]) -> BBox {
    BBox::of_points(anchors.iter().map(|a| a.at)).expect("mindestens ein Anschlusspunkt")
}

/// Die `MAX_ANCHORS` Punkte, die einem der Punkte in `targets` am nächsten
/// liegen.
fn nearest(mut anchors: Vec<Anchor>, targets: &[Anchor]) -> Vec<Anchor> {
    if anchors.len() > MAX_ANCHORS {
        anchors.sort_by_cached_key(|a| {
            let distance = targets.iter().map(|t| a.at.dist2(t.at)).min().unwrap_or(0);
            (distance, a.at.x, a.at.y)
        });
        anchors.truncate(MAX_ANCHORS);
    }
    anchors
}

/// Kürzt den Weg auf das Stück zwischen dem letzten Punkt, der noch zum
/// Start gehört, und dem ersten, der schon zum Ziel gehört. Sonst läge
/// neues Kupfer auf vorhandenem desselben Netzes.
fn trim(path: Vec<(Pt, usize)>, sources: &[Anchor], goals: &[Anchor]) -> Vec<(Pt, usize)> {
    // Richtung, in der der Weg am Punkt `i` ankommt (`back`) oder ihn
    // verlässt. Über einen Lagenwechsel hinweg gibt es keine.
    let dir = |i: usize, back: bool| {
        let other = if back { i.checked_sub(1) } else { Some(i + 1) };
        match other.and_then(|j| path.get(j)) {
            Some(&(q, layer)) if layer == path[i].1 => {
                if back {
                    direction(q, path[i].0)
                } else {
                    direction(path[i].0, q)
                }
            }
            _ => NO_DIR,
        }
    };
    let on = |anchors: &[Anchor], i: usize, back: bool| {
        let (at, layer) = path[i];
        anchors.iter().any(|a| {
            a.at == at
                && a.layers & 1 << layer != 0
                && if back {
                    arrives(a.dirs, dir(i, true))
                } else {
                    let leave = dir(i, false);
                    a.dirs == ANY || (leave != NO_DIR && a.dirs & 1 << leave != 0)
                }
        })
    };
    let start = (0..path.len())
        .rev()
        .find(|&i| on(sources, i, false))
        .unwrap_or(0);
    let end = (start + 1..path.len())
        .find(|&i| on(goals, i, true))
        .unwrap_or(path.len() - 1);
    path[start..=end].to_vec()
}

fn pad_ref(board: &Board, index: usize) -> PadRef {
    let pad = &board.pads[index];
    PadRef {
        pad: pad.id.clone(),
        component: pad.component.clone(),
        pin: pad.number.clone(),
    }
}

/// Ein Netz, das zu routen ist, mit seinem Stand.
struct Job {
    name: String,
    params: Params,
    parts: Vec<Component>,
    tracks: usize,
    vias: usize,
    /// Die Netzklasse hat Vorrang (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    priority: bool,
    /// Die Netzklasse ist ausgeschlossen (RK-043).
    ///
    /// @relation(RK-043, scope=function)
    excluded: bool,
    /// Das Kupfer des Netzes, das schon auf der Platine liegt.
    copper: Vec<connectivity::Item>,
    /// Die Gruppen vor der ersten Verbindung, mit den Stummeln.
    base: Vec<Component>,
    /// Die Verbindungen, die der Kern gelegt hat.
    laid: Vec<Laid>,
    /// Das Schieben hat Kupfer des Netzes verlegt: `base` und `laid`
    /// stimmen nicht mehr.
    shoved: bool,
}

/// Was `sweep_net` entfernt hat.
struct Swept {
    tracks: usize,
    vias: usize,
    /// Strecken, auf denen keine Leiterbahn mehr liegt.
    cleared: Vec<(Pt, Pt)>,
    /// Stellen, an denen kein Via mehr sitzt.
    cleared_vias: Vec<Pt>,
}

/// Teilt eine neue Leiterbahn dort, wo ein kurzes neues Stück desselben
/// Netzes mitten auf ihr endet, und nennt je Netz die Zahl der Teilungen.
///
/// Die Prüfung von KiCad zählt eine Leiterbahn, die beide Enden eines Stücks
/// berührt, nur für das Ende, das einem ihrer eigenen Enden näher liegt.
/// Liegt das andere Ende des Stücks näher, gilt das Ende auf der Leiterbahn
/// als offen (`track_dangling`), obwohl es angeschlossen ist. Nach der
/// Teilung endet die Leiterbahn selbst an dieser Stelle (UR-016).
///
/// @relation(RK-058, UR-016, scope=function)
fn split_at_short_branches(result: &mut RouteResult) -> Vec<(String, usize)> {
    let mut split: Vec<(String, usize)> = Vec::new();
    let mut i = 0;
    while i < result.tracks.len() {
        let piece = result.tracks[i].clone();
        for (at, other) in [(piece.start, piece.end), (piece.end, piece.start)] {
            let hit = result.tracks.iter().position(|t| {
                t.net == piece.net
                    && t.layer == piece.layer
                    && at != t.start
                    && at != t.end
                    && (t.start, t.end) != (piece.start, piece.end)
                    && (t.start, t.end) != (piece.end, piece.start)
                    && point_near_segment(at, t.start, t.end, 0)
                    && point_near_segment(other, t.start, t.end, (t.width + piece.width) / 2)
            });
            let Some(j) = hit else { continue };
            let mut rest = result.tracks[j].clone();
            rest.start = at;
            result.tracks[j].end = at;
            result.tracks.push(rest);
            match split.iter_mut().find(|(net, _)| *net == piece.net) {
                Some((_, count)) => *count += 1,
                None => split.push((piece.net.clone(), 1)),
            }
        }
        i += 1;
    }
    split
}

/// Entfernt vom Kern gelegtes Kupfer des Netzes, das nichts verbindet: Vias,
/// an denen nur auf einer Lage Kupfer des Netzes anschließt (RK-025), und
/// Leiterbahnstücke mit einem Ende, das nirgends anschließt (RK-058). Ragt
/// eine Leiterbahn nur über ihren letzten Anschluss hinaus, wird sie bis
/// dorthin gekürzt. `copper` ist das Kupfer der Platine: Es bleibt.
///
/// @relation(RK-025, RK-058, scope=function)
fn sweep_net(
    board: &Board,
    copper: &[connectivity::Item],
    net: &str,
    result: &mut RouteResult,
) -> Swept {
    let layer_of = |name: &str| {
        board
            .layers
            .iter()
            .position(|l| l.name == name)
            .expect("die Lage stammt vom Kern")
    };
    // (Index im Ergebnis, Lage) des neuen Kupfers dieses Netzes.
    let mut tracks: Vec<(usize, usize)> = result
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.net == net)
        .map(|(i, t)| (i, layer_of(&t.layer)))
        .collect();
    let mut vias: Vec<usize> = (0..result.vias.len())
        .filter(|&i| result.vias[i].net == net)
        .collect();
    let (mut gone_tracks, mut gone_vias) = (Vec::new(), Vec::new());
    let mut cleared = Vec::new();
    let mut gone_at = Vec::new();
    loop {
        let mut changed = false;
        let seen = &*result;
        let old = |p: Pt, layer: usize| copper.iter().any(|item| item.holds(p, layer));
        // Vias, an denen nicht auf zwei Lagen etwas anschließt.
        let keep: Vec<bool> = vias
            .iter()
            .map(|&v| {
                let at = seen.vias[v].position;
                let joined = (0..board.layers.len())
                    .filter(|&layer| {
                        old(at, layer)
                            || tracks.iter().any(|&(i, l)| {
                                let t = &seen.tracks[i];
                                l == layer && point_near_segment(at, t.start, t.end, 0)
                            })
                    })
                    .take(2)
                    .count();
                joined >= 2
            })
            .collect();
        let mut keep = keep.into_iter();
        vias.retain(|&v| {
            let stays = keep.next().expect("je Via ein Urteil");
            if !stays {
                gone_vias.push(v);
                gone_at.push(seen.vias[v].position);
                changed = true;
            }
            stays
        });
        // Leiterbahnen mit einem losen Ende.
        let mut at = 0;
        while at < tracks.len() {
            let (i, layer) = tracks[at];
            let (start, end) = (result.tracks[i].start, result.tracks[i].end);
            let laid = &*result;
            let others = || {
                tracks
                    .iter()
                    .filter(move |&&(j, l)| j != i && l == layer)
                    .map(|&(j, _)| &laid.tracks[j])
            };
            let via_at = |p: Pt| vias.iter().any(|&v| laid.vias[v].position == p);
            // Eine Leiterbahn, in deren Kupfer das ganze Stück liegt, hält
            // keines seiner Enden: Sonst bliebe ein Rest stehen, der kürzer
            // ist als ihre halbe Breite, und mit ihm alles, was nur an ihm
            // hängt (UR-016).
            let joined = |p: Pt, other: Pt| {
                old(p, layer)
                    || via_at(p)
                    || others().any(|t| {
                        point_near_segment(p, t.start, t.end, t.width / 2)
                            && !point_near_segment(other, t.start, t.end, t.width / 2)
                    })
            };
            let (first, last) = (joined(start, end), joined(end, start));
            if first && last {
                at += 1;
                continue;
            }
            // Wo auf der Leiterbahn anderes neues Kupfer anschließt.
            let mut points: Vec<Pt> = Vec::new();
            let mut loose = false;
            for q in others()
                .flat_map(|t| [t.start, t.end])
                .chain(vias.iter().map(|&v| laid.vias[v].position))
            {
                if point_near_segment(q, start, end, 0) {
                    points.push(q);
                } else {
                    let reach = laid.tracks[i].width / 2;
                    loose |= point_near_segment(q, start, end, reach);
                }
            }
            if first {
                points.push(start);
            }
            if last {
                points.push(end);
            }
            points.sort_by_key(|p| start.dist2(*p));
            points.dedup();
            match (points.first(), points.last()) {
                // Schließt etwas nur ungefähr an, bleibt sie ganz.
                _ if loose => at += 1,
                (Some(&a), Some(&b)) if a != b => {
                    if (a, b) == (start, end) {
                        at += 1;
                        continue;
                    }
                    cleared.extend([(start, a), (b, end)]);
                    let track = &mut result.tracks[i];
                    (track.start, track.end) = (a, b);
                    changed = true;
                    at += 1;
                }
                _ => {
                    cleared.push((start, end));
                    gone_tracks.push(i);
                    tracks.remove(at);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut index = 0;
    result.tracks.retain(|_| {
        index += 1;
        !gone_tracks.contains(&(index - 1))
    });
    let mut index = 0;
    result.vias.retain(|_| {
        index += 1;
        !gone_vias.contains(&(index - 1))
    });
    Swept {
        tracks: gone_tracks.len(),
        vias: gone_vias.len(),
        cleared,
        cleared_vias: gone_at,
    }
}

/// Um so viel muss eine Verbindung in der Nachoptimierung besser werden,
/// damit sie die alte ersetzt.
const MIN_GAIN: u64 = 50_000;

/// Eine Verbindung, die der Kern gelegt hat, mit dem, was sie im Lauf
/// belegt: Hindernisse, Leiterbahnen und Vias, je von und bis.
struct Laid {
    path: Vec<(Pt, usize)>,
    anchors: Vec<Anchor>,
    tracks: (usize, usize),
    vias: (usize, usize),
    /// Die Nachoptimierung hat sie durch eine bessere ersetzt.
    dead: bool,
    /// Ihr Stück unter den Hindernissen.
    unit: usize,
}

/// Die Gruppen des Netzes, wenn die Verbindung `without` fehlt. `None`,
/// wenn dann Kupfer ohne jeden Endpunkt übrig bliebe.
fn regroup(job: &Job, without: usize) -> Option<Vec<Component>> {
    let base = job.base.len();
    let alive: Vec<usize> = (0..job.laid.len())
        .filter(|&j| j != without && !job.laid[j].dead)
        .collect();
    let mut root: Vec<usize> = (0..base + alive.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for (n, &j) in alive.iter().enumerate() {
        let path = &job.laid[j].path;
        for &(at, layer) in [path[0], path[path.len() - 1]].iter() {
            let bit = 1u32 << layer;
            let on = |anchors: &[Anchor]| anchors.iter().any(|a| a.at == at && a.layers & bit != 0);
            let owner = job
                .base
                .iter()
                .position(|c| {
                    on(&c.anchors)
                        || c.areas
                            .iter()
                            .any(|a| a.layer == layer && a.holds(at, job.params.width(layer) / 2))
                })
                .or_else(|| {
                    alive
                        .iter()
                        .position(|&m| m != j && on(&job.laid[m].anchors))
                        .map(|m| base + m)
                });
            if let Some(owner) = owner {
                let (a, b) = (find(&mut root, base + n), find(&mut root, owner));
                // Die kleinere Nummer gewinnt: So steht eine Gruppe mit
                // Kupfer der Platine unter einer Nummer von ihm.
                root[a.max(b)] = a.min(b);
            }
        }
    }
    let mut groups: BTreeMap<usize, Component> = BTreeMap::new();
    for (i, part) in job.base.iter().enumerate() {
        let group = find(&mut root, i);
        match groups.get_mut(&group) {
            Some(merged) => {
                merged.anchors.extend(part.anchors.iter().copied());
                merged.pads.extend(part.pads.iter().copied());
                merged.areas.extend(part.areas.iter().cloned());
                merged.items += part.items;
            }
            None => {
                groups.insert(
                    group,
                    Component {
                        stuck: None,
                        tries: 0,
                        shove_failed: None,
                        skip: false,
                        lone: None,
                        ..part.clone()
                    },
                );
            }
        }
    }
    for (n, &j) in alive.iter().enumerate() {
        let group = find(&mut root, base + n);
        let merged = groups.get_mut(&group)?;
        merged.anchors.extend(job.laid[j].anchors.iter().copied());
    }
    Some(groups.into_values().collect())
}

impl Job {
    /// Alle Endpunkte hängen zusammen. Flächen ohne Endpunkt zählen nicht.
    fn complete(&self) -> bool {
        self.parts.iter().filter(|c| !c.pads.is_empty()).count() <= 1
    }

    /// Die Gruppe, die als nächste einen Anschluss suchen soll.
    ///
    /// Eine Gruppe, deren eigene Suche alle Wege geprüft hat, ist auch von
    /// außen nicht zu erreichen. Sind alle anderen Gruppen so, lohnt die
    /// Suche von dieser aus nicht.
    fn next(&self) -> Option<usize> {
        let reachable = |c: &Component| c.stuck != Some(Stuck::Blocked);
        let count = self.parts.iter().filter(|c| reachable(c)).count();
        // Kleine Gruppen suchen zuerst, Gruppen mit einer Fläche zuletzt:
        // Von einem Pad aus ist die Fläche des Netzes ein nahes Ziel, von
        // der Fläche aus wäre das Pad nur über die Pads der Fläche zu finden.
        self.parts
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !c.pads.is_empty()
                    && !c.anchors.is_empty()
                    && !c.skip
                    && c.tries < MAX_TRIES
                    && count > usize::from(reachable(c))
            })
            .min_by_key(|&(i, c)| (!c.areas.is_empty(), c.pads.len(), i))
            .map(|(i, _)| i)
    }

    /// Es gibt eine Gruppe, die der Kern noch versuchen darf.
    fn open(&self) -> bool {
        !self.excluded && !self.complete() && self.next().is_some()
    }

    /// Die Nachoptimierung kann etwas tun: Besser wird eine Verbindung nur,
    /// wo nach ihr Kupfer des Netzes dazukam. An Flächen des eigenen Netzes
    /// hängt mehr, als sich dabei zurücknehmen ließe.
    fn improvable(&self) -> bool {
        !self.shoved
            && self.laid.iter().filter(|laid| !laid.dead).count() >= 2
            && self.base.iter().all(|c| c.areas.is_empty())
    }

    /// Mindestens eine offene Verbindung ist nicht als unmöglich erkannt.
    fn search_limit(&self) -> bool {
        let unproven = self
            .parts
            .iter()
            .filter(|c| !c.pads.is_empty() && c.stuck != Some(Stuck::Blocked))
            .count();
        !self.complete() && unproven > 1
    }

    /// Summe der kürzesten Luftlinien jeder Gruppe zu einer anderen.
    fn gap(&self, board: &Board) -> u64 {
        let at = |&i: &usize| board.pads[i].position;
        self.parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                self.parts
                    .iter()
                    .enumerate()
                    .filter(|&(j, _)| j != i)
                    .flat_map(|(_, other)| other.pads.iter().map(at))
                    .flat_map(|b| part.pads.iter().map(move |a| at(a).dist(b) as u64))
                    .min()
                    .unwrap_or(0)
            })
            .sum()
    }
}

struct Router<'a> {
    board: &'a Board,
    world: World,
    result: RouteResult,
    cancel: &'a AtomicBool,
    deadline: Option<Instant>,
    /// Inseln, die neues Kupfer zerteilen kann (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    planes: Vec<Plane>,
    /// Netz und Abstand je Insel.
    plane_rules: Vec<(u32, i64)>,
    /// Kosten der Suche. Die zweite Fassung lässt auch die Lagen zu, die zu
    /// meiden sind, und kommt erst zum Zug, wenn die erste nichts findet
    /// (RTE-021).
    ///
    /// @relation(RTE-021, scope=function)
    tune: Tune,
    relaxed: Option<Tune>,
    /// Der Kern darf Vias setzen (RK-024).
    ///
    /// @relation(RK-024, scope=function)
    vias: bool,
    /// In der Nachoptimierung: Mehr darf eine Verbindung in der Suche
    /// nicht kosten, und ob sie Vias setzen darf.
    ceiling: Option<(u64, bool)>,
    /// Eingriffstiefe und größte Länge der Kette beim Schieben (RK-054).
    ///
    /// @relation(RK-054, scope=function)
    level: Level,
    shove_depth: u32,
    shove_locked: bool,
    /// Wie viele Netze gerade füreinander weichen.
    depth: u32,
    /// Während eines Schiebens: die Nummer des ersten Stücks, das dabei
    /// entstanden ist.
    txn: Option<usize>,
    /// Herausgenommene Stücke in ihrer Reihenfolge.
    taken: Vec<usize>,
    /// Netze, deren Kupfer verschoben wurde: im ganzen Lauf, und seit ihre
    /// Gruppen zuletzt neu bestimmt wurden.
    moved: BTreeSet<u32>,
    touched: BTreeSet<u32>,
    /// Abgetrennte Pads je Insel beim letzten `refresh` und die Netze,
    /// deren Gruppen sich dadurch geändert haben.
    cut_seen: Vec<BTreeSet<usize>>,
    cut_nets: BTreeSet<u32>,
    /// Netze, deren Kupfer aufgelöst wurde und die neu zu routen sind.
    dissolved: BTreeSet<u32>,
    /// Wie oft ein Netz das Kupfer eines anderen aufgelöst hat (RK-053).
    ///
    /// @relation(RK-053, scope=function)
    ripped: BTreeMap<(u32, u32), u32>,
    /// In diesem Durchgang darf der Kern noch auflösen.
    may_dissolve: bool,
    /// Kosten, ein Stück eines Netzes mit Vorrang aufzulösen (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    priority_rip_cost: u64,
    /// Name und Vorgaben je Netz.
    names: Vec<String>,
    net_params: Vec<Params>,
}

/// Zahl der Gruppen mit Endpunkten.
fn ends(parts: &[Component]) -> usize {
    parts.iter().filter(|c| !c.pads.is_empty()).count()
}

impl<'a> Router<'a> {
    /// Sucht einen Weg von `source` zu einer der anderen Gruppen. Liefert den
    /// Weg und die Gruppe, die er erreicht.
    /// Warum der Lauf jetzt enden soll, wenn er es soll.
    fn stop(&self) -> Option<End> {
        if self.cancel.load(Ordering::Relaxed) {
            Some(End::Cancelled)
        } else if self.deadline.is_some_and(|d| Instant::now() >= d) {
            Some(End::TimeLimit)
        } else {
            None
        }
    }

    /// @relation(RK-022, RK-032, RK-012, RK-050, scope=function)
    fn connect(
        &self,
        params: Params,
        parts: &[Component],
        source: usize,
        skip: &[(usize, BBox)],
    ) -> Result<(Vec<(Pt, usize)>, usize), Stuck> {
        let source_box = anchor_bbox(&parts[source].anchors);
        let all_goals: Vec<Anchor> = parts
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != source)
            .flat_map(|(_, c)| c.anchors.iter().copied())
            .collect();
        let areas: Vec<&Area> = parts
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != source)
            .flat_map(|(_, c)| c.areas.iter())
            .filter(|a| !skip.contains(&(a.layer, a.polygon.bbox())))
            .collect();
        let all_sources = &parts[source].anchors;
        let goals = nearest(all_goals.clone(), all_sources);
        let sources = nearest(all_sources.clone(), &goals);
        let with = |b: BBox, anchors: &[Anchor]| {
            BBox::of_points(anchors.iter().map(|a| a.at)).map_or(b, |other| b.union(other))
        };
        let span = areas.iter().fold(with(source_box, &all_goals), |b, a| {
            b.union(a.polygon.bbox())
        });
        let near = with(source_box, &goals);
        let extent = (near.max.x - near.min.x).max(near.max.y - near.min.y);
        // Beim Schieben weicht Kupfer in der Nähe aus: Die Suche durch
        // verschiebbares Kupfer und die der verdrängten Netze bleiben in
        // einem Fenster, das für den Bogen um ein Hindernis reicht. Sonst
        // kostete jeder Versuch die ganze Platine.
        let nearby = self.world.ghost.is_some() || self.depth > 0;
        let margin = if nearby {
            extent.max(6_000_000)
        } else {
            (extent / 3).max(3_000_000)
        };
        let window = near.expanded(margin);
        // Sind Vias teurer als üblich, lohnt ein weiterer Umweg ohne Via.
        // Die Suche mit Via sieht deshalb entsprechend weiter (RK-022).
        // Es zählt der billigste Typ, den dieses Netz setzen darf.
        let cheapest = (0..3)
            .filter(|&kind| params.via_types[kind].is_some())
            .map(|kind| self.tune.via_costs[kind])
            .min()
            .unwrap_or(self.tune.via_cost);
        let dear = cheapest.saturating_sub(VIA_COST) as i64;
        let via_window = near.expanded(margin + dear);
        let board_window = self
            .world
            .bounds
            .map_or(span, |b| b.union(span))
            .expanded(1_000_000);

        let source_layers = sources.iter().fold(0, |mask, s| mask | s.layers);
        // Liegt eine Fläche des Netzes auf einer anderen Lage, ist das Via
        // zu ihr oft der kürzere Weg als die Leiterbahn zum nächsten Pad
        // (RK-032). Dann entscheidet die Suche mit Via über die Kosten.
        let plane = areas.iter().any(|a| source_layers & 1 << a.layer == 0);
        let same_layer = !plane
            && (goals.iter().any(|g| source_layers & g.layers != 0)
                || areas.iter().any(|a| source_layers & 1 << a.layer != 0));
        let multilayer = self.world.layer_count > 1 && self.vias;
        // Erst ohne Via (RK-012), dann mit, zuletzt auf der ganzen Platine.
        // Der letzte Versuch nimmt alle Anschlusspunkte, nicht nur die nächsten.
        // Nach einem Fehlschlag nur noch die ganze Platine, gründlicher als
        // zuvor (RK-050): Die Versuche im Fenster sind schon gescheitert.
        let level = parts[source].tries.min(MAX_TRIES - 1);
        let mut attempts = Vec::new();
        if let Some((_, vias)) = self.ceiling {
            // Die Obergrenze hält die Suche klein: ein Versuch genügt.
            attempts.push((
                &self.tune,
                board_window,
                multilayer && vias,
                BUDGET_BOARD,
                3 * LOCAL,
                true,
            ));
        } else if level == 0 || nearby {
            if same_layer {
                attempts.push((&self.tune, window, false, BUDGET_WINDOW, LOCAL, false));
            }
            if multilayer {
                attempts.push((&self.tune, via_window, true, BUDGET_WINDOW, LOCAL, false));
            }
        }
        for tune in [Some(&self.tune), self.relaxed.as_ref()]
            .into_iter()
            .flatten()
            .filter(|_| self.ceiling.is_none() && !nearby)
        {
            attempts.push((
                tune,
                board_window,
                multilayer,
                BUDGET_BOARD << level,
                (3 * LOCAL) << level,
                true,
            ));
        }

        let stop = || self.stop().is_some();
        let mut stuck = Stuck::Blocked;
        for (tune, window, allow_via, budget, local, everything) in attempts {
            let (from, to) = if everything {
                (all_sources.as_slice(), all_goals.as_slice())
            } else {
                (sources.as_slice(), goals.as_slice())
            };
            // Ein Ziel, das nur auf gesperrten Lagen liegt, erreicht allein
            // ein Via genau an seiner Stelle. Geht das nicht, würde die
            // Suche die ganze Platine vergeblich absuchen.
            let open = tune.open();
            let to: Vec<Anchor> = to
                .iter()
                .filter(|g| {
                    g.layers & open != 0
                        || (allow_via
                            && (0..self.world.layer_count).any(|on| {
                                g.layers & 1 << on != 0
                                    && (0..self.world.layer_count).any(|other| {
                                        other != on
                                            && self
                                                .world
                                                .via_choice(
                                                    &params,
                                                    &tune.via_costs,
                                                    g.at,
                                                    on,
                                                    other,
                                                )
                                                .is_some()
                                    })
                            }))
                })
                .copied()
                .collect();
            let areas: Vec<&Area> = areas
                .iter()
                .filter(|a| allow_via || open & 1 << a.layer != 0)
                .copied()
                .collect();
            if to.is_empty() && areas.is_empty() {
                continue;
            }
            let to = to.as_slice();
            let mut search = Search::new(
                &self.world,
                tune,
                params,
                from,
                to,
                areas,
                window,
                allow_via,
                local,
            );
            search.ceiling = self.ceiling.map_or(u64::MAX, |(most, _)| most);
            match search.run(from, allow_via, budget, &stop) {
                Outcome::Found(path) => {
                    let mut path = trim(path, all_sources, &all_goals);
                    if params.angles == Angles::Any {
                        path = self.straighten(tune, params, path, all_sources, &all_goals);
                    } else if params.tighten {
                        path = self.tighten(tune, params, path, all_sources, &all_goals);
                    }
                    let (end, layer) = *path.last().expect("ein Weg hat ein Ende");
                    let other = |i: &usize| *i != source;
                    let reached = (0..parts.len())
                        .filter(other)
                        .find(|&i| {
                            parts[i]
                                .anchors
                                .iter()
                                .any(|a| a.at == end && a.layers & 1 << layer != 0)
                        })
                        .or_else(|| {
                            let r = params.width(layer) / 2;
                            (0..parts.len()).filter(other).find(|&i| {
                                parts[i]
                                    .areas
                                    .iter()
                                    .any(|a| a.layer == layer && a.holds(end, r))
                            })
                        })
                        .expect("das Ziel gehört zu einer Gruppe");
                    return Ok((path, reached));
                }
                Outcome::Limit => stuck = Stuck::Limit,
                Outcome::Blocked => {}
                Outcome::Stopped => return Err(Stuck::Stopped),
            }
            if stop() {
                return Err(Stuck::Stopped);
            }
        }
        Err(stuck)
    }

    /// Zieht den Weg gerade (RK-002, beliebige Winkel): Zwischen zwei
    /// Punkten derselben Lage fällt weg, was eine freie gerade Strecke
    /// überbrückt.
    ///
    /// Ein Anschlusspunkt mit fester Austrittsrichtung behält sein erstes
    /// Stück (RK-010). Auf einer Lage mit Vorzugsrichtung bleibt der Weg,
    /// wie die Suche ihn gefunden hat: Dort hat die Richtung Vorrang.
    ///
    /// @relation(RK-002, RK-010, scope=function)
    fn straighten(
        &self,
        tune: &Tune,
        params: Params,
        path: Vec<(Pt, usize)>,
        sources: &[Anchor],
        goals: &[Anchor],
    ) -> Vec<(Pt, usize)> {
        let fixed = |anchors: &[Anchor], (at, layer): (Pt, usize)| {
            let mut here = anchors
                .iter()
                .filter(|a| a.at == at && a.layers & 1 << layer != 0)
                .peekable();
            here.peek().is_some() && here.all(|a| a.dirs != ANY)
        };
        let last = path.len() - 1;
        let (keep_start, keep_end) = (fixed(sources, path[0]), fixed(goals, path[last]));
        let costly: Vec<&Costly> = self
            .world
            .costly
            .iter()
            .filter(|zone| zone.net != params.net)
            .collect();
        let mut out: Vec<(Pt, usize)> = Vec::with_capacity(path.len());
        let mut begin = 0;
        while begin <= last {
            let layer = path[begin].1;
            let mut end = begin;
            while end < last && path[end + 1].1 == layer {
                end += 1;
            }
            let rates = tune.rate[layer];
            let directed = rates[0] != rates[2];
            // Erster und letzter Punkt, zwischen denen gekürzt werden darf.
            let lo = begin + usize::from(keep_start && begin == 0);
            let hi = end - usize::from(keep_end && end == last && end > begin);
            if directed || lo >= hi {
                out.extend_from_slice(&path[begin..=end]);
            } else {
                out.extend_from_slice(&path[begin..=lo]);
                let extra = |a: Pt, b: Pt| {
                    let steps = ((a.x - b.x) as f64).hypot((a.y - b.y) as f64);
                    self.world
                        .zone_extra(&costly, params.half(layer), layer, a, b, steps as u64)
                };
                // Aufschlag des gefundenen Wegs bis zu jedem Punkt.
                let mut paid = vec![0u64; path.len()];
                if !costly.is_empty() {
                    for i in lo + 1..=hi {
                        paid[i] = paid[i - 1] + extra(path[i - 1].0, path[i].0);
                    }
                }
                let mut at = lo;
                while at < hi {
                    let next = (at + 2..=hi)
                        .rev()
                        .find(|&j| {
                            let (a, b) = (path[at].0, path[j].0);
                            // Die Abkürzung darf nicht tiefer durch eine
                            // fremde Fläche führen als der gefundene Weg.
                            let dearer = || extra(a, b) > paid[j] - paid[at];
                            !self.world.segment_blocked(&params, layer, a, b)
                                && (costly.is_empty() || !dearer())
                        })
                        .unwrap_or(at + 1);
                    out.push(path[next]);
                    at = next;
                }
                out.extend_from_slice(&path[hi + 1..=end]);
            }
            begin = end + 1;
        }
        out
    }

    /// Strafft den Weg (RK-056): Zwischen zwei Punkten derselben Lage
    /// ersetzt eine Gerade oder ein einzelner Knick das Stück dazwischen,
    /// wenn das frei ist und nach den Kosten der Suche weniger kostet.
    ///
    /// Die Suche kennt Knoten nur nahe an Hindernissen. Ein Weg kann
    /// deshalb Knicke und Umwege haben, die im freien Feld niemand braucht.
    /// Wie beim Geradeziehen behält ein Anschlusspunkt mit fester
    /// Austrittsrichtung sein erstes Stück (RK-010).
    ///
    /// @relation(RK-056, RK-010, scope=function)
    fn tighten(
        &self,
        tune: &Tune,
        params: Params,
        path: Vec<(Pt, usize)>,
        sources: &[Anchor],
        goals: &[Anchor],
    ) -> Vec<(Pt, usize)> {
        let fixed = |anchors: &[Anchor], (at, layer): (Pt, usize)| {
            let mut here = anchors
                .iter()
                .filter(|a| a.at == at && a.layers & 1 << layer != 0)
                .peekable();
            here.peek().is_some() && here.all(|a| a.dirs != ANY)
        };
        let last = path.len() - 1;
        let (keep_start, keep_end) = (fixed(sources, path[0]), fixed(goals, path[last]));
        let costly: Vec<&Costly> = self
            .world
            .costly
            .iter()
            .filter(|zone| zone.net != params.net)
            .collect();
        let mut out: Vec<(Pt, usize)> = Vec::with_capacity(path.len());
        let mut begin = 0;
        while begin <= last {
            let layer = path[begin].1;
            let mut end = begin;
            while end < last && path[end + 1].1 == layer {
                end += 1;
            }
            let lo = usize::from(keep_start && begin == 0);
            let len = end - begin + 1;
            let hi = len - 1 - usize::from(keep_end && end == last && end > begin);
            let mut run: Vec<Pt> = path[begin..=end].iter().map(|&(at, _)| at).collect();
            if lo < hi {
                // Kosten einer Strecke wie in der Suche, `None` für eine,
                // die die Suche nicht ginge.
                let piece = |a: Pt, b: Pt| -> Option<(u8, u64)> {
                    let k = direction(a, b);
                    if k == NO_DIR || !octilinear(a, b) {
                        return None;
                    }
                    let per = tune.rate[layer][k as usize];
                    if per == 0 || (k % 2 == 1 && params.angles == Angles::Right) {
                        return None;
                    }
                    let steps = (b.x - a.x).abs().max((b.y - a.y).abs()) as u64;
                    let plain = steps * per / 10_000;
                    let extra =
                        self.world
                            .zone_extra(&costly, params.half(layer), layer, a, b, plain);
                    Some((k, plain + extra))
                };
                let bend = |from: u8, to: u8| {
                    let diff = (to + 8 - from) % 8;
                    match diff.min(8 - diff) {
                        0 => Some(0),
                        1 => Some(BEND_45),
                        2 => Some(BEND_90),
                        _ => None,
                    }
                };
                // Kosten des Stücks samt der Knicke zu seinen Nachbarn.
                let chain = |before: Option<u8>, points: &[Pt], after: Option<u8>| {
                    let mut dir = before;
                    let mut sum = 0;
                    for pair in points.windows(2) {
                        let (k, cost) = piece(pair[0], pair[1])?;
                        sum += cost + dir.map_or(Some(0), |d| bend(d, k))?;
                        dir = Some(k);
                    }
                    sum += match (dir, after) {
                        (Some(d), Some(k)) => bend(d, k)?,
                        _ => 0,
                    };
                    Some(sum)
                };
                let free = |points: &[Pt]| {
                    points
                        .windows(2)
                        .all(|w| !self.world.track_blocked(&params, layer, w[0], w[1]))
                };
                let neighbour = |a: Pt, b: Pt| Some(direction(a, b)).filter(|&k| k != NO_DIR);
                // Ein paar Runden reichen: Jede Runde kürzt nur.
                for _ in 0..4 {
                    let mut changed = false;
                    let mut i = lo;
                    while i + 1 < run.len() - (len - 1 - hi).min(run.len() - 1) {
                        let top = run.len() - 1 - (len - 1 - hi);
                        let before = (i > 0).then(|| neighbour(run[i - 1], run[i])).flatten();
                        for j in (i + 2..=top).rev() {
                            let after = (j + 1 < run.len())
                                .then(|| neighbour(run[j], run[j + 1]))
                                .flatten();
                            let Some(old) = chain(before, &run[i..=j], after) else {
                                continue;
                            };
                            let (p, q) = (run[i], run[j]);
                            let (dx, dy) = (q.x - p.x, q.y - p.y);
                            let d = dx.abs().min(dy.abs());
                            let slant = Pt::new(p.x + dx.signum() * d, p.y + dy.signum() * d);
                            let back = Pt::new(q.x - dx.signum() * d, q.y - dy.signum() * d);
                            let corners = [slant, back, Pt::new(q.x, p.y), Pt::new(p.x, q.y)];
                            let direct = [vec![p, q]];
                            let bent = corners
                                .iter()
                                .filter(|&&m| m != p && m != q)
                                .map(|&m| vec![p, m, q]);
                            let better = direct.into_iter().chain(bent).find(|points| {
                                chain(before, points, after).is_some_and(|new| new < old)
                                    && free(points)
                            });
                            if let Some(points) = better {
                                run.splice(i..=j, points);
                                changed = true;
                                break;
                            }
                        }
                        i += 1;
                    }
                    if !changed {
                        break;
                    }
                }
            }
            out.extend(run.into_iter().map(|at| (at, layer)));
            begin = end + 1;
        }
        out
    }

    /// Das Kupfer des Wegs, das die Insel `i` beim Füllen ausspart.
    fn path_copper(&self, params: Params, path: &[(Pt, usize)], i: usize) -> Vec<Copper> {
        let (net, clearance) = self.plane_rules[i];
        if net == params.net {
            return Vec::new();
        }
        let clearance = clearance.max(params.clearance);
        let plane = &self.planes[i];
        path.windows(2)
            .filter_map(|pair| {
                let ((a, la), (b, lb)) = (pair[0], pair[1]);
                let copper = if la != lb {
                    Copper {
                        a,
                        b: a,
                        r: params.via_diameter / 2 + clearance,
                    }
                } else if la == plane.layer {
                    Copper {
                        a,
                        b,
                        r: params.width(la) / 2 + clearance,
                    }
                } else {
                    return None;
                };
                plane.touched_by(&copper).then_some(copper)
            })
            .collect()
    }

    /// Inseln, von denen der Weg Pads abtrennt, die bisher an ihnen hängen.
    fn cuts(&mut self, params: Params, path: &[(Pt, usize)]) -> Vec<usize> {
        (0..self.planes.len())
            .filter(|&i| {
                let copper = self.path_copper(params, path, i);
                if copper.is_empty() {
                    return false;
                }
                let cut = self.planes[i].cut_with(&copper);
                !cut.is_subset(&self.planes[i].cut)
            })
            .collect()
    }

    /// Zerteilt der gefundene Weg eine fremde Kupferfläche, sucht einen
    /// zweiten, der ihre Lage meidet (RK-034). Gibt es keinen, bleibt es
    /// beim ersten: Die Verbindung geht vor, die Insel wird gemeldet.
    ///
    /// @relation(RK-034, scope=function)
    fn spare(
        &mut self,
        job: &Job,
        source: usize,
        found: (Vec<(Pt, usize)>, usize),
        skip: &[(usize, BBox)],
    ) -> (Vec<(Pt, usize)>, usize) {
        let hit = self.cuts(job.params, &found.0);
        if hit.is_empty() {
            return found;
        }
        let mark = self.world.obstacles.len();
        let mut octs = Vec::new();
        for &i in &hit {
            octs.clear();
            area_octs(&self.planes[i].polygon.outline(), &mut octs);
            let layers = 1 << self.planes[i].layer;
            for &oct in &octs {
                self.world.add(Obstacle {
                    oct,
                    layers,
                    net: NO_NET,
                    own: 0,
                    kind: Kind::Keepout {
                        tracks: true,
                        vias: false,
                    },
                });
            }
        }
        let second = self.connect(job.params, &job.parts, source, skip);
        self.world.truncate(mark);
        match second {
            Ok(second) if self.cuts(job.params, &second.0).is_empty() => second,
            _ => found,
        }
    }

    /// Die Insel des eigenen Netzes, in der der Weg endet, wenn schon
    /// gelegtes Kupfer diese Stelle vom Rest der Insel trennt: Lage und
    /// umschließendes Rechteck.
    fn choked(
        &mut self,
        params: Params,
        parts: &[Component],
        path: &[(Pt, usize)],
    ) -> Option<(usize, BBox)> {
        for &(at, layer) in path.first().into_iter().chain(path.last()) {
            // Ein Ende an Kupfer einer Gruppe schließt an dieses Kupfer an,
            // nicht an die Insel um es herum.
            let copper = parts.iter().any(|part| {
                part.anchors
                    .iter()
                    .any(|anchor| anchor.at == at && anchor.layers & (1 << layer) != 0)
            });
            if copper {
                continue;
            }
            let r = params.width(layer) / 2;
            for i in 0..self.planes.len() {
                let plane = &mut self.planes[i];
                if self.plane_rules[i].0 == params.net
                    && plane.layer == layer
                    && plane.polygon.contains(at)
                    && plane.isolated(BBox { min: at, max: at }.expanded(r))
                {
                    return Some((layer, plane.polygon.bbox()));
                }
            }
        }
        None
    }

    /// Endet der Weg in einem abgeschnürten Stück einer Fläche, wäre das
    /// Netz nach dem Füllen nicht verbunden (RK-032, RK-034). Dann sucht der
    /// Kern einen Weg ohne diese Fläche als Ziel. `None`, wenn es keinen gibt.
    ///
    /// @relation(RK-032, RK-034, scope=function)
    fn land(
        &mut self,
        job: &Job,
        source: usize,
        found: (Vec<(Pt, usize)>, usize),
    ) -> Option<(Vec<(Pt, usize)>, usize)> {
        let mut found = found;
        let mut skip = Vec::new();
        // Mehr als ein paar Flächen hat ein Netz selten in Reichweite.
        for _ in 0..4 {
            let Some(area) = self.choked(job.params, &job.parts, &found.0) else {
                return Some(found);
            };
            skip.push(area);
            let next = self.connect(job.params, &job.parts, source, &skip).ok()?;
            // Auch der neue Weg darf keine fremde Fläche zerteilen.
            found = self.spare(job, source, next, &skip);
        }
        self.choked(job.params, &job.parts, &found.0)
            .is_none()
            .then_some(found)
    }

    /// Endet der Weg in einer Insel des eigenen Netzes, hängen die Pads
    /// der verbundenen Gruppe von nun an an ihr (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    fn attach_planes(&mut self, params: Params, path: &[(Pt, usize)], pads: &[usize]) {
        for &(at, layer) in path.first().into_iter().chain(path.last()) {
            let r = params.width(layer) / 2;
            for i in 0..self.planes.len() {
                let plane = &mut self.planes[i];
                if self.plane_rules[i].0 == params.net
                    && plane.layer == layer
                    && plane.polygon.contains(at)
                {
                    plane.attach(pads, BBox { min: at, max: at }.expanded(r));
                }
            }
        }
    }

    /// Merkt sich an den Inseln, was der gelegte Weg von ihnen abtrennt.
    fn mark_planes(&mut self, params: Params, path: &[(Pt, usize)]) {
        for i in 0..self.planes.len() {
            let copper = self.path_copper(params, path, i);
            if !copper.is_empty() {
                self.planes[i].add(&copper);
            }
        }
    }

    /// Trägt den Weg als Leiterbahnen und Vias ein. Liefert die neuen
    /// Anschlusspunkte und die Zahl der Leiterbahnen und Vias.
    fn lay(
        &mut self,
        name: &str,
        params: Params,
        path: &[(Pt, usize)],
    ) -> (Vec<Anchor>, usize, usize, usize) {
        let layer_count = self.world.layer_count;
        let all = range_mask(0, layer_count - 1);
        let first = (self.result.tracks.len(), self.result.vias.len());
        let unit = self.world.begin_unit(
            params.net,
            Origin::New {
                tracks: (first.0, first.0),
                vias: (first.1, first.1),
            },
        );
        self.world.units[unit].pieces = path
            .windows(2)
            .map(|pair| {
                let same = pair[0].1 == pair[1].1;
                (pair[0].0, if same { pair[1].0 } else { pair[0].0 })
            })
            .collect();
        let mut anchors = Vec::new();
        let (mut tracks, mut vias) = (0, 0);
        let mut run: Option<(Pt, Pt, usize)> = None;
        let mut finished: Vec<(Pt, Pt, usize)> = Vec::new();
        for pair in path.windows(2) {
            let ((a, la), (b, lb)) = (pair[0], pair[1]);
            if la != lb {
                finished.extend(run.take());
                vias += 1;
                // Derselbe Typ, den die Suche an dieser Stelle gewählt hat.
                let through = ViaSpec {
                    kind: ViaKind::Through,
                    diameter: params.via_diameter,
                    drill: params.via_drill,
                };
                let (spec, span, _) = self
                    .world
                    .via_choice(&params, &self.tune.via_costs, a, la, lb)
                    .unwrap_or((through, all, 0));
                let (first, last) = match spec.kind {
                    ViaKind::Through => (0, layer_count - 1),
                    ViaKind::Blind | ViaKind::Micro => (la.min(lb), la.max(lb)),
                };
                anchors.push(Anchor {
                    at: a,
                    layers: span,
                    dirs: ANY,
                });
                self.result.vias.push(NewVia {
                    net: name.to_string(),
                    position: a,
                    diameter: spec.diameter,
                    drill: spec.drill,
                    kind: spec.kind,
                    layers: (
                        self.board.layers[first].name.clone(),
                        self.board.layers[last].name.clone(),
                    ),
                });
                self.world.add(Obstacle {
                    oct: Oct::capsule(a, a, spec.diameter / 2 + spec.diameter % 2),
                    layers: span,
                    net: params.net,
                    own: 0,
                    kind: Kind::Copper,
                });
                self.world.add(Obstacle {
                    oct: Oct::capsule(a, a, spec.drill / 2 + spec.drill % 2),
                    layers: span,
                    net: params.net,
                    own: 0,
                    kind: Kind::Hole,
                });
                continue;
            }
            // Nur Stücke derselben Geraden und Richtung verschmelzen.
            let straight = |start: Pt, end: Pt| {
                let (ux, uy) = ((end.x - start.x) as i128, (end.y - start.y) as i128);
                let (vx, vy) = ((b.x - a.x) as i128, (b.y - a.y) as i128);
                ux * vy == uy * vx && ux * vx + uy * vy > 0
            };
            match &mut run {
                Some((start, end, layer)) if *layer == la && straight(*start, *end) => {
                    *end = b;
                }
                _ => {
                    finished.extend(run.take());
                    run = Some((a, b, la));
                }
            }
        }
        finished.extend(run);
        for (start, end, layer) in finished {
            tracks += 1;
            track_anchors(start, end, 1 << layer, &mut anchors);
            self.result.tracks.push(NewTrack {
                net: name.to_string(),
                layer: self.board.layers[layer].name.clone(),
                start,
                end,
                width: params.width(layer),
            });
            let mut octs = Vec::new();
            capsules(start, end, params.half(layer), &mut octs);
            // Von den Stücken einer schrägen Leiterbahn bildet nur etwa
            // jedes Millimeter eines Linien, und die beiden Enden.
            let last = octs.len() - 1;
            for (i, oct) in octs.into_iter().enumerate() {
                let obstacle = Obstacle {
                    oct,
                    layers: 1 << layer,
                    net: params.net,
                    own: 0,
                    kind: Kind::Copper,
                };
                if i % LINE_EVERY == 0 || i == last {
                    self.world.add(obstacle);
                } else {
                    self.world.add_quiet(obstacle);
                }
            }
        }
        self.world.units[unit].origin = Origin::New {
            tracks: (first.0, self.result.tracks.len()),
            vias: (first.1, self.result.vias.len()),
        };
        self.world.end_unit();
        (anchors, tracks, vias, unit)
    }

    /// Legt Stummel an einzelne SMD-Pads, bevor das Routen beginnt.
    ///
    /// Ist die Leiterbahn breiter als das Pad, führt ein Stummel in der
    /// Breite des Pads so weit heraus, bis die volle Breite Platz hat
    /// (RK-011). Lässt die Umgebung nur einen einzigen Austritt zu, belegt
    /// ihn ein Stummel, bevor eine andere Leiterbahn ihn versperrt (RK-015).
    /// Die Stummel entstehen in der Reihenfolge der Netznamen.
    ///
    /// @relation(RK-011, RK-015, scope=function)
    fn stubs(&mut self, jobs: &mut [Job], min_width: i64) {
        let mut order: Vec<usize> = (0..jobs.len()).collect();
        order.sort_by(|&a, &b| jobs[a].name.cmp(&jobs[b].name));
        for j in order {
            if self.stop().is_some() {
                break;
            }
            let job = &mut jobs[j];
            if job.excluded || job.parts.iter().filter(|p| !p.pads.is_empty()).count() < 2 {
                continue;
            }
            for i in 0..job.parts.len() {
                let Some(lone) = job.parts[i].lone else {
                    continue;
                };
                // Auf einer gesperrten Lage liegt kein Stummel, und auf einer,
                // die zu meiden ist, auch nicht: Dort kommt Kupfer nur hin,
                // wenn eine Verbindung es braucht.
                if self.tune.open() & 1 << lone.layer == 0 {
                    continue;
                }
                let wide = job.params;
                let full = wide.width(lone.layer);
                let neck = Some(lone.short().max(min_width)).filter(|&w| w < full);
                let narrow = Params {
                    widths: [neck.unwrap_or(full); MAX_LAYERS],
                    ..wide
                };
                let others: Vec<Pt> = job
                    .parts
                    .iter()
                    .enumerate()
                    .filter(|&(other, _)| other != i)
                    .flat_map(|(_, part)| part.anchors.iter().map(|a| a.at))
                    .collect();
                let layer = lone.layer;
                // Mögliche Stummel: Länge mit Luftlinie zum Rest des Netzes,
                // Anfang und Ende.
                let mut exits: Vec<(u64, Pt, Pt)> = Vec::new();
                let fixed = job.parts[i].anchors.iter().all(|a| a.dirs != ANY);
                for anchor in &job.parts[i].anchors {
                    if anchor.layers & 1 << layer == 0 {
                        continue;
                    }
                    for (k, &(dx, dy)) in DIRS.iter().enumerate() {
                        if anchor.dirs & 1 << k == 0 {
                            continue;
                        }
                        // Mit "nur 90°" läuft auch der Stummel nicht schräg.
                        if wide.angles == Angles::Right && k % 2 == 1 {
                            continue;
                        }
                        let a = anchor.at;
                        let at = |t: i64| Pt::new(a.x + dx * t, a.y + dy * t);
                        let out = lone.exit(a, dx, dy);
                        let end = match neck {
                            Some(_) => {
                                let first = out + full / 2 + MARGIN;
                                (0..)
                                    .map(|n| first + n * NECK_STEP)
                                    .take_while(|&t| {
                                        t <= first + NECK_MAX
                                            && !self.world.track_blocked(&narrow, layer, a, at(t))
                                    })
                                    .map(at)
                                    .find(|&q| !self.world.track_blocked(&wide, layer, q, q))
                            }
                            None => {
                                let q = at(out + wide.clearance + full);
                                (!self.world.track_blocked(&wide, layer, a, q)).then_some(q)
                            }
                        };
                        if let Some(q) = end {
                            let rest = others.iter().map(|&o| octile(q, o)).min().unwrap_or(0);
                            exits.push((octile(a, q) + rest, a, q));
                        }
                    }
                }
                let chosen = match neck {
                    Some(_) => exits
                        .iter()
                        .min_by_key(|&&(score, a, q)| (score, a.x, a.y, q.x, q.y)),
                    None if exits.len() == 1 => exits.first(),
                    // An einem länglichen Pad zählt die Seite, nicht die
                    // Richtung: Ist nur eine schmale Seite frei, geht der
                    // Stummel dort gerade heraus, sonst schräg.
                    None if fixed && exits.iter().all(|e| e.1 == exits[0].1) => exits
                        .iter()
                        .min_by_key(|&&(_, a, q)| (octile(a, q), q.x, q.y)),
                    None => None,
                };
                let Some(&(_, a, q)) = chosen else {
                    continue;
                };
                let path = [(a, layer), (q, layer)];
                self.mark_planes(narrow, &path);
                let (_, tracks, _, _) = self.lay(&job.name, narrow, &path);
                job.tracks += tracks;
                let part = &mut job.parts[i];
                part.anchors = vec![Anchor {
                    at: q,
                    layers: 1 << layer,
                    dirs: ANY,
                }];
                part.lone = None;
            }
        }
    }

    /// Entfernt vom Kern gelegtes Kupfer, das nichts verbindet (RK-025,
    /// RK-058), siehe `sweep_net`.
    ///
    /// @relation(RK-025, RK-058, scope=function)
    fn sweep(&mut self, jobs: &mut [Job]) {
        for job in jobs.iter_mut() {
            if job.tracks + job.vias == 0 {
                continue;
            }
            let swept = sweep_net(self.board, &job.copper, &job.name, &mut self.result);
            job.tracks -= swept.tracks;
            job.vias -= swept.vias;
            // Auch die Flächen vergessen das Kupfer, sonst meldeten sie
            // Pads als abgetrennt, die es nicht sind.
            let vias: Vec<(Pt, Pt)> = swept.cleared_vias.iter().map(|&at| (at, at)).collect();
            for plane in &mut self.planes {
                for &(a, b) in &swept.cleared {
                    plane.remove_within(a, b);
                }
                plane.remove_all(&vias);
            }
        }
    }

    /// Zahl der freien Austritte der engsten Gruppe des Netzes (RK-051):
    /// Von jedem Anschlusspunkt aus zählt jede Lage und jede Richtung, in
    /// der eine Leiterbahn des Netzes ein Stück weit frei laufen kann. Wo
    /// wenig frei ist, gibt es wenige Ausweichmöglichkeiten.
    ///
    /// Gruppen mit einer Kupferfläche zählen nicht: Die Fläche ist von
    /// überall zu erreichen.
    ///
    /// @relation(RK-051, scope=function)
    fn exits(&self, job: &Job) -> u32 {
        let p = job.params;
        let reach = |layers: u32| EXIT_REACH * (p.widest(layers) + p.clearance);
        let open = self.tune.open();
        job.parts
            .iter()
            .filter(|part| !part.pads.is_empty() && part.areas.is_empty())
            .map(|part| {
                let mut free = 0;
                for anchor in &part.anchors {
                    let layers = anchor.layers & open;
                    for layer in (0..32).filter(|l| layers >> l & 1 != 0) {
                        let reach = reach(1 << layer);
                        for (k, &(dx, dy)) in DIRS.iter().enumerate() {
                            let to = Pt::new(anchor.at.x + dx * reach, anchor.at.y + dy * reach);
                            if anchor.dirs >> k & 1 != 0
                                && !self.world.track_blocked(&p, layer, anchor.at, to)
                            {
                                free += 1;
                            }
                        }
                    }
                    if free >= MAX_EXITS {
                        break;
                    }
                }
                free.min(MAX_EXITS)
            })
            .min()
            .unwrap_or(MAX_EXITS)
    }

    /// Verbindet die Gruppen des Netzes, soweit es in diesem Durchgang geht.
    /// Endet vorzeitig, wenn der Lauf enden soll.
    fn route_job(&mut self, job: &mut Job) {
        while !job.complete() && self.stop().is_none() {
            let Some(source) = job.next() else {
                break;
            };
            match self.connect(job.params, &job.parts, source, &[]) {
                Ok(found) => {
                    let found = self.spare(job, source, found, &[]);
                    let Some((path, reached)) = self.land(job, source, found) else {
                        let part = &mut job.parts[source];
                        part.stuck = Some(Stuck::Blocked);
                        part.tries += 1;
                        part.skip = true;
                        continue;
                    };
                    self.commit(job, source, &path, reached);
                }
                // Die Suche ist nicht zu Ende gekommen: kein Fehlschlag.
                Err(Stuck::Stopped) => break,
                Err(stuck) => {
                    // Fremdes Kupfer beiseite schieben, wenn das erlaubt ist.
                    // Hat sich seit dem letzten Versuch nichts geändert,
                    // scheiterte es wieder.
                    let state = (self.world.obstacles.len(), self.taken.len());
                    if job.parts[source].shove_failed != Some(state) && self.shove(job, source) {
                        continue;
                    }
                    // Reicht das nicht, darf fremdes Kupfer ganz weichen.
                    if self.dissolve(job, source) {
                        continue;
                    }
                    if self.stop().is_some() {
                        break;
                    }
                    let part = &mut job.parts[source];
                    part.shove_failed = Some(state);
                    part.stuck = Some(stuck);
                    part.tries += 1;
                    part.skip = true;
                }
            }
        }
    }

    /// Trägt den gefundenen Weg ein und fasst die beiden Gruppen zusammen.
    fn commit(&mut self, job: &mut Job, source: usize, path: &[(Pt, usize)], reached: usize) {
        self.mark_planes(job.params, path);
        let before = (
            self.world.obstacles.len(),
            self.result.tracks.len(),
            self.result.vias.len(),
        );
        let (anchors, t, v, unit) = self.lay(&job.name, job.params, path);
        job.tracks += t;
        job.vias += v;
        job.laid.push(Laid {
            anchors: anchors.clone(),
            tracks: (before.1, self.result.tracks.len()),
            vias: (before.2, self.result.vias.len()),
            dead: false,
            unit,
            path: path.to_vec(),
        });
        let other = job.parts.remove(reached);
        let source = if reached < source { source - 1 } else { source };
        let merged = &mut job.parts[source];
        merged.anchors.extend(other.anchors);
        merged.anchors.extend(anchors);
        merged.pads.extend(other.pads);
        merged.areas.extend(other.areas);
        let pads = merged.pads.clone();
        self.attach_planes(job.params, path, &pads);
        // Die Gruppe ist eine andere geworden: Frühere
        // Fehlschläge zählen für sie nicht mehr.
        merged.stuck = None;
        merged.tries = 0;
    }

    /// Die Platine ohne das Kupfer, das beim Schieben gewichen ist. Mit
    /// `new` kommt dazu, was der Kern gelegt hat. Mit `net` bleibt nur das
    /// Kupfer dieses Netzes, die Pads bleiben alle: Ihre Nummern gelten weiter.
    fn remaining(&self, net: Option<u32>, new: bool) -> Board {
        let name = net.map(|net| self.names[net as usize].as_str());
        let keep = |other: &str| name.is_none_or(|name| name == other);
        let board = self.board;
        let units = &self.world.units;
        let gone = |unit: usize| units.get(unit).is_some_and(|unit| unit.gone.is_some());
        let mut tracks: Vec<crate::model::Track> = board
            .tracks
            .iter()
            .enumerate()
            .filter(|&(i, track)| keep(&track.net) && !gone(i))
            .map(|(_, track)| track.clone())
            .collect();
        let mut vias: Vec<crate::model::Via> = board
            .vias
            .iter()
            .enumerate()
            .filter(|&(i, via)| keep(&via.net) && !gone(board.tracks.len() + i))
            .map(|(_, via)| via.clone())
            .collect();
        if new {
            for unit in units {
                let Origin::New { tracks: t, vias: v } = unit.origin else {
                    continue;
                };
                if unit.gone.is_some() || net.is_some_and(|net| net != unit.net) {
                    continue;
                }
                for i in t.0..t.1 {
                    let track = &self.result.tracks[i];
                    tracks.push(crate::model::Track {
                        id: format!("new-track-{i}"),
                        net: track.net.clone(),
                        layer: track.layer.clone(),
                        start: track.start,
                        end: track.end,
                        width: track.width,
                        ..Default::default()
                    });
                }
                for i in v.0..v.1 {
                    let via = &self.result.vias[i];
                    vias.push(crate::model::Via {
                        id: format!("new-via-{i}"),
                        net: via.net.clone(),
                        position: via.position,
                        diameter: via.diameter,
                        drill: via.drill,
                        layers: via.layers.clone(),
                        locked: false,
                    });
                }
            }
        }
        Board {
            layers: board.layers.clone(),
            rules: board.rules.clone(),
            classes: board.classes.clone(),
            outline: Vec::new(),
            nets: board.nets.clone(),
            components: Vec::new(),
            pads: board.pads.clone(),
            tracks,
            vias,
            zones: board
                .zones
                .iter()
                .filter(|zone| keep(&zone.net))
                .cloned()
                .collect(),
            graphics: board
                .graphics
                .iter()
                .filter(|graphic| keep(&graphic.net))
                .cloned()
                .collect(),
            keepouts: Vec::new(),
        }
    }

    /// Die Gruppen des Netzes nach dem Stand des Laufs.
    fn parts_of(&self, net: u32) -> Vec<Component> {
        self.try_parts_of(net).unwrap_or_default()
    }

    /// Wie `parts_of`, meldet aber, wenn sich der Stand nicht lesen lässt.
    fn try_parts_of(&self, net: u32) -> Result<Vec<Component>, ModelError> {
        let mini = self.remaining(Some(net), true);
        let layers = Layers {
            index: mini
                .layers
                .iter()
                .enumerate()
                .map(|(i, l)| (l.name.as_str(), i))
                .collect(),
        };
        let mut copper = connectivity::collect(&mini)?;
        let Some(items) = copper.remove(&self.names[net as usize]) else {
            return Ok(Vec::new());
        };
        let params = self.net_params[net as usize];
        let items = without_planes(items, &params);
        components(
            &mini,
            &self.group_cut(net, &mini, items),
            &layers,
            &self.world,
            params,
        )
    }

    /// Gruppiert das Kupfer des Netzes. Hat der Lauf Pads von einer Insel
    /// des Netzes abgetrennt, verbindet die Insel nur noch, was an ihrem
    /// Hauptteil hängt: Die abgetrennten Pads sind wieder offen, und der Kern
    /// schließt sie mit einer Leiterbahn an (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    fn group_cut(&self, net: u32, mini: &Board, items: Vec<connectivity::Item>) -> NetCopper {
        let cut: Vec<&Plane> = self
            .planes
            .iter()
            .zip(&self.plane_rules)
            .filter(|(plane, rule)| rule.0 == net && !plane.cut.is_empty())
            .map(|(plane, _)| plane)
            .collect();
        if cut.is_empty() {
            return connectivity::group(items);
        }
        let plane_of = |item: &connectivity::Item| {
            cut.iter()
                .copied()
                .find(|plane| self.is_island(mini, item, plane))
        };
        let (islands, rest): (Vec<_>, Vec<_>) =
            items.into_iter().partition(|item| plane_of(item).is_some());
        let mut copper = connectivity::group(rest);
        for island in islands {
            let plane = plane_of(&island).expect("eben geprüft");
            // Ein Ende im Hauptteil der Insel verbindet mit ihr.
            // Wie beim Anschluss an eine Fläche muss das Ende mit seiner
            // ganzen Breite im Kupfer liegen.
            let lands = |at: Pt, r: i64| {
                plane.polygon.holds_disc(at, (r - FIT_SLACK).max(0))
                    && !plane.isolated_now(BBox { min: at, max: at }.expanded(r))
            };
            let mut merge: BTreeSet<usize> = BTreeSet::new();
            for (item, &group) in copper.items.iter().zip(&copper.group) {
                let joined = match item.source {
                    Source::Pad(i) => plane.pads.contains(&i) && !plane.cut.contains(&i),
                    Source::Track(i) => {
                        let track = &mini.tracks[i];
                        item.touches(&island)
                            && [track.start, track.end]
                                .into_iter()
                                .any(|at| lands(at, track.width / 2))
                    }
                    Source::Via(i) => {
                        let via = &mini.vias[i];
                        item.touches(&island) && lands(via.position, via.diameter / 2)
                    }
                    // Anderes Kupfer des Netzes, das die Insel berührt:
                    // eine weitere Fläche oder Grafik auf Kupfer.
                    Source::Zone(_) | Source::Graphic(_) => item.touches(&island),
                };
                if joined {
                    merge.insert(group);
                }
            }
            let id = merge
                .first()
                .copied()
                .unwrap_or_else(|| copper.group.iter().max().map_or(0, |max| max + 1));
            for group in &mut copper.group {
                if merge.contains(group) {
                    *group = id;
                }
            }
            copper.items.push(island);
            copper.group.push(id);
        }
        copper
    }

    /// Ist das Element die Insel `plane`? Die Fläche muss dieselbe sein:
    /// Zwei Flächen können Inseln mit gleichem Umriss haben.
    fn is_island(&self, mini: &Board, item: &connectivity::Item, plane: &Plane) -> bool {
        let Source::Zone(zone) = item.source else {
            return false;
        };
        mini.zones[zone].id == self.board.zones[plane.zone].id
            && item.island().is_some_and(|(layer, polygon)| {
                layer == plane.layer && polygon.outline() == plane.polygon.outline()
            })
    }

    /// Pads des Netzes, die im Ergebnis des Laufs mit den meisten Pads der
    /// Insel verbunden sind: über die Insel selbst oder über Leiterbahnen.
    fn joined_to(&self, net: u32, plane: &Plane) -> BTreeSet<usize> {
        let name = &self.names[net as usize];
        let mut mini = self.remaining(Some(net), false);
        for (i, track) in self.result.tracks.iter().enumerate() {
            if &track.net == name {
                mini.tracks.push(crate::model::Track {
                    id: format!("new-track-{i}"),
                    net: track.net.clone(),
                    layer: track.layer.clone(),
                    start: track.start,
                    end: track.end,
                    width: track.width,
                    ..Default::default()
                });
            }
        }
        for (i, via) in self.result.vias.iter().enumerate() {
            if &via.net == name {
                mini.vias.push(crate::model::Via {
                    id: format!("new-via-{i}"),
                    net: via.net.clone(),
                    position: via.position,
                    diameter: via.diameter,
                    drill: via.drill,
                    layers: via.layers.clone(),
                    locked: false,
                });
            }
        }
        let Some(items) = connectivity::collect(&mini)
            .ok()
            .and_then(|mut copper| copper.remove(name))
        else {
            return BTreeSet::new();
        };
        let copper = self.group_cut(net, &mini, items);
        // Hauptteil ist die Gruppe mit den meisten Pads der Insel.
        let island = copper
            .items
            .iter()
            .zip(&copper.group)
            .find_map(|(item, group)| self.is_island(&mini, item, plane).then_some(*group));
        let mut count: BTreeMap<usize, usize> = BTreeMap::new();
        for (item, &group) in copper.items.iter().zip(&copper.group) {
            if matches!(item.source, Source::Pad(i) if plane.pads.contains(&i)) {
                *count.entry(group).or_default() += 1;
            }
        }
        let most = count.values().copied().max().unwrap_or(0);
        let mut largest = count.iter().filter(|&(_, &pads)| pads == most);
        let main = match (largest.next(), largest.next()) {
            (Some((&group, _)), None) => group,
            // Gleich große Teile: Hängt keiner an der Insel, gibt es keinen
            // Hauptteil.
            _ => match island.filter(|group| count.get(group) == Some(&most)) {
                Some(group) => group,
                None => return BTreeSet::new(),
            },
        };
        copper
            .items
            .iter()
            .zip(&copper.group)
            .filter(|(_, group)| **group == main)
            .filter_map(|(item, _)| match item.source {
                Source::Pad(i) => Some(i),
                _ => None,
            })
            .collect()
    }

    /// Darf das Stück weichen, wenn ein anderes Netz Platz braucht?
    fn movable(&self, unit: usize) -> bool {
        let unit = &self.world.units[unit];
        unit.gone.is_none()
            && !unit.fixed
            && (!unit.locked || self.shove_locked)
            && !self.world.busy.contains(&unit.net)
    }

    /// Die Leiterbahnen und Vias der Platine, die mit dem Stück eine
    /// Strecke ohne Abzweig bilden: von Pad zu Pad oder bis zur nächsten
    /// Verzweigung. Bliebe nur ein Teil davon liegen, endete er lose.
    fn chain(&self, unit: usize) -> Vec<usize> {
        let board = self.board;
        let units = &self.world.units;
        if matches!(units[unit].origin, Origin::New { .. }) {
            return vec![unit];
        }
        let net = units[unit].net;
        let name = self.names[net as usize].as_str();
        let layer_of = |name: &str| board.layers.iter().position(|l| l.name == name);
        // Lagen und Enden eines Stücks der Platine.
        let shape = |unit: usize| -> Option<(u32, Vec<Pt>)> {
            match units[unit].origin {
                Origin::Track(i) => {
                    let track = &board.tracks[i];
                    Some((1 << layer_of(&track.layer)?, vec![track.start, track.end]))
                }
                Origin::Via(i) => {
                    let via = &board.vias[i];
                    let (a, b) = (layer_of(&via.layers.0)?, layer_of(&via.layers.1)?);
                    Some((range_mask(a.min(b), a.max(b)), vec![via.position]))
                }
                Origin::New { .. } => None,
            }
        };
        let at_pad = |p: Pt, mask: u32| {
            board.pads.iter().any(|pad| {
                pad.net == name
                    && pad.shapes.iter().any(|shape| {
                        layer_of(&shape.layer).is_some_and(|layer| mask & 1 << layer != 0)
                            && BBox::of_points(
                                shape
                                    .polygons
                                    .iter()
                                    .flat_map(|p| p.outline.iter().copied()),
                            )
                            .is_some_and(|bbox| bbox.contains(p))
                    })
            })
        };
        // Kupfer des Netzes, das an dem Punkt anschließt: Stücke der
        // Platine, und ob dort auch neues Kupfer endet.
        let joined = |p: Pt, mask: u32, but: usize| -> (Vec<usize>, bool) {
            let mut found = Vec::new();
            let mut new = false;
            for (i, other) in units.iter().enumerate() {
                if i == but || other.net != net || other.gone.is_some() {
                    continue;
                }
                match other.origin {
                    Origin::New { tracks, vias } => {
                        new |= (tracks.0..tracks.1).any(|t| {
                            let track = &self.result.tracks[t];
                            (track.start == p || track.end == p)
                                && layer_of(&track.layer).is_some_and(|l| mask & 1 << l != 0)
                        }) || (vias.0..vias.1).any(|v| self.result.vias[v].position == p);
                    }
                    _ => {
                        if let Some((layers, points)) = shape(i) {
                            if layers & mask != 0 && points.contains(&p) {
                                found.push(i);
                            }
                        }
                    }
                }
            }
            (found, new)
        };
        let mut chain = vec![unit];
        let mut next = 0;
        while next < chain.len() {
            let here = chain[next];
            next += 1;
            let Some((mask, points)) = shape(here) else {
                continue;
            };
            let via = matches!(units[here].origin, Origin::Via(_));
            for p in points {
                if at_pad(p, mask) {
                    continue;
                }
                let (others, new) = joined(p, mask, here);
                // An einem Via geht es auf zwei Seiten weiter, sonst auf einer.
                let most = if via { 2 } else { 1 };
                if new || others.len() > most {
                    continue;
                }
                for other in others {
                    if self.movable(other) && !chain.contains(&other) {
                        chain.push(other);
                    }
                }
            }
        }
        chain
    }

    /// Bestimmt die Gruppen der Netze neu, deren Kupfer verschoben wurde.
    fn refresh(&mut self, jobs: &mut [Job]) {
        // Trennt neues Kupfer Pads von einer Insel ab oder gibt es sie wieder
        // frei, ändern sich die Gruppen ihres Netzes.
        for (i, plane) in self.planes.iter().enumerate() {
            if self.cut_seen[i] != plane.cut {
                self.cut_seen[i] = plane.cut.clone();
                self.cut_nets.insert(self.plane_rules[i].0);
            }
        }
        for job in jobs {
            if self.cut_nets.remove(&job.params.net) && !self.touched.contains(&job.params.net) {
                job.parts = self.parts_of(job.params.net);
            }
            if self.touched.remove(&job.params.net) {
                job.parts = self.parts_of(job.params.net);
                job.shoved = true;
            }
        }
    }

    /// Schließt das Schieben ab: meldet, was gewichen ist und welche
    /// gesperrten Elemente im Weg sind, und gibt den Netzen für das
    /// Aufräumen ihr verbliebenes Kupfer.
    ///
    /// @relation(RTE-035, scope=function)
    fn finish_shoving(&mut self, jobs: &mut [Job]) -> Vec<(String, Vec<connectivity::Item>)> {
        if self.level == Level::None {
            return Vec::new();
        }
        let board = self.board;
        // Gesperrtes, das einer offenen Verbindung im Weg ist (RTE-035).
        if !self.shove_locked && self.stop().is_none() {
            let mut locked: BTreeSet<usize> = BTreeSet::new();
            for job in jobs.iter().filter(|job| !job.excluded && !job.complete()) {
                for source in 0..job.parts.len() {
                    if job.parts[source].pads.is_empty() {
                        continue;
                    }
                    self.world.ghost = Some(Ghost {
                        floor: self.world.units.len(),
                        locked: true,
                        cost: SHOVE_COST,
                        dear: SHOVE_COST,
                    });
                    let mut hit = Vec::new();
                    if let Ok((path, _)) = self.connect(job.params, &job.parts, source, &[]) {
                        for pair in path.windows(2) {
                            let ((a, la), (b, lb)) = (pair[0], pair[1]);
                            let (layer, b) = if la == lb { (Some(la), b) } else { (None, a) };
                            let span =
                                self.world
                                    .via_span(&job.params, &self.tune.via_costs, a, la, lb);
                            self.world
                                .soft_hits(&job.params, layer, span, a, b, &mut hit);
                        }
                    }
                    self.world.ghost = None;
                    locked.extend(
                        hit.iter()
                            .map(|&unit| unit as usize)
                            .filter(|&unit| self.world.units[unit].locked),
                    );
                }
            }
            for unit in locked {
                match self.world.units[unit].origin {
                    Origin::Track(i) => self.result.locked_in_way.push(board.tracks[i].id.clone()),
                    Origin::Via(i) => self.result.locked_in_way.push(board.vias[i].id.clone()),
                    Origin::New { .. } => {}
                }
            }
        }
        if self.moved.is_empty() {
            return Vec::new();
        }
        for unit in &self.world.units {
            match (unit.gone.is_some(), unit.origin) {
                (true, Origin::Track(i)) => {
                    self.result.removed_tracks.push(board.tracks[i].id.clone())
                }
                (true, Origin::Via(i)) => self.result.removed_vias.push(board.vias[i].id.clone()),
                _ => {}
            }
        }
        self.result.shoved = self
            .moved
            .iter()
            .map(|&net| self.names[net as usize].clone())
            .collect();
        self.result.shoved.sort();
        // Das Aufräumen misst an dem Kupfer der Platine, das noch liegt.
        let rest = self.remaining(None, false);
        let mut copper = connectivity::collect(&rest).unwrap_or_default();
        for job in jobs.iter_mut() {
            job.copper = without_planes(copper.remove(&job.name).unwrap_or_default(), &job.params);
        }
        // Verdrängte Netze, die der Lauf nicht routet, räumt er selbst auf.
        self.result
            .shoved
            .iter()
            .filter_map(|name| Some((name.clone(), copper.remove(name)?)))
            .collect()
    }

    /// Räumt die verdrängten Netze auf, die der Lauf nicht routet. Erst
    /// nach `drop_dead`: Das Aufräumen rückt das Ergebnis zusammen.
    fn sweep_guests(&mut self, guests: Vec<(String, Vec<connectivity::Item>)>) {
        for (name, items) in guests {
            let swept = sweep_net(self.board, &items, &name, &mut self.result);
            let vias: Vec<(Pt, Pt)> = swept.cleared_vias.iter().map(|&at| (at, at)).collect();
            for plane in &mut self.planes {
                for &(a, b) in &swept.cleared {
                    plane.remove_within(a, b);
                }
                plane.remove_all(&vias);
            }
        }
    }

    /// Die Längenvorgabe des Netzes ist nach dem Stand des Laufs erfüllt
    /// (RTE-031). Ohne Vorgabe gilt sie als erfüllt.
    ///
    /// @relation(RTE-031, scope=function)
    fn length_ok(&self, net: u32) -> bool {
        let name = &self.names[net as usize];
        let Some(spec) = self
            .board
            .nets
            .iter()
            .find(|n| &n.name == name)
            .and_then(|n| n.spec.length.as_ref())
        else {
            return true;
        };
        let mini = self.remaining(Some(net), true);
        // Die Länge kommt vom Kupfer selbst: Ein Bogen zählt mit seinem Weg.
        let length: f64 = connectivity::collect(&mini)
            .ok()
            .and_then(|mut copper| copper.remove(name))
            .unwrap_or_default()
            .iter()
            .map(|item| item.length)
            .sum::<f64>()
            + via_heights(&mini, name) as f64;
        spec.min.is_none_or(|min| length >= min as f64)
            && spec.max.is_none_or(|max| length <= max as f64)
    }

    /// Der Weg der Gruppe durch Kupfer anderer Netze, das weichen darf, und
    /// die Stücke, die er trifft. Auch er schont Kupferflächen wie jeder
    /// andere Weg (RK-032, RK-034): Zerteilte er eine fremde Fläche oder
    /// endete er in einem abgeschnürten Stück der eigenen, sucht der Kern
    /// einen zweiten. `None`, wenn es keinen brauchbaren Weg gibt.
    ///
    /// @relation(RK-032, RK-034, scope=function)
    #[allow(clippy::type_complexity)]
    fn ghost_path(
        &mut self,
        job: &Job,
        source: usize,
        ghost: Ghost,
    ) -> Option<(Vec<(Pt, usize)>, usize, Vec<u32>)> {
        self.world.ghost = Some(ghost);
        let found = self
            .connect(job.params, &job.parts, source, &[])
            .ok()
            .map(|found| self.spare(job, source, found, &[]))
            .and_then(|found| self.land(job, source, found));
        let mut hit = Vec::new();
        if let Some((path, _)) = &found {
            for pair in path.windows(2) {
                let ((a, la), (b, lb)) = (pair[0], pair[1]);
                let layer = (la == lb).then_some(la);
                let span = self
                    .world
                    .via_span(&job.params, &self.tune.via_costs, a, la, lb);
                self.world.soft_hits(
                    &job.params,
                    layer,
                    span,
                    a,
                    if la == lb { b } else { a },
                    &mut hit,
                );
            }
        }
        self.world.ghost = None;
        found.map(|(path, reached)| (path, reached, hit))
    }

    /// Stufe "schieben" (RTE-031, RK-054): Findet die Gruppe keinen Weg,
    /// sucht der Kern einen durch verschiebbares Kupfer anderer Netze, nimmt
    /// heraus, was im Weg ist, legt die Verbindung und verbindet die
    /// verdrängten Netze sofort wieder. Brauchen sie selbst Platz, darf
    /// weiteres Kupfer weichen, bis die Kette `shove_depth` lang ist. Gelingt
    /// nicht alles, bleibt alles, wie es war.
    ///
    /// @relation(RTE-031, RK-054, scope=function)
    fn shove(&mut self, job: &mut Job, source: usize) -> bool {
        if self.level == Level::None || self.ceiling.is_some() || self.depth >= self.shove_depth {
            return false;
        }
        let outer = self.txn.is_none();
        let floor = *self.txn.get_or_insert(self.world.units.len());
        let marks = (
            self.world.obstacles.len(),
            self.result.tracks.len(),
            self.result.vias.len(),
            self.taken.len(),
            job.laid.len(),
        );
        // Jede Stufe der Kette nimmt für sich zurück, was ihr misslingt.
        let (planes, moved, touched, parts, counts) = (
            self.planes.clone(),
            self.moved.clone(),
            self.touched.clone(),
            job.parts.clone(),
            (job.tracks, job.vias),
        );
        self.world.busy.push(job.params.net);
        let done = self.shove_aside(job, source, floor);
        self.world.busy.pop();
        if outer {
            self.txn = None;
        }
        if !done {
            for &unit in self.taken[marks.3..].iter().rev() {
                self.world.put_back(unit);
            }
            self.taken.truncate(marks.3);
            self.world.truncate(marks.0);
            self.result.tracks.truncate(marks.1);
            self.result.vias.truncate(marks.2);
            self.planes = planes;
            self.moved = moved;
            self.touched = touched;
            job.parts = parts;
            job.laid.truncate(marks.4);
            (job.tracks, job.vias) = counts;
        }
        done
    }

    fn shove_aside(&mut self, job: &mut Job, source: usize, floor: usize) -> bool {
        let ghost = Ghost {
            floor,
            locked: self.shove_locked,
            cost: SHOVE_COST,
            dear: SHOVE_COST,
        };
        let Some((path, reached, hit)) = self.ghost_path(job, source, ghost) else {
            return false;
        };
        let mut kill: Vec<usize> = Vec::new();
        for unit in hit {
            for unit in self.chain(unit as usize) {
                if !kill.contains(&unit) {
                    kill.push(unit);
                }
            }
        }
        let mut nets: Vec<u32> = kill
            .iter()
            .map(|&unit| self.world.units[unit].net)
            .collect();
        nets.sort_unstable();
        nets.dedup();
        let before: Vec<Vec<Component>> = nets.iter().map(|&net| self.parts_of(net)).collect();
        let mark = self.taken.len();
        for &unit in &kill {
            self.world.take(unit);
            self.taken.push(unit);
            let pieces = std::mem::take(&mut self.world.units[unit].pieces);
            for plane in &mut self.planes {
                plane.remove_all(&pieces);
            }
            self.world.units[unit].pieces = pieces;
        }
        self.take_loose(&nets, mark);
        self.commit(job, source, &path, reached);
        for (&net, before) in nets.iter().zip(&before) {
            self.moved.insert(net);
            self.touched.insert(net);
            // Nur wieder verbinden, was vorher zusammenhing: Was dem Netz
            // sonst noch fehlt, ist nicht Sache dieses Schritts.
            for old in before.iter().filter(|old| !old.pads.is_empty()) {
                let parts: Vec<Component> = self
                    .parts_of(net)
                    .into_iter()
                    .filter(|part| part.pads.first().is_some_and(|pad| old.pads.contains(pad)))
                    .collect();
                if parts.len() < 2 {
                    continue;
                }
                let mut guest = Job {
                    name: self.names[net as usize].clone(),
                    params: self.net_params[net as usize],
                    parts,
                    tracks: 0,
                    vias: 0,
                    priority: false,
                    excluded: false,
                    copper: Vec::new(),
                    base: Vec::new(),
                    laid: Vec::new(),
                    shoved: true,
                };
                self.world.busy.push(net);
                self.depth += 1;
                self.route_job(&mut guest);
                self.depth -= 1;
                self.world.busy.pop();
                if ends(&guest.parts) > 1 {
                    return false;
                }
            }
            if !self.length_ok(net) {
                return false;
            }
        }
        true
    }

    /// Stufe "auflösen" (RTE-032): Findet die Gruppe auch mit Schieben
    /// keinen Weg, nimmt der Kern das Kupfer anderer Netze heraus, das im
    /// Weg ist, und legt die Verbindung. Die betroffenen Netze routet er in
    /// den folgenden Durchgängen neu (RTE-034). Ein Stück zu entfernen
    /// kostet von Durchgang zu Durchgang mehr (RK-052): Anfangs findet sich
    /// schnell eine grobe Lösung, später bleibt Fertiges eher liegen.
    ///
    /// @relation(RTE-031, RTE-032, RTE-034, RK-052, RK-053, scope=function)
    fn dissolve(&mut self, job: &mut Job, source: usize) -> bool {
        if self.level != Level::Dissolve
            || !self.may_dissolve
            || self.ceiling.is_some()
            || self.txn.is_some()
            || self.depth > 0
        {
            return false;
        }
        let ghost = Ghost {
            floor: self.world.units.len(),
            locked: self.shove_locked,
            cost: rip_cost(self.result.passes),
            dear: self
                .priority_rip_cost
                .saturating_mul(self.result.passes.max(1) as u64)
                .min(MAX_VIA_COST),
        };
        // Ein Netz mit Längenvorgabe bleibt liegen (RTE-031): Neu geroutet
        // hätte es eine andere Länge, und die prüft hier niemand.
        let spared = self.world.busy.len();
        let limited: Vec<u32> = self
            .board
            .nets
            .iter()
            .filter(|net| net.spec.length.is_some())
            .filter_map(|net| self.names.iter().position(|name| name == &net.name))
            .map(|net| net as u32)
            .collect();
        self.world.busy.extend(limited);
        self.world.busy.push(job.params.net);
        let mut found = self.ghost_path(job, source, ghost);
        // Träfe der Weg ein Netz mit Vorrang, sucht der Kern einen, der
        // diese Netze liegen lässt (RK-042): Die erste Suche ohne Via
        // kennt den Umweg über eine andere Lage nicht.
        let dear = |router: &Router, hit: &[u32]| {
            hit.iter().any(|&unit| {
                router
                    .world
                    .priority
                    .contains(&router.world.units[unit as usize].net)
            })
        };
        if ghost.dear > ghost.cost && found.as_ref().is_some_and(|(_, _, hit)| dear(self, hit)) {
            let mark = self.world.busy.len();
            let spared: Vec<u32> = self.world.priority.iter().copied().collect();
            self.world.busy.extend(spared);
            // Der Umweg gilt nur, solange er nicht mehr kostet als der Weg
            // durch das Netz mit Vorrang samt dessen Aufschlag.
            let total = |router: &Router, path: &[(Pt, usize)], hit: &[u32]| {
                let rip = hit
                    .iter()
                    .map(|&unit| {
                        let net = router.world.units[unit as usize].net;
                        if router.world.priority.contains(&net) {
                            ghost.dear
                        } else {
                            ghost.cost
                        }
                    })
                    .fold(0, u64::saturating_add);
                router
                    .price(job.params, path)
                    .map(|price| price.saturating_add(rip))
            };
            if let Some(second) = self.ghost_path(job, source, ghost) {
                let first = found
                    .as_ref()
                    .and_then(|(path, _, hit)| total(self, path, hit));
                let other = total(self, &second.0, &second.2);
                if first.zip(other).is_none_or(|(first, other)| other <= first) {
                    found = Some(second);
                }
            }
            self.world.busy.truncate(mark);
        }
        self.world.busy.truncate(spared);
        let Some((path, reached, hit)) = found else {
            return false;
        };
        let mut kill: Vec<usize> = Vec::new();
        for unit in hit {
            for unit in self.chain(unit as usize) {
                if !kill.contains(&unit) {
                    kill.push(unit);
                }
            }
        }
        let mut nets: Vec<u32> = kill
            .iter()
            .map(|&unit| self.world.units[unit].net)
            .collect();
        nets.sort_unstable();
        nets.dedup();
        let mark = self.taken.len();
        for &unit in &kill {
            self.world.take(unit);
            self.taken.push(unit);
            let pieces = std::mem::take(&mut self.world.units[unit].pieces);
            for plane in &mut self.planes {
                plane.remove_all(&pieces);
            }
            self.world.units[unit].pieces = pieces;
        }
        self.take_loose(&nets, mark);
        self.commit(job, source, &path, reached);
        let own = job.params.net;
        for net in nets {
            self.moved.insert(net);
            self.touched.insert(net);
            self.dissolved.insert(net);
            let count = self.ripped.entry((own, net)).or_insert(0);
            *count += 1;
            // Lösen sich zwei Netze wiederholt gegenseitig auf, darf das
            // andere dieses nicht mehr auflösen (RK-053).
            if *count >= 2 && self.ripped.contains_key(&(net, own)) {
                self.world.banned.insert((net, own));
            }
        }
        true
    }

    /// Nimmt die Leiterbahnen der Platine mit heraus, die an dem Gewichenen
    /// hingen und nun lose enden: Der Ersatz schließt irgendwo an ihr Netz
    /// an, nicht an dieses Ende. `mark` nennt, ab wo `taken` zu diesem
    /// Schritt gehört.
    fn take_loose(&mut self, nets: &[u32], mark: usize) {
        let board = self.board;
        for &net in nets {
            let name = self.names[net as usize].clone();
            // Soll der Lauf enden, nimmt der Aufrufer den Schritt zurück.
            while self.stop().is_none() {
                let mini = self.remaining(Some(net), true);
                let Ok(mut copper) = connectivity::collect(&mini) else {
                    break;
                };
                let items = copper.remove(&name).unwrap_or_default();
                // Wo in diesem Schritt Kupfer gewichen ist.
                let mut holes: Vec<(Pt, Pt)> = Vec::new();
                for &unit in &self.taken[mark..] {
                    match self.world.units[unit].origin {
                        Origin::Track(i) => {
                            holes.push((board.tracks[i].start, board.tracks[i].end))
                        }
                        Origin::Via(i) => {
                            holes.push((board.vias[i].position, board.vias[i].position))
                        }
                        Origin::New { tracks, vias } => {
                            holes.extend(
                                self.result.tracks[tracks.0..tracks.1]
                                    .iter()
                                    .map(|t| (t.start, t.end)),
                            );
                            holes.extend(
                                self.result.vias[vias.0..vias.1]
                                    .iter()
                                    .map(|v| (v.position, v.position)),
                            );
                        }
                    }
                }
                let loose = (0..board.tracks.len()).find(|&i| {
                    let track = &board.tracks[i];
                    if self.world.units[i].net != net || !self.movable(i) {
                        return false;
                    }
                    let Some(layer) = board.layers.iter().position(|l| l.name == track.layer)
                    else {
                        return false;
                    };
                    let own = mini.tracks.iter().position(|t| t.id == track.id);
                    [track.start, track.end].into_iter().any(|p| {
                        holes
                            .iter()
                            .any(|&(a, b)| point_near_segment(p, a, b, track.width))
                            && !items.iter().any(|item| {
                                Some(item.source) != own.map(connectivity::Source::Track)
                                    && item.holds(p, layer)
                            })
                    })
                });
                // Ein Via, an dem nur noch auf einer Lage etwas anschließt.
                let loose = loose.or_else(|| {
                    (0..board.vias.len()).find_map(|i| {
                        let via = &board.vias[i];
                        let unit = board.tracks.len() + i;
                        if self.world.units[unit].net != net || !self.movable(unit) {
                            return None;
                        }
                        let at = via.position;
                        if !holes
                            .iter()
                            .any(|&(a, b)| point_near_segment(at, a, b, via.diameter))
                        {
                            return None;
                        }
                        let own = mini.vias.iter().position(|v| v.id == via.id);
                        let joined = (0..board.layers.len())
                            .filter(|&layer| {
                                items.iter().any(|item| {
                                    Some(item.source) != own.map(connectivity::Source::Via)
                                        && item.holds(at, layer)
                                })
                            })
                            .take(2)
                            .count();
                        (joined < 2).then_some(unit)
                    })
                });
                let Some(unit) = loose else {
                    break;
                };
                self.world.take(unit);
                self.taken.push(unit);
            }
        }
    }

    /// Was die Verbindung in der Suche kostet: Länge, Vias, Knicke und die
    /// Aufschläge der Einstellungen. `None`, wenn die Suche sie so nicht
    /// ginge, etwa über eine Lage, die zu meiden ist.
    fn price(&self, params: Params, path: &[(Pt, usize)]) -> Option<u64> {
        let costly: Vec<&Costly> = self
            .world
            .costly
            .iter()
            .filter(|zone| zone.net != params.net)
            .collect();
        let mut sum = 0;
        let mut before: Option<(u8, usize)> = None;
        for pair in path.windows(2) {
            let ((a, la), (b, lb)) = (pair[0], pair[1]);
            if la != lb {
                // Der Typ, den die Suche an dieser Stelle wählt (RK-022).
                // Liegt die Verbindung schon, passt dort kein weiteres Via:
                // Dann zählt das durchgehende.
                sum += self
                    .world
                    .via_choice(&params, &self.tune.via_costs, a, la, lb)
                    .map_or(self.tune.via_costs[0], |(_, _, cost)| cost);
                before = None;
                continue;
            }
            let k = direction(a, b);
            let plain = if k != NO_DIR && octilinear(a, b) {
                let per = self.tune.rate[la][k as usize];
                if per == 0 {
                    return None;
                }
                (b.x - a.x).abs().max((b.y - a.y).abs()) as u64 * per / 10_000
            } else {
                // Freie Winkel: die Länge zum Satz der Lage.
                let per = self.tune.rate[la].iter().copied().max().unwrap_or(0);
                if per == 0 {
                    return None;
                }
                a.dist(b) as u64 * per / 10_000
            };
            sum += plain
                + self
                    .world
                    .zone_extra(&costly, params.half(la), la, a, b, plain);
            if let Some((d, layer)) = before.filter(|&(d, _)| d != k) {
                let diff = (k + 8 - d) % 8;
                sum += if layer == la && diff.min(8 - diff) == 1 {
                    BEND_45
                } else {
                    BEND_90
                };
            }
            before = Some((k, la));
        }
        Some(sum)
    }

    /// Nimmt das Kupfer eines Wegs aus den Flächen, die es sich gemerkt haben.
    fn unmark_planes(&mut self, path: &[(Pt, usize)]) {
        let pieces: Vec<(Pt, Pt)> = path
            .windows(2)
            .map(|pair| {
                (
                    pair[0].0,
                    if pair[0].1 == pair[1].1 {
                        pair[1].0
                    } else {
                        pair[0].0
                    },
                )
            })
            .collect();
        for plane in &mut self.planes {
            plane.remove_all(&pieces);
        }
    }

    /// Legt jede Verbindung des Netzes einzeln neu, während alles andere
    /// liegen bleibt (RK-057). Die neue bleibt nur, wenn sie weniger kostet,
    /// nicht mehr Verbindungen offen sind und keine Kupferfläche mehr Pads
    /// verliert. Sonst kommt die alte zurück. Meldet, ob etwas besser wurde.
    ///
    /// @relation(RK-057, scope=function)
    fn improve(&mut self, job: &mut Job) -> bool {
        let ends = |parts: &[Component]| parts.iter().filter(|c| !c.pads.is_empty()).count();
        let mut improved = false;
        for k in 0..job.laid.len() {
            if self.stop().is_some() {
                break;
            }
            // Als die Verbindung entstand, war sie die günstigste. Besser
            // kann sie nur werden, wo seither Kupfer des Netzes dazukam.
            if job.laid[k].dead || !job.laid[k + 1..].iter().any(|later| !later.dead) {
                continue;
            }
            let Some(parts) = regroup(job, k) else {
                continue;
            };
            let open = ends(&job.parts);
            let Some(price) = self.price(job.params, &job.laid[k].path) else {
                continue;
            };
            // Kürzer als die Luftlinie zwischen den beiden Teilen wird sie nie.
            if let [a, b] = &parts[..] {
                let gap = a
                    .anchors
                    .iter()
                    .flat_map(|p| b.anchors.iter().map(move |q| octile(p.at, q.at)))
                    .min()
                    .unwrap_or(0);
                if gap + MIN_GAIN > price {
                    continue;
                }
            }
            // Die Verbindung herausnehmen.
            let unit = job.laid[k].unit;
            self.world.take(unit);
            let planes: Vec<_> = self.planes.iter().map(|p| p.state()).collect();
            let path = std::mem::take(&mut job.laid[k].path);
            self.unmark_planes(&path);
            let parts = std::mem::replace(&mut job.parts, parts);
            let marks = (
                self.world.obstacles.len(),
                self.result.tracks.len(),
                self.result.vias.len(),
                job.laid.len(),
            );
            let counts = (job.tracks, job.vias);
            // Vias nur, wo schon eines war: Es sollen nicht mehr werden.
            let vias = path.windows(2).any(|pair| pair[0].1 != pair[1].1);
            self.ceiling = Some((price, vias));
            self.route_job(job);
            self.ceiling = None;
            let after = job.laid[marks.3..]
                .iter()
                .map(|laid| self.price(job.params, &laid.path))
                .sum::<Option<u64>>();
            let better = self.stop().is_none()
                && ends(&job.parts) <= open
                // Keine Kupferfläche verliert ein Pad, das vorher an ihr
                // hing, und es werden nicht mehr Vias.
                && self
                    .planes
                    .iter()
                    .zip(&planes)
                    .all(|(plane, before)| plane.cut.is_subset(&before.cut))
                && job.vias - counts.1 <= job.laid[k].vias.1 - job.laid[k].vias.0
                && after.is_some_and(|after| after + MIN_GAIN <= price);
            if better {
                let old = &mut job.laid[k];
                old.dead = true;
                job.tracks -= old.tracks.1 - old.tracks.0;
                job.vias -= old.vias.1 - old.vias.0;
                improved = true;
            } else {
                job.laid.truncate(marks.3);
                self.world.truncate(marks.0);
                self.result.tracks.truncate(marks.1);
                self.result.vias.truncate(marks.2);
                (job.tracks, job.vias) = counts;
                self.world.put_back(unit);
                for (plane, state) in self.planes.iter_mut().zip(planes) {
                    plane.restore(state);
                }
                job.parts = parts;
                job.laid[k].path = path;
            }
        }
        improved
    }

    /// Nimmt aus dem Ergebnis, was der Kern gelegt und wieder
    /// herausgenommen hat.
    fn drop_dead(&mut self) {
        let (mut tracks, mut vias) = (Vec::new(), Vec::new());
        for unit in &self.world.units {
            if let (Some(_), Origin::New { tracks: t, vias: v }) = (&unit.gone, unit.origin) {
                tracks.push(t);
                vias.push(v);
            }
        }
        let gone = |ranges: &[(usize, usize)], i: usize| ranges.iter().any(|r| r.0 <= i && i < r.1);
        let mut i = 0;
        self.result.tracks.retain(|_| {
            i += 1;
            !gone(&tracks, i - 1)
        });
        let mut i = 0;
        self.result.vias.retain(|_| {
            i += 1;
            !gone(&vias, i - 1)
        });
    }

    fn report(&self, job: &Job) -> NetReport {
        let parts = &job.parts;
        // Jede übrige Gruppe meldet ihre kürzeste Luftlinie zu einer Gruppe davor.
        let mut open = Vec::new();
        for (i, part) in parts.iter().enumerate().skip(1) {
            let pair = part
                .pads
                .iter()
                .flat_map(|&a| {
                    parts[..i]
                        .iter()
                        .flat_map(|c| c.pads.iter())
                        .map(move |&b| (a, b))
                })
                .min_by_key(|&(a, b)| {
                    (
                        self.board.pads[a]
                            .position
                            .dist2(self.board.pads[b].position),
                        a,
                        b,
                    )
                });
            if let Some((a, b)) = pair {
                open.push(OpenConnection {
                    from: pad_ref(self.board, b),
                    to: pad_ref(self.board, a),
                });
            }
        }
        NetReport {
            name: job.name.clone(),
            found: true,
            complete: job.complete(),
            search_limit: job.search_limit(),
            tracks: job.tracks,
            vias: job.vias,
            open,
            excluded: job.excluded,
        }
    }
}

/// Routet die genannten Netze mit den Vorgaben für die Einstellungen und
/// ohne Abbruch. Siehe `route_nets_with`.
pub fn route_nets(board: &Board, names: &[String]) -> Result<RouteResult, ModelError> {
    let cancel = AtomicBool::new(false);
    route_nets_with(
        board,
        names,
        &Options::default(),
        Control {
            cancel: &cancel,
            progress: &mut |_| {},
        },
    )
}

/// Routet die genannten Netze. Vorhandenes Kupfer bleibt unverändert
/// (RTE-001) und wird mitbenutzt (RTE-002).
///
/// Der Kern legt die Reihenfolge selbst fest (RK-051): zuerst die Netze mit
/// kurzen Verbindungen und wenigen freien Austritten an ihren Anschlüssen
/// (Länge mal `EXIT_BASE` plus Austritte). Sie haben die wenigsten
/// Ausweichmöglichkeiten, und sie versperren den anderen am wenigsten.
/// Zuletzt entscheidet der Name, damit die Reihenfolge der Eingabe das
/// Ergebnis nicht ändert (RK-075).
///
/// Was in einem Durchgang offen bleibt, versucht der nächste gründlicher
/// (RK-050). Der Lauf endet nach RK-070.
///
/// Die Stufe "auflösen" kann einen Lauf auch verschlechtern: Was sie
/// auflöst, bekommt sie nicht immer wieder verbunden. Der Kern routet
/// deshalb zuerst mit "schieben" und löst nur auf, wenn dabei etwas offen
/// bleibt (RK-071).
///
/// Bleibt danach etwas offen, wiederholt der Kern das Routing mit
/// geänderten Einstellungen (RK-059), siehe `Fallback`. Von allen Läufen
/// gilt der beste: der insgesamt weniger offen lässt, oder bei den
/// gewählten Netzen weniger und insgesamt nicht mehr.
///
/// Abstandsverletzungen, die die Platine schon enthält, meldet das
/// Ergebnis getrennt (RK-074).
///
/// @relation(RTE-001, RTE-002, RK-051, RK-075, RK-050, RK-070, RK-071, RK-059, RK-074, scope=function)
pub fn route_nets_with(
    board: &Board,
    names: &[String],
    options: &Options,
    control: Control,
) -> Result<RouteResult, ModelError> {
    let start = Instant::now();
    // Das Zeitlimit gilt für alle Läufe zusammen.
    let rest = |ms: Option<u64>| ms.map(|ms| ms.saturating_sub(start.elapsed().as_millis() as u64));
    // Offene Verbindungen: bei den gewählten Netzen und insgesamt. Die
    // gewählten stehen in der Meldung vorn.
    let open = |result: &RouteResult| -> (usize, usize) {
        let count = |nets: &[NetReport]| -> usize {
            nets.iter()
                .filter(|net| !net.excluded)
                .map(|net| net.open.len())
                .sum()
        };
        let asked = names.len().min(result.nets.len());
        (count(&result.nets[..asked]), count(&result.nets))
    };
    let better = |new: &RouteResult, old: &RouteResult| {
        let (new, old) = (open(new), open(old));
        new.1 < old.1 || (new.0 < old.0 && new.1 <= old.1)
    };
    let over = |result: &RouteResult| matches!(result.end, End::Cancelled | End::TimeLimit);
    let Control { cancel, progress } = control;
    let mut attempt = 0;
    // Netze, die in einem der Läufe offen geblieben sind. Sie sammeln sich
    // über die Läufe: Sonst fiele eine Wiederholung auf die Reihenfolge
    // zurück, die schon gescheitert ist.
    let mut failed: BTreeSet<String> = BTreeSet::new();
    // Netze, für die ein Lauf Kupfer verlegt hat.
    let mut routed: BTreeSet<String> = BTreeSet::new();
    let mut best: Option<RouteResult> = None;
    // Die Läufe der Reihe nach: die eingestellte Stufe (bei "auflösen"
    // zuerst "schieben"), dann die Ausweichstrategien.
    let gentle = (options.level == Level::Dissolve).then_some(Level::Shove);
    let regular = gentle
        .into_iter()
        .chain([options.level])
        .map(|level| (level, None));
    let fallbacks = FALLBACKS
        .iter()
        .take(options.fallback_runs as usize)
        .map(|&fallback| (options.level, Some(fallback)));
    for (level, fallback) in regular.chain(fallbacks) {
        let mut run = Options {
            level,
            time_limit_ms: rest(options.time_limit_ms),
            ..options.clone()
        };
        let first = match fallback {
            None => BTreeSet::new(),
            Some(fallback) => {
                // Eine Strategie, die an diesem Lauf nichts ändert, brächte
                // dasselbe Ergebnis noch einmal.
                // Die Reihenfolge ändert sich nur, wenn der Kern auch
                // Netze routet, die nicht offen geblieben sind.
                let reorders = routed.iter().any(|name| !failed.contains(name));
                if !fallback.apply(&mut run, reorders) {
                    continue;
                }
                failed.clone()
            }
        };
        attempt += 1;
        let result = route_once(
            board,
            names,
            &run,
            Plan { attempt, first },
            Control {
                cancel,
                progress: &mut *progress,
            },
            &default_stages(),
        )?;
        routed.extend(
            result
                .nets
                .iter()
                .filter(|net| net.tracks + net.vias > 0)
                .map(|net| net.name.clone()),
        );
        failed.extend(
            result
                .nets
                .iter()
                .filter(|net| !net.complete && !net.excluded)
                .map(|net| net.name.clone()),
        );
        let stopped = over(&result).then_some(result.end);
        best = Some(match best {
            Some(old) if !better(&result, &old) => old,
            _ => result,
        });
        let best = best.as_mut().expect("eben gesetzt");
        best.attempts = attempt;
        if let Some(end) = stopped {
            // Der Abbruch gilt für den ganzen Lauf, auch wenn ein früheres
            // Ergebnis bleibt. Dessen Netze sind alle zu Ende geroutet.
            if best.end != End::Complete && best.end != end {
                best.end = end;
                best.active = None;
            }
            break;
        }
        if best.end == End::Complete {
            break;
        }
    }
    let mut best = best.expect("mindestens ein Lauf");
    // Was schon vor dem Routen gegen die Abstände verstieß (RK-074).
    let nets = net_params(board);
    let copper = connectivity::collect(board)?;
    best.existing_violations = crate::violations::existing(board, &copper, |net| {
        nets.ids
            .get(net)
            .map_or(0, |&id| nets.params[id as usize].clearance)
    });
    Ok(best)
}

/// Eine Ausweichstrategie (RK-059): Was ein Wiederholungslauf anders macht
/// als der Lauf mit den Einstellungen des Nutzers.
///
/// @relation(RK-059, scope=function)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fallback {
    /// Die Netze, die bisher offen geblieben sind, kommen zuerst an die
    /// Reihe: Sie finden die Platine so frei vor, wie es geht.
    FailedFirst,
    /// Zusätzlich gelten die Vorzugsrichtungen der Lagen nicht, und ein Via
    /// kostet die Hälfte: Die Wege werden kürzer und versperren weniger.
    Relaxed,
}

/// Die Ausweichstrategien in der Reihenfolge, in der der Kern sie versucht.
const FALLBACKS: [Fallback; 2] = [Fallback::FailedFirst, Fallback::Relaxed];

impl Fallback {
    /// Stellt den Lauf ein. `false`, wenn die Strategie an ihm nichts
    /// ändern würde.
    fn apply(self, run: &mut Options, reorders: bool) -> bool {
        match self {
            Fallback::FailedFirst => reorders,
            Fallback::Relaxed => {
                let directed = run
                    .layers
                    .iter()
                    .any(|layer| layer.direction != Direction::None);
                for layer in &mut run.layers {
                    layer.direction = Direction::None;
                }
                let before = (run.vias.cost, run.vias.blind_cost, run.vias.micro_cost);
                run.vias.cost /= 2;
                run.vias.blind_cost = run.vias.blind_cost.map(|cost| cost / 2);
                run.vias.micro_cost = run.vias.micro_cost.map(|cost| cost / 2);
                let cheaper = before != (run.vias.cost, run.vias.blind_cost, run.vias.micro_cost);
                directed || (run.vias.allowed && cheaper)
            }
        }
    }
}

/// Was ein Lauf von `route_nets_with` vorgibt.
#[derive(Default)]
struct Plan {
    /// Nummer des Laufs, ab 1.
    attempt: u32,
    /// Netze, die vor allen anderen an die Reihe kommen (RK-059).
    first: BTreeSet<String>,
}

/// Das Netz gehört zu einer der genannten Netzklassen. Ohne Klasse zählt
/// es zu `Default`.
fn in_classes(board: &Board, classes: &[String], name: &str) -> bool {
    let class = board
        .nets
        .iter()
        .find(|net| net.name == name)
        .and_then(|net| net.class.as_deref())
        .unwrap_or("Default");
    classes.iter().any(|c| c == class)
}

/// Ein Lauf mit genau der Eingriffstiefe der Einstellungen.
///
/// @relation(RK-033, RK-055, RTE-034, RK-042, RK-057, scope=function)
fn route_once<'a>(
    board: &'a Board,
    names: &[String],
    options: &'a Options,
    plan: Plan,
    control: Control<'a>,
    stages: &[Box<dyn Stage>],
) -> Result<RouteResult, ModelError> {
    connectivity::check_layers(board)?;
    let layers = Layers {
        index: board
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| (l.name.as_str(), i))
            .collect(),
    };
    // Das Zeitlimit gilt für den ganzen Lauf, auch für die Vorbereitung.
    let deadline = options
        .time_limit_ms
        .map(|ms| Instant::now() + Duration::from_millis(ms));
    let nets = net_params(board);
    let mut world = build_world(board, &nets, &layers)?;
    world.via_in_pad = options.vias.in_pad;
    let mut usage = vec![Usage::Normal; board.layers.len()];
    let mut direction = vec![Direction::None; board.layers.len()];
    for layer in &options.layers {
        let i = layers.get(&layer.name, "options.layers")?;
        usage[i] = layer.usage;
        direction[i] = layer.direction;
    }
    let count = board.layers.len();
    // Typen, die die Platine nicht erlaubt, zählen nicht zur unteren
    // Schranke der Suche: Sie kosten so viel wie das durchgehende Via.
    let dearer = options.vias.cost.saturating_add(options.vias.cost / 2);
    let kind_cost = |allowed: bool, cost: Option<u64>| {
        if allowed {
            cost.unwrap_or(dearer)
        } else {
            options.vias.cost
        }
    };
    let via_costs = [
        options.vias.cost,
        kind_cost(board.rules.allow_blind_buried_vias, options.vias.blind_cost),
        kind_cost(board.rules.allow_microvias, options.vias.micro_cost),
    ];
    let class_of = |name: &str| {
        board
            .nets
            .iter()
            .find(|net| net.name == name)
            .and_then(|net| net.class.as_deref())
            .unwrap_or("Default")
    };
    let listed = |classes: &[String], name: &str| in_classes(board, classes, name);
    let mut copper = connectivity::collect(board)?;
    let planes = planes::planes(board, &copper);
    let plane_rules: Vec<(u32, i64)> = planes
        .iter()
        .map(|plane| {
            let zone = &board.zones[plane.zone];
            let id = nets.ids.get(&zone.net).copied();
            let class = id.map_or(0, |id| nets.params[id as usize].clearance);
            let clearance = zone.clearance.unwrap_or(0).max(class);
            (
                id.unwrap_or(NO_NET),
                clearance.max(board.rules.min_clearance),
            )
        })
        .collect();
    // Die Anteile der Kosten (ARCH-012): Lagen, Vorzugsrichtung und fremde
    // Kupferflächen mit Aufschlag (RK-033).
    let foreign = ForeignPlanes {
        board,
        planes: &planes,
        rules: &plane_rules,
        zones: &options.zones,
    };
    let layer_usage = |relaxed| LayerUsage {
        usage: &usage,
        relaxed,
    };
    let preferred = PreferredDirection {
        direction: &direction,
    };
    let tune = {
        let terms: [&dyn CostTerm; 3] = [&layer_usage(false), &preferred, &foreign];
        for term in terms {
            world.costly.extend(term.areas());
        }
        Tune::from_terms(count, via_costs, &terms)
    };
    let relaxed = usage.contains(&Usage::Avoid).then(|| {
        let terms: [&dyn CostTerm; 3] = [&layer_usage(true), &preferred, &foreign];
        Tune::from_terms(count, via_costs, &terms)
    });
    // Fremde Flächen, die der Nutzer zum Hindernis erklärt hat (RK-033).
    let mut octs = Vec::new();
    for (plane, &(net, _)) in planes.iter().zip(&plane_rules) {
        if foreign.cost(plane).extra().is_none() {
            octs.clear();
            // Was die Füllung ausspart, bleibt frei.
            let polygon = &plane.polygon;
            area_octs_with_holes(&polygon.outline(), polygon.hole_edges(), &mut octs);
            for &oct in &octs {
                world.add(Obstacle {
                    oct,
                    layers: 1 << plane.layer,
                    net,
                    own: 0,
                    kind: Kind::Plane,
                });
            }
        }
    }
    // Name und Vorgaben je Netz, auch für Netze, die nur weichen müssen.
    let mut net_names = vec![String::new(); nets.params.len()];
    for (name, &id) in &nets.ids {
        net_names[id as usize] = name.clone();
    }
    let params_of = |name: &str, id: u32| Params {
        angles: options
            .net_angles
            .get(name)
            .or_else(|| options.class_angles.get(class_of(name)))
            .copied()
            .unwrap_or(options.angles),
        tighten: !listed(&options.loose_classes, name),
        plane_loops: listed(&options.loop_classes, name),
        ..nets.params[id as usize]
    };
    let net_params: Vec<Params> = net_names
        .iter()
        .enumerate()
        .map(|(id, name)| params_of(name, id as u32))
        .collect();
    world.priority = net_names
        .iter()
        .enumerate()
        .filter(|(_, name)| !name.is_empty() && listed(&options.priority_classes, name))
        .map(|(id, _)| id as u32)
        .collect();
    world.held = net_names
        .iter()
        .enumerate()
        .filter(|(_, name)| {
            board
                .nets
                .iter()
                .any(|net| &net.name == *name && net.spec.fixed)
        })
        .map(|(id, _)| id as u32)
        .collect();
    // Was beim Schieben liegen bleibt (RK-055): geschützte und
    // ausgeschlossene Netzklassen, Paare und Netze ohne gültiges Via.
    for unit in &mut world.units {
        let Some(name) = net_names.get(unit.net as usize) else {
            continue;
        };
        let params = &net_params[unit.net as usize];
        let pair = board.nets.iter().any(|net| {
            (&net.name == name && net.spec.pair.is_some()) || net.spec.pair.as_ref() == Some(name)
        });
        let held = board
            .nets
            .iter()
            .any(|net| &net.name == name && net.spec.fixed);
        unit.fixed |= pair
            || held
            || listed(&options.fixed_classes, name)
            || listed(&options.exclude_classes, name)
            || params.via_drill >= params.via_diameter;
    }
    let plane_count = planes.len();
    let router = Router {
        board,
        world,
        result: RouteResult::default(),
        cancel: control.cancel,
        deadline,
        planes,
        plane_rules,
        tune,
        relaxed,
        vias: options.vias.allowed,
        ceiling: None,
        level: options.level,
        shove_depth: options.shove_depth,
        shove_locked: options.shove_locked,
        depth: 0,
        txn: None,
        taken: Vec::new(),
        moved: BTreeSet::new(),
        touched: BTreeSet::new(),
        cut_seen: vec![BTreeSet::new(); plane_count],
        cut_nets: BTreeSet::new(),
        dissolved: BTreeSet::new(),
        ripped: BTreeMap::new(),
        may_dissolve: false,
        priority_rip_cost: options.priority_rip_cost,
        names: net_names,
        net_params,
    };
    // Je Name der Eingabe ein Netz zum Routen oder gleich seine Meldung.
    let mut jobs: Vec<Job> = Vec::new();
    let mut slots: Vec<Result<usize, NetReport>> = Vec::new();
    for name in names {
        let slot = match (copper.remove(name), nets.ids.get(name)) {
            (Some(items), Some(&id)) if !board.layers.is_empty() => {
                let params = router.net_params[id as usize];
                if params.via_drill >= params.via_diameter {
                    return Err(ModelError::InvalidVia {
                        net: name.clone(),
                        diameter: params.via_diameter,
                        drill: params.via_drill,
                    });
                }
                let net = connectivity::group(without_planes(items, &params));
                jobs.push(Job {
                    name: name.clone(),
                    params,
                    parts: components(board, &net, &layers, &router.world, params)?,
                    copper: net.items,
                    base: Vec::new(),
                    laid: Vec::new(),
                    shoved: false,
                    tracks: 0,
                    vias: 0,
                    priority: listed(&options.priority_classes, name),
                    excluded: listed(&options.exclude_classes, name),
                });
                Ok(jobs.len() - 1)
            }
            _ => Err(NetReport {
                name: name.clone(),
                // Ein Netz ohne Kupfer hat nichts zu verbinden. Ein Name, den
                // die Platine nicht kennt, ist dagegen nicht geroutet.
                found: nets.ids.contains_key(name),
                complete: nets.ids.contains_key(name),
                search_limit: false,
                tracks: 0,
                vias: 0,
                open: Vec::new(),
                excluded: false,
            }),
        };
        slots.push(slot);
    }

    let mut run = Run {
        board,
        options,
        plan,
        router,
        jobs,
        slots,
        asked: 0,
        total: 0,
        end: None,
        progress: control.progress,
    };
    // Nach Abschnitten geordnet, innerhalb eines Abschnitts in der
    // Reihenfolge der Liste.
    let mut order: Vec<&dyn Stage> = stages.iter().map(|stage| stage.as_ref()).collect();
    order.sort_by_key(|stage| stage.phase());
    let mut prepared = false;
    for stage in order {
        if !prepared && stage.phase() > Phase::Prepare {
            run.snapshot();
            prepared = true;
        }
        stage.run(&mut run)?;
    }
    Ok(run.router.result)
}

/// Der Stand eines Laufs, den die Stufen miteinander teilen (ARCH-012).
///
/// @relation(ARCH-012, scope=function)
struct Run<'a> {
    board: &'a Board,
    options: &'a Options,
    plan: Plan,
    router: Router<'a>,
    /// Die Netze des Laufs: erst die gewählten, dann die, die der Kern von
    /// sich aus neu routen musste.
    jobs: Vec<Job>,
    /// Je Name der Eingabe sein Netz in `jobs` oder gleich seine Meldung.
    slots: Vec<Result<usize, NetReport>>,
    /// Zahl der gewählten Netze in `jobs`.
    asked: usize,
    /// Zahl der Netze für die Meldung zum Stand.
    total: usize,
    /// Warum die Wegsuche geendet hat, solange nicht alles verbunden ist.
    end: Option<End>,
    progress: &'a mut dyn FnMut(&Progress),
}

impl Run<'_> {
    /// Hält nach der Vorbereitung fest, womit die Wegsuche beginnt: den
    /// Stand jedes Netzes und die Zahl der Netze. Erst nach allen Stufen
    /// der Vorbereitung, damit auch eine neue Stufe dort noch etwas ändern
    /// kann.
    fn snapshot(&mut self) {
        for job in &mut self.jobs {
            job.base = job.parts.clone();
        }
        self.total = self.jobs.iter().filter(|job| !job.excluded).count();
        self.asked = self.jobs.len();
    }
}

/// Abschnitt des Ablaufs, zu dem eine Stufe gehört (ARCH-012). Die Stufen
/// laufen in dieser Reihenfolge.
///
/// @relation(ARCH-012, scope=function)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    /// Vor der Wegsuche: Was jedes Netz mitbringt und braucht.
    Prepare,
    /// Verbindungen herstellen.
    Search,
    /// Das Ergebnis verbessern und aufräumen. Hierher gehören später
    /// Mäander für den Längenabgleich.
    Post,
    /// Das Ergebnis prüfen und melden. Hierher gehört später die Prüfung
    /// der Schutzbeschaltung.
    Check,
}

/// Eine Stufe des Ablaufs (ARCH-012). Jede Stufe arbeitet nur auf dem
/// gemeinsamen Stand des Laufs: Eine neue Stufe kommt in die Liste von
/// `default_stages`, ohne dass sich die anderen ändern.
///
/// @relation(ARCH-012, ARCH-009, scope=function)
trait Stage {
    fn phase(&self) -> Phase;
    fn run(&self, run: &mut Run) -> Result<(), ModelError>;
}

/// Die Stufen des Kerns in der Reihenfolge, in der sie laufen.
///
/// @relation(ARCH-012, scope=function)
fn default_stages() -> Vec<Box<dyn Stage>> {
    vec![
        Box::new(Stubs),
        Box::new(Passes),
        Box::new(Optimize),
        Box::new(Tidy),
        Box::new(Report),
        Box::new(ZoneCheck),
    ]
}

/// Vorbereitung: Stummel vor den Pads, die sie brauchen (RK-011, RK-012).
struct Stubs;

impl Stage for Stubs {
    fn phase(&self) -> Phase {
        Phase::Prepare
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let board = run.board;
        let Run { router, jobs, .. } = run;
        router.stubs(jobs, board.rules.min_track_width);
        Ok(())
    }
}

/// Wegsuche in Durchgängen (RK-050), mit Schieben und Auflösen.
struct Passes;

impl Stage for Passes {
    fn phase(&self) -> Phase {
        Phase::Search
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let (board, options) = (run.board, run.options);
        let Run {
            plan,
            router,
            jobs,
            total,
            end,
            progress,
            ..
        } = run;
        let mut stagnant = 0;
        while end.is_none() {
            // Aufgelöste Netze, die nicht gewählt waren, routet der Kern
            // selbst neu (RTE-034).
            // Ebenso Netze, von deren Fläche der Lauf Pads abgetrennt hat:
            // Die Lücke hat der Kern gerissen, also schließt er sie (RK-034).
            let mut reopened: BTreeSet<u32> = router.dissolved.iter().copied().collect();
            reopened.extend(
                router
                    .planes
                    .iter()
                    .zip(&router.plane_rules)
                    .filter(|(plane, _)| !plane.cut.is_empty())
                    .map(|(_, rule)| rule.0),
            );
            for net in reopened {
                let name = &router.names[net as usize];
                // Ausgeschlossene Netze bleiben, wie sie sind: Ihre
                // abgetrennten Pads meldet der Kern nur.
                if !router.dissolved.contains(&net)
                    && in_classes(board, &options.exclude_classes, name)
                {
                    continue;
                }
                if jobs.iter().any(|job| &job.name == name) {
                    continue;
                }
                let rest = router.remaining(Some(net), false);
                // Ließe sich der Stand nicht lesen, gälte das Netz als fertig,
                // obwohl ihm Kupfer fehlt: Der Lauf endet mit dem Fehler.
                let copper = connectivity::collect(&rest)?
                    .remove(name)
                    .unwrap_or_default();
                jobs.push(Job {
                    name: name.clone(),
                    params: router.net_params[net as usize],
                    parts: router.try_parts_of(net)?,
                    copper,
                    base: Vec::new(),
                    laid: Vec::new(),
                    shoved: true,
                    tracks: 0,
                    vias: 0,
                    priority: in_classes(board, &options.priority_classes, name),
                    excluded: false,
                });
                *total += 1;
            }
            // Im letzten Durchgang löst der Kern nichts mehr auf: Was er
            // auflöste, könnte er nicht mehr neu routen.
            router.may_dissolve = router.result.passes + 1 < options.max_passes;
            router.refresh(jobs);
            for part in jobs.iter_mut().flat_map(|job| job.parts.iter_mut()) {
                part.skip = false;
            }
            // Netze mit Vorrang zuerst (RK-042), dann die bisher gescheiterten
            // (RK-059), dann die mit wenigen Ausweichmöglichkeiten (RK-051).
            let mut order: Vec<((bool, bool, u64), usize)> = jobs
                .iter()
                .enumerate()
                .filter(|(_, job)| job.open())
                .map(|(i, job)| {
                    let later = !plan.first.contains(&job.name);
                    // Die Länge zählt, gewichtet mit den freien Austritten.
                    let weight = EXIT_BASE + u64::from(router.exits(job));
                    let key = (!job.priority, later, job.gap(board) * weight);
                    (key, i)
                })
                .collect();
            if order.is_empty() {
                *end = Some(End::Passes);
                break;
            }
            if router.result.passes >= options.max_passes {
                *end = Some(End::Passes);
                break;
            }
            if router.result.passes > 0 && stagnant >= options.stagnation_passes.max(1) {
                *end = Some(End::Stagnation);
                break;
            }
            order.sort_by(|a, b| (a.0, &jobs[a.1].name).cmp(&(b.0, &jobs[b.1].name)));
            router.result.passes += 1;
            let mut improved = false;
            for (index, &(_, i)) in order.iter().enumerate() {
                if let Some(reason) = router.stop() {
                    *end = Some(reason);
                    break;
                }
                progress(&Progress {
                    attempt: plan.attempt,
                    pass: router.result.passes,
                    net: &jobs[i].name,
                    index: index + 1,
                    count: order.len(),
                    complete: jobs
                        .iter()
                        .filter(|job| !job.excluded && job.complete())
                        .count(),
                    total: *total,
                    optimizing: false,
                });
                router.refresh(jobs);
                let job = &mut jobs[i];
                let before = job.parts.len();
                router.route_job(job);
                improved |= job.parts.len() < before;
                if let Some(reason) = router.stop() {
                    if !job.complete() {
                        router.result.active = Some(job.name.clone());
                    }
                    *end = Some(reason);
                    break;
                }
            }
            stagnant = if improved { 0 } else { stagnant + 1 };
        }
        Ok(())
    }
}

/// Nachbearbeitung: die Nachoptimierung (RK-057).
struct Optimize;

impl Stage for Optimize {
    fn phase(&self) -> Phase {
        Phase::Post
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let options = run.options;
        let Run {
            plan,
            router,
            jobs,
            total,
            progress,
            ..
        } = run;
        router.refresh(jobs);
        // Nachoptimierung (RK-057): solange sie etwas verbessert.
        for _ in 0..options.optimize_passes {
            let mut improved = false;
            // In der Reihenfolge der Namen, damit die der Eingabe nichts ändert.
            let mut order: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].improvable()).collect();
            order.sort_by(|&a, &b| jobs[a].name.cmp(&jobs[b].name));
            let count = order.len();
            for (index, i) in order.into_iter().enumerate() {
                if router.stop().is_some() {
                    break;
                }
                let index = index + 1;
                progress(&Progress {
                    attempt: plan.attempt,
                    pass: router.result.passes,
                    net: &jobs[i].name,
                    index,
                    count,
                    complete: jobs
                        .iter()
                        .filter(|job| !job.excluded && job.complete())
                        .count(),
                    total: *total,
                    optimizing: true,
                });
                improved |= router.improve(&mut jobs[i]);
            }
            if !improved || router.stop().is_some() {
                break;
            }
        }
        Ok(())
    }
}

/// Nachbearbeitung: Aufräumen. Verschobene Netze abschließen, Reste und
/// unbenutzte Stummel entfernen.
struct Tidy;

impl Stage for Tidy {
    fn phase(&self) -> Phase {
        Phase::Post
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let Run { router, jobs, .. } = run;
        let guests = router.finish_shoving(jobs);
        router.drop_dead();
        router.sweep_guests(guests);
        for job in jobs.iter_mut() {
            job.tracks = router
                .result
                .tracks
                .iter()
                .filter(|t| t.net == job.name)
                .count();
            job.vias = router
                .result
                .vias
                .iter()
                .filter(|v| v.net == job.name)
                .count();
        }
        router.sweep(jobs);
        for (net, count) in split_at_short_branches(&mut router.result) {
            if let Some(job) = jobs.iter_mut().find(|job| job.name == net) {
                job.tracks += count;
            }
        }
        Ok(())
    }
}

/// Prüfung: der Stand jedes Netzes und das Ende des Laufs.
struct Report;

impl Stage for Report {
    fn phase(&self) -> Phase {
        Phase::Check
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let Run {
            router,
            jobs,
            slots,
            asked,
            end,
            ..
        } = run;
        router.result.nets = std::mem::take(slots)
            .into_iter()
            .map(|slot| match slot {
                Ok(i) => router.report(&jobs[i]),
                Err(report) => report,
            })
            .collect();
        // Auch was der Kern von sich aus neu routen musste, meldet er.
        for job in &jobs[*asked..] {
            let report = router.report(job);
            router.result.nets.push(report);
        }
        // Genannt wird, wessen Kupfer der Platine gewichen ist. Was der Lauf
        // selbst gelegt und wieder aufgelöst hat, ist nur ein Zwischenstand.
        router.result.dissolved = router
            .dissolved
            .iter()
            .filter(|&&net| {
                router.world.units.iter().any(|unit| {
                    unit.net == net
                        && unit.gone.is_some()
                        && !matches!(unit.origin, Origin::New { .. })
                })
            })
            .map(|&net| router.names[net as usize].clone())
            .collect();
        router.result.dissolved.sort();
        // Ist alles verbunden, zählt das, auch wenn im selben Augenblick ein
        // Abbruch oder das Zeitlimit kam. Ein Name, den die Platine nicht
        // kennt, ist nicht verbunden.
        router.result.end = if router
            .result
            .nets
            .iter()
            .all(|net| net.complete || net.excluded)
        {
            router.result.active = None;
            End::Complete
        } else {
            end.unwrap_or(End::Passes)
        };
        Ok(())
    }
}

/// Prüfung: Kupferflächen, die das neue Kupfer kreuzt oder zerteilt
/// (RK-032, RK-034).
struct ZoneCheck;

impl Stage for ZoneCheck {
    fn phase(&self) -> Phase {
        Phase::Check
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let board = run.board;
        let router = &mut run.router;
        router.result.crossed_zones = crossed_zones(board, &router.result);
        router.result.cut_zones = router
            .planes
            .iter()
            .zip(&router.plane_rules)
            .filter(|(plane, _)| !plane.cut.is_empty())
            .filter_map(|(plane, rule)| {
                // Abgetrennte Pads, die inzwischen eine Leiterbahn mit dem
                // Hauptteil der Insel verbindet, sind kein Hinweis mehr.
                let joined = router.joined_to(rule.0, plane);
                let pads: Vec<_> = plane
                    .cut
                    .iter()
                    .filter(|pad| !joined.contains(pad))
                    .map(|&pad| pad_ref(board, pad))
                    .collect();
                let zone = &board.zones[plane.zone];
                (!pads.is_empty()).then(|| CutZone {
                    net: zone.net.clone(),
                    zone: if zone.name.is_empty() {
                        zone.id.clone()
                    } else {
                        zone.name.clone()
                    },
                    layer: board.layers[plane.layer].name.clone(),
                    pads,
                })
            })
            .collect();
        Ok(())
    }
}

fn crossed_zones(board: &Board, result: &RouteResult) -> Vec<String> {
    let mut crossed = std::collections::BTreeSet::new();
    for zone in &board.zones {
        if zone.net.is_empty() || crossed.contains(&zone.net) {
            continue;
        }
        let hit = zone.fills.iter().any(|fill| {
            let islands: Vec<Polygon> = fill
                .polygons
                .iter()
                .filter_map(|p| {
                    let mut rings = vec![p.outline.clone()];
                    rings.extend(p.holes.iter().cloned());
                    Polygon::new(&rings)
                })
                .collect();
            let tracks = result
                .tracks
                .iter()
                .filter(|t| t.net != zone.net && t.layer == fill.layer)
                .any(|t| {
                    islands
                        .iter()
                        .any(|i| i.near_segment(t.start, t.end, t.width / 2))
                });
            // Ein durchgehendes Via trifft jede Lage.
            tracks
                || result.vias.iter().filter(|v| v.net != zone.net).any(|v| {
                    islands
                        .iter()
                        .any(|i| i.intersects_circle(v.position, v.diameter / 2))
                })
        });
        if hit {
            crossed.insert(zone.net.clone());
        }
    }
    crossed.into_iter().collect()
}

/// Die Höhe der Vias eines Netzes für die Leitungslänge (RTE-031), wie
/// KiCad sie zählt: je Via der Abstand zwischen der obersten und der
/// untersten Lage, auf der eine Leiterbahn des Netzes am Via endet, das
/// Kupfer beider Lagen eingeschlossen. Ohne Angaben zum Lagenaufbau 0.
///
/// @relation(RTE-031, scope=function)
pub fn via_heights(board: &Board, net: &str) -> i64 {
    let index = |name: &str| board.layers.iter().position(|layer| layer.name == name);
    let mut sum = 0;
    for via in board.vias.iter().filter(|via| via.net == net) {
        let (Some(first), Some(last)) = (index(&via.layers.0), index(&via.layers.1)) else {
            continue;
        };
        let (first, last) = (first.min(last), first.max(last));
        let touched = board
            .tracks
            .iter()
            .filter(|track| track.net == net)
            .filter(|track| track.start == via.position || track.end == via.position)
            .filter_map(|track| index(&track.layer))
            .filter(|layer| (first..=last).contains(layer));
        let (mut upper, mut lower) = (usize::MAX, 0);
        for layer in touched {
            upper = upper.min(layer);
            lower = lower.max(layer);
        }
        if upper >= lower {
            continue;
        }
        if let (Some(top), Some(bottom)) = (board.layers[upper].top, board.layers[lower].bottom) {
            sum += (bottom - top).max(0);
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MM: i64 = 1_000_000;

    fn pad(id: &str, x: i64, y: i64, layer: &str) -> serde_json::Value {
        let h = MM / 2;
        json!({
            "id": id, "net": "A", "component": id, "number": "1", "position": [x, y],
            "shapes": [{"layer": layer, "polygons": [{"outline": [
                [x - h, y - h], [x + h, y - h], [x + h, y + h], [x - h, y + h]
            ]}]}]
        })
    }

    fn board(pads: Vec<serde_json::Value>, tracks: serde_json::Value) -> Board {
        serde_json::from_value(json!({
            "layers": [{"name": "F.Cu"}, {"name": "B.Cu"}],
            "classes": [{"name": "Default", "clearance": 200_000, "track_width": 250_000,
                         "via_diameter": 600_000, "via_drill": 300_000}],
            "nets": [{"name": "A", "class": "Default"}],
            "pads": pads,
            "tracks": tracks,
        }))
        .expect("eine gültige Platine")
    }

    fn track(layer: &str, a: (i64, i64), b: (i64, i64)) -> NewTrack {
        NewTrack {
            net: "A".into(),
            layer: layer.into(),
            start: Pt::new(a.0 * MM, a.1 * MM),
            end: Pt::new(b.0 * MM, b.1 * MM),
            width: 250_000,
        }
    }

    fn via(x: i64, y: i64) -> NewVia {
        NewVia {
            kind: ViaKind::Through,
            net: "A".into(),
            position: Pt::new(x * MM, y * MM),
            diameter: 600_000,
            drill: 300_000,
            layers: ("F.Cu".into(), "B.Cu".into()),
        }
    }

    /// Räumt das Netz A auf und liefert, was an Leiterbahnen und Vias bleibt.
    fn swept(
        board: &Board,
        tracks: Vec<NewTrack>,
        vias: Vec<NewVia>,
    ) -> (Vec<(String, Pt, Pt)>, Vec<Pt>) {
        let copper = connectivity::collect(board)
            .expect("Kupfer der Platine")
            .remove("A")
            .unwrap_or_default();
        let mut result = RouteResult {
            tracks,
            vias,
            ..RouteResult::default()
        };
        let before = (result.tracks.len(), result.vias.len());
        let gone = sweep_net(board, &copper, "A", &mut result);
        assert_eq!(before.0 - gone.tracks, result.tracks.len());
        assert_eq!(before.1 - gone.vias, result.vias.len());
        // Jedes entfernte Via nennt seine Stelle, damit die Flächen es vergessen.
        assert_eq!(gone.cleared_vias.len(), gone.vias);
        (
            result
                .tracks
                .iter()
                .map(|t| (t.layer.clone(), t.start, t.end))
                .collect(),
            result.vias.iter().map(|v| v.position).collect(),
        )
    }

    fn two_pads() -> Board {
        board(
            vec![pad("R1", 0, 0, "F.Cu"), pad("R2", 10 * MM, 0, "F.Cu")],
            json!([]),
        )
    }

    fn run_stages(board: &Board, stages: &[Box<dyn Stage>]) -> RouteResult {
        let cancel = AtomicBool::new(false);
        let control = Control {
            cancel: &cancel,
            progress: &mut |_| {},
        };
        let plan = Plan {
            attempt: 1,
            first: BTreeSet::new(),
        };
        let names = ["A".to_string()];
        route_once(board, &names, &Options::default(), plan, control, stages)
            .expect("ein Lauf ohne Fehler")
    }

    /// Eine Prüfung, die nach der Wegsuche das Ergebnis sieht und ergänzt.
    struct CountCheck;

    impl Stage for CountCheck {
        fn phase(&self) -> Phase {
            Phase::Check
        }

        fn run(&self, run: &mut Run) -> Result<(), ModelError> {
            let tracks = run.router.result.tracks.len();
            run.router.result.crossed_zones = vec![format!("{tracks} Leiterbahnen geprüft")];
            Ok(())
        }
    }

    /// Eine Vorbereitung, die jedes Netz vom Routen ausnimmt.
    struct ExcludeAll;

    impl Stage for ExcludeAll {
        fn phase(&self) -> Phase {
            Phase::Prepare
        }

        fn run(&self, run: &mut Run) -> Result<(), ModelError> {
            for job in &mut run.jobs {
                job.excluded = true;
                job.parts.truncate(1);
            }
            Ok(())
        }
    }

    /// ARCH-012: Der Ablauf besteht aus Stufen in den Abschnitten
    /// Vorbereitung, Wegsuche, Nachbearbeitung und Prüfung.
    ///
    /// @relation(ARCH-012, scope=function)
    #[test]
    fn run_is_made_of_stages_in_four_phases() {
        let phases: Vec<Phase> = default_stages().iter().map(|s| s.phase()).collect();
        let mut sorted = phases.clone();
        sorted.sort();
        assert_eq!(phases, sorted);
        for phase in [Phase::Prepare, Phase::Search, Phase::Post, Phase::Check] {
            assert!(phases.contains(&phase), "{phase:?}");
        }
    }

    /// ARCH-012, ARCH-009: Eine neue Stufe kommt in die Liste, die anderen
    /// bleiben, wie sie sind. Wo sie in der Liste steht, ist gleich: Sie
    /// läuft in ihrem Abschnitt.
    ///
    /// @relation(ARCH-012, ARCH-009, scope=function)
    #[test]
    fn new_stage_is_added_without_touching_the_others() {
        let board = two_pads();
        let plain = run_stages(&board, &default_stages());
        assert!(plain.nets[0].complete);
        assert!(!plain.tracks.is_empty());

        // Eine weitere Prüfung nach denen des Kerns: Sie sieht das Ergebnis.
        let mut stages = default_stages();
        stages.push(Box::new(CountCheck));
        let checked = run_stages(&board, &stages);
        assert_eq!(checked.tracks.len(), plain.tracks.len());
        assert_eq!(
            checked.crossed_zones,
            vec![format!("{} Leiterbahnen geprüft", plain.tracks.len())]
        );

        // Eine Vorbereitung, hinten in der Liste: Sie läuft trotzdem vor
        // der Wegsuche.
        let mut stages = default_stages();
        stages.push(Box::new(ExcludeAll));
        let excluded = run_stages(&board, &stages);
        assert!(excluded.tracks.is_empty());
    }

    /// Ein Kostenanteil, der eine Lage teurer macht und Vias verbilligt.
    struct DearTop;

    impl CostTerm for DearTop {
        fn track(&self, layer: usize, _dir: (i64, i64)) -> u64 {
            if layer == 0 {
                300
            } else {
                100
            }
        }

        fn via(&self, _kind: usize) -> u64 {
            50
        }
    }

    /// ARCH-012: Die Kosten der Wegsuche lassen sich um Anteile ergänzen.
    ///
    /// @relation(ARCH-012, scope=function)
    #[test]
    fn search_cost_takes_further_terms() {
        let usage = [Usage::Normal, Usage::Normal];
        let direction = [Direction::Horizontal, Direction::None];
        let costs = [1_000, 2_000, 3_000];
        let plain = Tune::new(2, &usage, &direction, costs, false);
        let terms: [&dyn CostTerm; 3] = [
            &LayerUsage {
                usage: &usage,
                relaxed: false,
            },
            &PreferredDirection {
                direction: &direction,
            },
            &DearTop,
        ];
        let dear = Tune::from_terms(2, costs, &terms);
        for k in 0..8 {
            assert_eq!(dear.rate[0][k], plain.rate[0][k] * 3);
            assert_eq!(dear.rate[1][k], plain.rate[1][k]);
        }
        assert_eq!(dear.via_costs, [500, 1_000, 1_500]);
        assert_eq!(dear.via_cost, 500);
        // Kleine Faktoren sperren nicht und kosten mindestens die Länge,
        // große laufen nicht über.
        struct Factor(u64);
        impl CostTerm for Factor {
            fn track(&self, layer: usize, dir: (i64, i64)) -> u64 {
                if layer == 1 && dir == (1, 0) {
                    0
                } else {
                    self.0
                }
            }
        }
        let tiny: [&dyn CostTerm; 3] = [&Factor(1), &Factor(1), &Factor(1)];
        let tiny = Tune::from_terms(2, costs, &tiny);
        assert_eq!(tiny.rate[0][0], 10_000);
        assert_eq!(tiny.rate[0][1], 14_142);
        let huge: [&dyn CostTerm; 2] = [&Factor(u64::MAX), &Factor(u64::MAX)];
        let huge = Tune::from_terms(2, costs, &huge);
        assert_eq!(huge.rate[0], [MAX_RATE; 8]);
        // Eine gesperrte Richtung sperrt nicht die ganze Lage.
        assert_eq!(tiny.rate[1][0], 0);
        assert_eq!(tiny.open(), 0b11);
        // Die Anteile des Kerns: quer zur Vorzugsrichtung kostet doppelt.
        assert_eq!(plain.rate[0][0], 10_000);
        assert_eq!(plain.rate[0][2], 20_000);
        assert_eq!(plain.rate[0][1], 21_213);
        assert_eq!(plain.rate[1][1], 14_142);
    }

    /// RK-058: Ein Stück, das an einem Ende nirgends anschließt, fällt weg.
    /// Die Verbindung, von der es abzweigt, bleibt.
    /// RK-052: Das Auflösen kostet von Durchgang zu Durchgang mehr.
    ///
    /// @relation(RK-058, RK-052, scope=function)
    #[test]
    fn dissolving_costs_more_with_every_pass() {
        assert_eq!(rip_cost(1), RIP_COST);
        for pass in 1..10 {
            assert!(rip_cost(pass + 1) > rip_cost(pass));
        }
    }

    #[test]
    fn dangling_track_is_removed() {
        let (tracks, _) = swept(
            &two_pads(),
            vec![
                track("F.Cu", (0, 0), (10, 0)),
                track("F.Cu", (5, 0), (5, 3)),
                track("F.Cu", (5, 3), (7, 3)),
            ],
            vec![],
        );
        assert_eq!(tracks.len(), 1, "{tracks:?}");
        assert_eq!(tracks[0].2, Pt::new(10 * MM, 0));
    }

    /// UR-016: Ein Rest, der kürzer ist als die halbe Breite der Leiterbahn
    /// vor ihm, hält sie nicht: Der ganze Abzweig ohne Anschluss fällt weg.
    ///
    /// @relation(UR-016, RK-058, scope=function)
    #[test]
    fn branch_ending_in_a_tiny_rest_is_removed() {
        let mut rest = track("F.Cu", (5, 3), (5, 3));
        rest.end = Pt::new(5 * MM + 18_000, 3 * MM + 18_000);
        let (tracks, _) = swept(
            &two_pads(),
            vec![
                track("F.Cu", (0, 0), (10, 0)),
                track("F.Cu", (5, 0), (5, 3)),
                rest,
            ],
            vec![],
        );
        assert_eq!(tracks.len(), 1, "{tracks:?}");
        assert_eq!(tracks[0].2, Pt::new(10 * MM, 0));
    }

    /// Ein ebenso kurzes Stück zwischen zwei Leiterbahnen bleibt: An beiden
    /// Enden schließt etwas an.
    #[test]
    fn tiny_piece_between_two_tracks_stays() {
        let mut jog = track("F.Cu", (5, 0), (5, 0));
        jog.end = Pt::new(5 * MM + 18_000, 18_000);
        let mut second = track("F.Cu", (5, 0), (10, 0));
        second.start = jog.end;
        second.end = Pt::new(10 * MM, 0);
        let (tracks, _) = swept(
            &two_pads(),
            vec![track("F.Cu", (0, 0), (5, 0)), jog, second],
            vec![],
        );
        assert_eq!(tracks.len(), 3, "{tracks:?}");
    }

    /// UR-016: Endet ein kurzes Stück mitten auf einer Leiterbahn, die auch
    /// sein anderes Ende berührt, wird die Leiterbahn dort geteilt. Sonst
    /// meldet die Prüfung von KiCad das Ende als offen.
    ///
    /// @relation(RK-058, UR-016, scope=function)
    #[test]
    fn track_is_split_where_a_short_branch_ends_on_it() {
        let mut feeder = track("F.Cu", (6, 1), (5, 0));
        feeder.end = Pt::new(5 * MM + 280_000, 0);
        let mut piece = track("F.Cu", (5, 0), (5, 0));
        piece.start = feeder.end;
        let mut result = RouteResult {
            tracks: vec![track("F.Cu", (0, 5), (10, -5)), feeder, piece],
            ..RouteResult::default()
        };
        let split = split_at_short_branches(&mut result);
        assert_eq!(split, vec![("A".to_string(), 1)]);
        assert_eq!(result.tracks.len(), 4, "{:?}", result.tracks);
        let at = Pt::new(5 * MM, 0);
        assert_eq!(result.tracks[0].end, at);
        assert_eq!(
            (result.tracks[3].start, result.tracks[3].end),
            (at, Pt::new(10 * MM, -5 * MM))
        );
        // Ein zweiter Durchgang findet nichts mehr.
        assert!(split_at_short_branches(&mut result).is_empty());
    }

    /// Ein langer Abzweig berührt die Leiterbahn nur mit einem Ende: Sie
    /// bleibt ganz.
    #[test]
    fn track_with_a_long_branch_stays_whole() {
        let mut result = RouteResult {
            tracks: vec![
                track("F.Cu", (0, 0), (10, 0)),
                track("F.Cu", (5, 0), (5, 5)),
            ],
            ..RouteResult::default()
        };
        assert!(split_at_short_branches(&mut result).is_empty());
        assert_eq!(result.tracks.len(), 2);
    }

    /// RK-058: Ragt eine Leiterbahn über ihren letzten Anschluss hinaus,
    /// bleibt sie bis dorthin.
    ///
    /// @relation(RK-058, scope=function)
    #[test]
    fn overhanging_track_is_shortened() {
        let board = board(
            vec![pad("R1", 0, 0, "F.Cu"), pad("R2", 5 * MM, 5 * MM, "F.Cu")],
            json!([]),
        );
        let (tracks, _) = swept(
            &board,
            vec![track("F.Cu", (0, 0), (8, 0)), track("F.Cu", (5, 0), (5, 5))],
            vec![],
        );
        assert_eq!(tracks.len(), 2, "{tracks:?}");
        assert_eq!(
            (tracks[0].1, tracks[0].2),
            (Pt::new(0, 0), Pt::new(5 * MM, 0))
        );
    }

    /// RK-058: Kupfer des Nutzers bleibt, auch wenn es lose endet, und was
    /// an ihm anschließt, gilt als angeschlossen.
    ///
    /// @relation(RK-058, scope=function)
    #[test]
    fn copper_of_the_user_stays_and_counts() {
        let board = board(
            vec![pad("R1", 0, 0, "F.Cu")],
            json!([{"id": "t1", "net": "A", "layer": "F.Cu",
                    "start": [6 * MM, 0], "end": [9 * MM, 0], "width": 250_000}]),
        );
        let (tracks, _) = swept(&board, vec![track("F.Cu", (0, 0), (6, 0))], vec![]);
        assert_eq!(tracks.len(), 1);
        assert_eq!(board.tracks.len(), 1);
    }

    /// RK-025: Ein Via, an dem nur auf einer Lage Kupfer anschließt, fällt
    /// weg, samt dem Stück, das nur zu ihm führt.
    ///
    /// @relation(RK-025, scope=function)
    #[test]
    fn via_without_function_is_removed() {
        let (tracks, vias) = swept(
            &two_pads(),
            vec![track("F.Cu", (0, 0), (10, 0))],
            vec![via(5, 0)],
        );
        assert_eq!((tracks.len(), vias.len()), (1, 0));
        // Das Stück auf der Rückseite endet lose: Mit ihm fällt das Via.
        let (tracks, vias) = swept(
            &two_pads(),
            vec![
                track("F.Cu", (0, 0), (10, 0)),
                track("B.Cu", (5, 0), (5, 4)),
            ],
            vec![via(5, 0)],
        );
        assert_eq!((tracks.len(), vias.len()), (1, 0), "{tracks:?}");
    }

    /// RK-025: Ein Via, das zwei Lagen verbindet, bleibt.
    ///
    /// @relation(RK-025, scope=function)
    #[test]
    fn via_between_two_layers_stays() {
        let board = board(
            vec![pad("R1", 0, 0, "F.Cu"), pad("R2", 10 * MM, 0, "B.Cu")],
            json!([]),
        );
        let (tracks, vias) = swept(
            &board,
            vec![
                track("F.Cu", (0, 0), (5, 0)),
                track("B.Cu", (5, 0), (10, 0)),
            ],
            vec![via(5, 0)],
        );
        assert_eq!((tracks.len(), vias.len()), (2, 1));
    }
}
