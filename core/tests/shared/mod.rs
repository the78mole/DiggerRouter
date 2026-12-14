//! Bausteine für Platinen, die mehrere Testdateien verwenden.

use serde_json::{json, Value};

pub const MM: i64 = 1_000_000;
pub const WIDTH: i64 = 250_000;

/// Ein Rechteck um die Mitte `cx`, `cy` als Polygon.
pub fn rect(cx: i64, cy: i64, w: i64, h: i64) -> Value {
    json!({"outline": [
        [cx - w / 2, cy - h / 2], [cx + w / 2, cy - h / 2],
        [cx + w / 2, cy + h / 2], [cx - w / 2, cy + h / 2]
    ]})
}

/// Eine Leiterbahn von 0,25 mm Breite.
pub fn track(id: &str, net: &str, layer: &str, a: (i64, i64), b: (i64, i64)) -> Value {
    json!({"id": id, "net": net, "layer": layer, "start": [a.0, a.1], "end": [b.0, b.1], "width": WIDTH})
}
