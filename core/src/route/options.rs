//! Einstellungen eines Laufs und sein Ergebnis: was das Plugin dem Kern
//! vorgibt und was es zurückbekommt.
//!
//! @relation(RTE-030, RK-072, scope=file)

use super::world::PRIORITY_RIP_COST;
use super::VIA_COST;
use crate::geom::Pt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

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
    pub(super) fn extra(self) -> Option<u64> {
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

/// Vorgabe für `Options::fallback_runs`: jede Ausweichstrategie des Kerns
/// einmal (RK-059).
///
/// @relation(RK-059, scope=function)
pub(super) const DEFAULT_FALLBACK_RUNS: u32 = 2;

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
            fallback_runs: DEFAULT_FALLBACK_RUNS,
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
