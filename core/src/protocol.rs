//! Anfragen und Antworten zwischen Plugin und Kern.
//!
//! Das Plugin startet `digger-core run`, schreibt eine Anfrage als JSON auf
//! die Standardeingabe und liest die Antwort als eine Zeile JSON von der
//! Standardausgabe:
//!
//! ```json
//! {"schema": 1, "command": "status", "board": { ... }}
//! {"schema": 1, "command": "route", "board": { ... }, "nets": ["GND"]}
//! {"schema": 1, "ok": true, "result": { ... }}
//! {"schema": 1, "ok": false, "error": {"code": "...", "message": "..."}}
//! ```

use crate::model::{Board, SCHEMA};
use crate::route;
use crate::status;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Deserialize)]
pub struct Request {
    pub schema: u32,
    pub command: String,
    #[serde(default)]
    pub board: Option<Board>,
    /// `status`: zusätzlich die Gruppen verbundener Endpunkte liefern.
    #[serde(default)]
    pub detail: bool,
    /// `route`: Namen der Netze, die zu routen sind, in dieser Reihenfolge.
    #[serde(default)]
    pub nets: Vec<String>,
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

/// Beantwortet eine Anfrage, die als JSON-Text vorliegt.
pub fn handle(input: &str) -> Response {
    let request: Request = match serde_json::from_str(input) {
        Ok(request) => request,
        Err(error) => return Response::failure("invalid_request", error.to_string()),
    };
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
            match route::route_nets(&board, &request.nets) {
                Ok(result) => Response::success(
                    serde_json::to_value(result).expect("das Ergebnis ist als JSON darstellbar"),
                ),
                Err(error) => Response::failure("invalid_board", error.to_string()),
            }
        }
        other => Response::failure("unknown_command", format!("Unbekanntes Kommando {other:?}")),
    }
}
