//! Building blocks for boards that several test files use.

use serde_json::{json, Value};

pub const MM: i64 = 1_000_000;
pub const WIDTH: i64 = 250_000;

/// A rectangle around the centre `cx`, `cy` as a polygon.
pub fn rect(cx: i64, cy: i64, w: i64, h: i64) -> Value {
    json!({"outline": [
        [cx - w / 2, cy - h / 2], [cx + w / 2, cy - h / 2],
        [cx + w / 2, cy + h / 2], [cx - w / 2, cy + h / 2]
    ]})
}

/// A track of 0.25 mm width.
pub fn track(id: &str, net: &str, layer: &str, a: (i64, i64), b: (i64, i64)) -> Value {
    json!({"id": id, "net": net, "layer": layer, "start": [a.0, a.1], "end": [b.0, b.1], "width": WIDTH})
}
