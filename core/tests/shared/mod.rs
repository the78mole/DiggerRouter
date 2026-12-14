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

/// Legt die Anfrage als Datei ab, wenn `DIGGER_RECORD_REQUESTS` einen Ordner
/// nennt. Mit diesen Anfragen vergleicht `tools/compare_cores.py` zwei
/// Fassungen des Kerns. Der Name der Datei folgt aus dem Inhalt: Gleiche
/// Anfragen landen in derselben Datei.
pub fn record(request: &Value) {
    use std::hash::{Hash, Hasher};

    let Some(dir) = std::env::var_os("DIGGER_RECORD_REQUESTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let text = request.to_string();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let name = format!("{:016x}.json", hasher.finish());
    let target = dir.join(&name);
    if target.exists() {
        return;
    }
    std::fs::create_dir_all(&dir).expect("Ordner für die Anfragen");
    // Erst unter eigenem Namen schreiben: Die Tests laufen nebeneinander.
    let part = dir.join(format!("{name}.{:?}.part", std::thread::current().id()));
    std::fs::write(&part, text).expect("Anfrage schreiben");
    if let Err(error) = std::fs::rename(&part, &target) {
        // Ein anderer Test war mit derselben Anfrage schneller. Unter
        // Windows lässt sich die Datei dann nicht ersetzen.
        let _ = std::fs::remove_file(&part);
        assert!(target.exists(), "Anfrage ablegen: {error}");
    }
}
