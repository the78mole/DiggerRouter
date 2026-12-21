//! Requests and answers between plugin and core.
//!
//! The plugin starts `digger-core run`, writes a request as JSON to standard input and reads the
//! answer as one line of JSON from standard output:
//!
//! ```json
//! {"schema": 1, "command": "status", "board": { ... }}
//! {"schema": 1, "command": "route", "board": { ... }, "nets": ["GND"],
//!  "options": {"max_passes": 4, "stagnation_passes": 1, "time_limit_ms": 600000}}
//! {"schema": 1, "ok": true, "result": { ... }}
//! {"schema": 1, "ok": false, "error": {"code": "...", "message": "..."}}
//! ```
//!
//! Besides the routing state, `status` names per net the endpoints as pairs of component and
//! number of the pad and the length of the tracks per layer in nanometres, in the order of the
//! stackup:
//!
//! ```json
//! {"name": "GND", "endpoints": 3, "connected": 2, "routed_length": 12400000,
//!  "pads": [["R1", "2"], ["U1", "3"], ["U1", "7"]],
//!  "layers": [{"name": "F.Cu", "length": 10000000}, {"name": "B.Cu", "length": 2400000}]}
//! ```
//!
//! A net class of the board can name a track width of its own for single layers (RK-040), in
//! nanometres by the name of the layer. On the other layers `track_width` applies:
//!
//! ```json
//! {"name": "HS", "track_width": 250000, "layer_widths": {"In1.Cu": 150000}}
//! ```
//!
//! Further settings of the run, all with a default:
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
//! `usage` is `normal`, `prefer`, `avoid` or `exclude`, `direction` is `none`, `horizontal` or
//! `vertical`. `cost` names the cost of a via as the length of a track in nanometres. `angles` is
//! `45`, `90` or `any`, the net takes precedence over the net class. `zones` names what a track in
//! the copper zone of a foreign net costs (RK-033): a factor from 1 to 100 on its length or
//! `"obstacle"`. The value at the zone takes precedence over that at the net of the zone, that at
//! the net over `cost`. `loose_classes` names the net classes whose tracks the core does not pull
//! tight (RK-056). `optimize_passes` is the largest number of passes of the post-optimisation
//! (RK-057), 0 switches it off. `level` is the intervention level (RTE-030): `none` leaves
//! existing copper of other nets in place, with `shove` it may give way if a connection finds no
//! path otherwise (RTE-031). The core connects the displaced nets again at once. With `dissolve`
//! it may additionally be removed completely (RTE-032): the core reroutes the affected nets in the
//! following passes (RTE-034), only the last pass no longer rips up anything. It then routes with
//! `shove` first and takes the result with rip-up only if fewer connections stay open with it.
//! `shove_depth` limits how often displaced copper may displace further copper (RK-054). The
//! copper of the `fixed_classes` never gives way (RK-055), locked copper only with `shove_locked`
//! (RTE-035).
//!
//! If connections stay open, the core repeats the routing at most `fallback_runs` times with a
//! fallback strategy (RK-059): first with the nets that stayed open at the front of the order,
//! then additionally without preferred directions and with half the via cost. The answer is the
//! result of the best run, `attempts` names the number of runs.
//!
//! In `removed_tracks` and `removed_vias` the result names the IDs of the copper of the board that
//! gave way. The replacement is among the new tracks and vias. `shoved` names the nets this
//! concerns, and `locked_in_way` locked tracks and vias that are in the way of an open connection
//! and could give way with `shove_locked`. `dissolved` names the nets whose copper of the board
//! the core ripped up. If they were not chosen, their messages are in `nets` after those of the
//! chosen nets.
//!
//! `existing_violations` names the places at which copper did not keep the clearance to another
//! net (`clearance`) or to the board edge (`edge`, without `b`) already before routing (RK-074):
//!
//! ```json
//! {"kind": "clearance", "a": {"kind": "pad", "id": "R1.1", "net": "A"},
//!  "b": {"kind": "track", "id": "<ID>", "net": "B"},
//!  "layer": "F.Cu", "clearance": 200000}
//! ```
//!
//! The copper is `pad`, `track`, `via` or `graphic`. Copper zones and copper without a net do not
//! count. `clearance` is the required clearance, 0 for copper of a differential pair that touches.
//! These places are not errors of the run.
//!
//! During routing the core reports its state before the answer, one line per message:
//!
//! ```json
//! {"schema": 1, "event": "progress", "attempt": 1, "pass": 1, "net": "GND",
//!  "index": 3, "count": 12, "complete": 2, "total": 12, "optimizing": false}
//! ```
//!
//! `attempt` counts the runs from 1: from the second on the core repeats the routing, with the
//! level "rip up" or with a fallback strategy. `optimizing` is true as soon as the core no longer
//! routes but improves the result.
//!
//! A line `cancel` on standard input after the request cancels the routing (RTE-041). The core
//! then answers with the state reached.
//!
//! @relation(RK-033, RK-056, RK-057, RTE-030, RTE-031, RTE-032, RTE-034, scope=file)
//! @relation(RK-054, RK-055, RTE-035, RTE-041, RK-059, RK-074, scope=file)

use crate::route;
use digger_board::model::{Board, SCHEMA};
use digger_board::status;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::atomic::AtomicBool;

/// Level of the sequence between plugin and core that `--version` names. From 2 on the core
/// reads exactly one request and then commands, instead of waiting for the end of standard
/// input. From 3 on it knows the choice of angles in the options of the routing, from 4 on
/// the cost of foreign copper zones, from 5 on pulling tight per net class and the
/// post-optimisation, from 6 on the intervention level with the level "shove", from 7 on the
/// level "rip up", from 8 on the via types with costs of their own and the cost of ripping up
/// nets with priority, from 9 on the kind of connection of the pads to copper zones and loops
/// across copper zones per net class, from 10 on the fallback strategies, from 11 on the rule
/// violations that the board already contains, from 12 on `status` names per net the
/// endpoints (`pads`) and the length per layer (`layers`), from 13 on the track width per net
/// class and layer (`layer_widths`), from 14 on the height of the vias in the track length
/// (`top`, `bottom` per layer) and nets that stay in place when shoving (`spec.fixed`).
pub const PROTOCOL: u32 = 14;

#[derive(Debug, Deserialize)]
pub struct Request {
    pub schema: u32,
    pub command: String,
    #[serde(default)]
    pub board: Option<Board>,
    /// `status`: additionally deliver the groups of connected endpoints.
    #[serde(default)]
    pub detail: bool,
    /// `route`: names of the nets that are to be routed.
    #[serde(default)]
    pub nets: Vec<String>,
    /// `route`: settings of the run.
    #[serde(default)]
    pub options: route::Options,
}

/// Message about the state before the answer.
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

/// Answers a request that is given as JSON text, without cancellation and
/// without messages about the state.
pub fn handle(input: &str) -> Response {
    match serde_json::from_str(input) {
        Ok(request) => respond(request, &AtomicBool::new(false), &mut |_| {}),
        Err(error) => invalid_request(&error),
    }
}

/// Answer to a request that is not valid JSON.
pub fn invalid_request(error: &serde_json::Error) -> Response {
    Response::failure("invalid_request", error.to_string())
}

/// Answers a request. `cancel` cancels a routing, `emit` receives the
/// messages about the state.
pub fn respond(request: Request, cancel: &AtomicBool, emit: &mut dyn FnMut(&Event)) -> Response {
    if request.schema != SCHEMA {
        return Response::failure(
            "unsupported_schema",
            format!(
                "Schema {} is not supported, expected is {SCHEMA}",
                request.schema
            ),
        );
    }
    match request.command.as_str() {
        "status" => {
            let Some(board) = request.board else {
                return Response::failure(
                    "invalid_request",
                    "Field \"board\" is missing".to_string(),
                );
            };
            match status::board_status(&board, request.detail) {
                Ok(result) => Response::success(
                    serde_json::to_value(result)
                        .expect("the routing state can be represented as JSON"),
                ),
                Err(error) => Response::failure("invalid_board", error.to_string()),
            }
        }
        "route" => {
            let Some(board) = request.board else {
                return Response::failure(
                    "invalid_request",
                    "Field \"board\" is missing".to_string(),
                );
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
                    serde_json::to_value(result).expect("the result can be represented as JSON"),
                ),
                Err(error) => Response::failure("invalid_board", error.to_string()),
            }
        }
        other => Response::failure("unknown_command", format!("Unknown command {other:?}")),
    }
}
