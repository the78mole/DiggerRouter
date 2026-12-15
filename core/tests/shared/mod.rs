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

/// Stores the request as a file if `DIGGER_RECORD_REQUESTS` names a folder.
/// `tools/compare_cores.py` compares two versions of the core with these
/// requests. The name of the file follows from its content: equal requests
/// end up in the same file.
pub fn record(request: &Value) {
    record_text(&request.to_string());
}

/// Like [`record`] for a request as text, also one that is no valid JSON:
/// the answer to a broken request has to stay equal as well.
pub fn record_text(text: &str) {
    use std::hash::{Hash, Hasher};

    let Some(dir) = std::env::var_os("DIGGER_RECORD_REQUESTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let name = format!("{:016x}.json", hasher.finish());
    let target = dir.join(&name);
    if target.exists() {
        return;
    }
    std::fs::create_dir_all(&dir).expect("folder for the requests");
    // Write under an own name first: the tests run side by side.
    let part = dir.join(format!("{name}.{:?}.part", std::thread::current().id()));
    std::fs::write(&part, text).expect("write the request");
    if let Err(error) = std::fs::rename(&part, &target) {
        // Another test was faster with the same request. On Windows the
        // file cannot be replaced then.
        let _ = std::fs::remove_file(&part);
        assert!(target.exists(), "store the request: {error}");
    }
}
