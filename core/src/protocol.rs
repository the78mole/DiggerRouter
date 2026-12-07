//! Anfragen und Antworten zwischen Plugin und Kern.
//!
//! Das Plugin startet `digger-core run`, schreibt eine Anfrage als JSON auf
//! die Standardeingabe und liest die Antwort als eine Zeile JSON von der
//! Standardausgabe:
//!
//! ```json
//! {"schema": 1, "command": "status", "board": { ... }}
//! {"schema": 1, "command": "route", "board": { ... }, "nets": ["GND"],
//!  "options": {"max_passes": 4, "stagnation_passes": 1, "time_limit_ms": 600000}}
//! {"schema": 1, "ok": true, "result": { ... }}
//! {"schema": 1, "ok": false, "error": {"code": "...", "message": "..."}}
//! ```
//!
//! `status` nennt je Netz neben dem Routing-Stand die Endpunkte als Paare
//! aus Bauteil und Nummer des Pads und die Länge der Leiterbahnen je Lage
//! in Nanometern, in der Reihenfolge des Lagenaufbaus:
//!
//! ```json
//! {"name": "GND", "endpoints": 3, "connected": 2, "routed_length": 12400000,
//!  "pads": [["R1", "2"], ["U1", "3"], ["U1", "7"]],
//!  "layers": [{"name": "F.Cu", "length": 10000000}, {"name": "B.Cu", "length": 2400000}]}
//! ```
//!
//! Eine Netzklasse der Platine kann für einzelne Lagen eine eigene Breite
//! der Leiterbahn nennen (RK-040), in Nanometern nach dem Namen der Lage. Auf
//! den anderen Lagen gilt `track_width`:
//!
//! ```json
//! {"name": "HS", "track_width": 250000, "layer_widths": {"In1.Cu": 150000}}
//! ```
//!
//! Weitere Einstellungen des Laufs, alle mit Vorgabe:
//!
//! ```json
//! {"layers": [{"name": "In1.Cu", "usage": "avoid", "direction": "horizontal"}],
//!  "vias": {"allowed": true, "cost": 5000000, "in_pad": false},
//!  "angles": "45", "class_angles": {"HS": "any"}, "net_angles": {"CLK": "90"},
//!  "exclude_classes": ["Power"], "priority_classes": ["HS"],
//!  "zones": {"cost": 1.0, "nets": {"GND": 5.0}, "areas": {"<ID>": "obstacle"}},
//!  "loose_classes": ["Analog"], "optimize_passes": 1,
//!  "level": "shove", "shove_depth": 3, "fixed_classes": ["Power"],
//!  "shove_locked": false, "fallback_runs": 2}
//! ```
//!
//! `usage` ist `normal`, `prefer`, `avoid` oder `exclude`, `direction` ist
//! `none`, `horizontal` oder `vertical`. `cost` nennt die Kosten eines Vias
//! als Länge einer Leiterbahn in Nanometern. `angles` ist `45`, `90` oder
//! `any`, das Netz geht vor der Netzklasse. `zones` nennt, was eine
//! Leiterbahn in der Kupferfläche eines fremden Netzes kostet (RK-033): ein
//! Faktor von 1 bis 100 auf ihre Länge oder `"obstacle"`. Die Angabe an der
//! Fläche geht vor der am Netz der Fläche, die am Netz vor `cost`.
//! `loose_classes` nennt die Netzklassen, deren Leiterbahnen der Kern nicht
//! strafft (RK-056). `optimize_passes` ist die größte Zahl der Durchgänge
//! der Nachoptimierung (RK-057), 0 schaltet sie ab. `level` ist die
//! Eingriffstiefe (RTE-030): `none` lässt vorhandenes Kupfer anderer Netze
//! liegen, mit `shove` darf es ausweichen, wenn eine Verbindung sonst keinen
//! Weg findet (RTE-031). Der Kern verbindet die verdrängten Netze sofort
//! wieder. Mit `dissolve` darf es zusätzlich ganz weichen (RTE-032): Der
//! Kern routet die betroffenen Netze in den folgenden Durchgängen neu
//! (RTE-034), nur der letzte Durchgang löst nichts mehr auf. Er routet dann
//! zuerst mit `shove` und nimmt das Ergebnis mit Auflösen nur, wenn damit
//! weniger Verbindungen offen bleiben. `shove_depth` begrenzt, wie oft verdrängtes Kupfer weiteres
//! verdrängen darf (RK-054). Das Kupfer der `fixed_classes` weicht nie
//! (RK-055), gesperrtes nur mit `shove_locked` (RTE-035).
//!
//! Bleiben Verbindungen offen, wiederholt der Kern das Routing höchstens
//! `fallback_runs` Mal mit einer Ausweichstrategie (RK-059): zuerst mit den
//! offen gebliebenen Netzen vorn in der Reihenfolge, dann zusätzlich ohne
//! Vorzugsrichtungen und mit halben Via-Kosten. Die Antwort ist das
//! Ergebnis des besten Laufs, `attempts` nennt die Zahl der Läufe.
//!
//! Das Ergebnis nennt in `removed_tracks` und `removed_vias` die IDs des
//! Kupfers der Platine, das gewichen ist. Der Ersatz steht bei den neuen
//! Leiterbahnen und Vias. `shoved` nennt die Netze, die das betrifft, und
//! `locked_in_way` gesperrte Leiterbahnen und Vias, die einer offenen
//! Verbindung im Weg sind und mit `shove_locked` weichen könnten.
//! `dissolved` nennt die Netze, deren Kupfer der Platine der Kern aufgelöst
//! hat. Waren sie nicht gewählt, stehen ihre Meldungen in `nets` hinter
//! denen der gewählten Netze.
//!
//! `existing_violations` nennt die Stellen, an denen Kupfer schon vor dem
//! Routen den Abstand zu einem anderen Netz (`clearance`) oder zum
//! Platinenrand (`edge`, ohne `b`) nicht einhielt (RK-074):
//!
//! ```json
//! {"kind": "clearance", "a": {"kind": "pad", "id": "R1.1", "net": "A"},
//!  "b": {"kind": "track", "id": "<ID>", "net": "B"},
//!  "layer": "F.Cu", "clearance": 200000}
//! ```
//!
//! Das Kupfer ist `pad`, `track`, `via` oder `graphic`. Kupferflächen und
//! Kupfer ohne Netz zählen nicht mit. `clearance` ist der verlangte Abstand,
//! 0 bei Kupfer eines differentiellen Paars, das sich berührt. Diese Stellen
//! sind keine Fehler des Laufs.
//!
//! Während des Routens meldet der Kern vor der Antwort seinen Stand, je
//! Meldung eine Zeile:
//!
//! ```json
//! {"schema": 1, "event": "progress", "attempt": 1, "pass": 1, "net": "GND",
//!  "index": 3, "count": 12, "complete": 2, "total": 12, "optimizing": false}
//! ```
//!
//! `attempt` zählt die Läufe ab 1: Ab dem zweiten wiederholt der Kern das
//! Routing, mit der Stufe "auflösen" oder mit einer Ausweichstrategie.
//! `optimizing` ist wahr, sobald der Kern nicht mehr routet, sondern das
//! Ergebnis verbessert.
//!
//! Eine Zeile `cancel` auf der Standardeingabe nach der Anfrage bricht das
//! Routen ab (RTE-041). Der Kern antwortet dann mit dem erreichten Stand.
//!
//! @relation(RK-033, RK-056, RK-057, RTE-030, RTE-031, RTE-032, RTE-034, scope=file)
//! @relation(RK-054, RK-055, RTE-035, RTE-041, RK-059, RK-074, scope=file)

use crate::model::{Board, SCHEMA};
use crate::route;
use crate::status;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::atomic::AtomicBool;

/// Stand des Ablaufs zwischen Plugin und Kern, den `--version` nennt.
/// Ab 2 liest der Kern genau eine Anfrage und danach Kommandos, statt bis
/// zum Ende der Standardeingabe zu warten. Ab 3 kennt er die Wahl der
/// Winkel in den Optionen des Routens, ab 4 die Kosten fremder Kupferflächen,
/// ab 5 das Straffen je Netzklasse und die Nachoptimierung, ab 6 die
/// Eingriffstiefe mit der Stufe "schieben", ab 7 die Stufe "auflösen", ab 8 die Via-Typen mit
/// eigenen Kosten und die Kosten für das Auflösen von Netzen mit Vorrang,
/// ab 9 die Anschlussart der Pads an Kupferflächen und Schleifen über
/// Kupferflächen je Netzklasse, ab 10 die Ausweichstrategien, ab
/// 11 die Regelverletzungen, die die Platine schon enthält, ab 12 nennt
/// `status` je Netz die Endpunkte (`pads`) und die Länge je Lage (`layers`),
/// ab 13 die Breite der Leiterbahn je Netzklasse und Lage (`layer_widths`),
/// ab 14 die Höhe der Vias in der Leitungslänge (`top`, `bottom` je Lage)
/// und Netze, die beim Schieben liegen bleiben (`spec.fixed`).
pub const PROTOCOL: u32 = 14;

#[derive(Debug, Deserialize)]
pub struct Request {
    pub schema: u32,
    pub command: String,
    #[serde(default)]
    pub board: Option<Board>,
    /// `status`: zusätzlich die Gruppen verbundener Endpunkte liefern.
    #[serde(default)]
    pub detail: bool,
    /// `route`: Namen der Netze, die zu routen sind.
    #[serde(default)]
    pub nets: Vec<String>,
    /// `route`: Einstellungen des Laufs.
    #[serde(default)]
    pub options: route::Options,
}

/// Meldung zum Stand vor der Antwort.
#[derive(Debug, Serialize)]
pub struct Event<'a> {
    pub schema: u32,
    pub event: &'static str,
    #[serde(flatten)]
    pub progress: &'a route::Progress<'a>,
}

#[derive(Debug, Serialize)]
pub struct ErrorInfo {
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Response {
    pub schema: u32,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorInfo>,
}

impl Response {
    fn success(result: Value) -> Response {
        Response {
            schema: SCHEMA,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    fn failure(code: &'static str, message: String) -> Response {
        Response {
            schema: SCHEMA,
            ok: false,
            result: None,
            error: Some(ErrorInfo { code, message }),
        }
    }
}

/// Beantwortet eine Anfrage, die als JSON-Text vorliegt, ohne Abbruch und
/// ohne Meldungen zum Stand.
pub fn handle(input: &str) -> Response {
    match serde_json::from_str(input) {
        Ok(request) => respond(request, &AtomicBool::new(false), &mut |_| {}),
        Err(error) => invalid_request(&error),
    }
}

/// Antwort auf eine Anfrage, die kein gültiges JSON ist.
pub fn invalid_request(error: &serde_json::Error) -> Response {
    Response::failure("invalid_request", error.to_string())
}

/// Beantwortet eine Anfrage. `cancel` bricht ein Routen ab, `emit` nimmt
/// die Meldungen zum Stand entgegen.
pub fn respond(request: Request, cancel: &AtomicBool, emit: &mut dyn FnMut(&Event)) -> Response {
    if request.schema != SCHEMA {
        return Response::failure(
            "unsupported_schema",
            format!(
                "Schema {} wird nicht unterstützt, erwartet ist {SCHEMA}",
                request.schema
            ),
        );
    }
    match request.command.as_str() {
        "status" => {
            let Some(board) = request.board else {
                return Response::failure("invalid_request", "Feld \"board\" fehlt".to_string());
            };
            match status::board_status(&board, request.detail) {
                Ok(result) => Response::success(
                    serde_json::to_value(result)
                        .expect("der Routing-Stand ist als JSON darstellbar"),
                ),
                Err(error) => Response::failure("invalid_board", error.to_string()),
            }
        }
        "route" => {
            let Some(board) = request.board else {
                return Response::failure("invalid_request", "Feld \"board\" fehlt".to_string());
            };
            let control = route::Control {
                cancel,
                progress: &mut |progress| {
                    emit(&Event {
                        schema: SCHEMA,
                        event: "progress",
                        progress,
                    })
                },
            };
            match route::route_nets_with(&board, &request.nets, &request.options, control) {
                Ok(result) => Response::success(
                    serde_json::to_value(result).expect("das Ergebnis ist als JSON darstellbar"),
                ),
                Err(error) => Response::failure("invalid_board", error.to_string()),
            }
        }
        other => Response::failure("unknown_command", format!("Unbekanntes Kommando {other:?}")),
    }
}
