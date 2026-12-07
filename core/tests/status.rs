//! Routing-Stand über das Protokoll, wie ihn das Plugin abfragt.

use digger_core::protocol::handle;
use serde_json::{json, Value};

const MM: i64 = 1_000_000;

fn rect(cx: i64, cy: i64, w: i64, h: i64) -> Value {
    json!({"outline": [
        [cx - w / 2, cy - h / 2], [cx + w / 2, cy - h / 2],
        [cx + w / 2, cy + h / 2], [cx - w / 2, cy + h / 2]
    ]})
}

/// SMD-Pad von 1 mm x 1 mm auf einer Lage.
fn pad(id: &str, net: &str, x: i64, y: i64, layer: &str) -> Value {
    json!({
        "id": id, "net": net, "component": "U1", "number": id, "position": [x, y],
        "shapes": [{"layer": layer, "polygons": [rect(x, y, MM, MM)]}]
    })
}

fn track(id: &str, net: &str, layer: &str, a: (i64, i64), b: (i64, i64)) -> Value {
    json!({"id": id, "net": net, "layer": layer, "start": [a.0, a.1], "end": [b.0, b.1], "width": MM / 4})
}

fn via(id: &str, net: &str, x: i64, y: i64) -> Value {
    json!({"id": id, "net": net, "position": [x, y], "diameter": 6 * MM / 10, "drill": 3 * MM / 10,
           "layers": ["F.Cu", "B.Cu"]})
}

fn status(board: Value) -> Value {
    let mut board = board;
    board["layers"] = json!([{"name": "F.Cu"}, {"name": "In1.Cu"}, {"name": "B.Cu"}]);
    let request = json!({"schema": 1, "command": "status", "board": board});
    let response = serde_json::to_value(handle(&request.to_string())).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    response["result"].clone()
}

fn net<'a>(result: &'a Value, name: &str) -> &'a Value {
    result["nets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == name)
        .unwrap_or_else(|| panic!("Netz {name} fehlt in {result}"))
}

fn xy(result: &Value, name: &str) -> (u64, u64) {
    let n = net(result, name);
    (
        n["connected"].as_u64().unwrap(),
        n["endpoints"].as_u64().unwrap(),
    )
}

/// Vier Pads in einer Reihe im Abstand von 10 mm.
fn four_pads() -> Vec<Value> {
    (0..4)
        .map(|i| pad(&format!("p{i}"), "N", i * 10 * MM, 0, "F.Cu"))
        .collect()
}

/// @relation(RTE-012, scope=function)
#[test]
fn beispiele_aus_rte_012() {
    let seg = |i: i64| {
        track(
            &format!("t{i}"),
            "N",
            "F.Cu",
            (i * 10 * MM, 0),
            ((i + 1) * 10 * MM, 0),
        )
    };

    let none = status(json!({"pads": four_pads()}));
    assert_eq!(xy(&none, "N"), (0, 4));
    assert_eq!(net(&none, "N")["state"], "unrouted");
    assert_eq!(net(&none, "N")["routed_length"], 0);

    let one_pair = status(json!({"pads": four_pads(), "tracks": [seg(0)]}));
    assert_eq!(xy(&one_pair, "N"), (2, 4));
    assert_eq!(net(&one_pair, "N")["state"], "partial");

    let two_pairs = status(json!({"pads": four_pads(), "tracks": [seg(0), seg(2)]}));
    assert_eq!(xy(&two_pairs, "N"), (3, 4));

    let all = status(json!({"pads": four_pads(), "tracks": [seg(0), seg(1), seg(2)]}));
    assert_eq!(xy(&all, "N"), (4, 4));
    assert_eq!(net(&all, "N")["state"], "routed");
    assert_eq!(net(&all, "N")["routed_length"], 30 * MM);
    assert_eq!(net(&all, "N")["min_length"], 30 * MM);
    assert_eq!(net(&all, "N")["tracks"], 3);
}

/// @relation(RTE-014, scope=function)
#[test]
fn angefangene_verbindung_zaehlt_eins() {
    // RTE-014: Eine Leiterbahn hängt an einem Pad und endet im Freien.
    let stub = status(json!({
        "pads": four_pads(),
        "tracks": [track("t", "N", "F.Cu", (0, 0), (5 * MM, 0))]
    }));
    assert_eq!(xy(&stub, "N"), (1, 4));
    assert_eq!(net(&stub, "N")["state"], "partial");

    // Ein Via allein auf einem Pad ist noch keine angefangene Leiterbahn.
    let via_only = status(json!({"pads": four_pads(), "vias": [via("v", "N", 0, 0)]}));
    assert_eq!(xy(&via_only, "N"), (0, 4));

    // Eine Leiterbahn, die an keinem Pad hängt, zählt nicht.
    let loose = status(json!({
        "pads": four_pads(),
        "tracks": [track("t", "N", "F.Cu", (3 * MM, 5 * MM), (7 * MM, 5 * MM))]
    }));
    assert_eq!(xy(&loose, "N"), (0, 4));
    assert_eq!(net(&loose, "N")["routed_length"], 4 * MM);
}

/// @relation(RTE-012, scope=function)
#[test]
fn leiterbahnen_verbinden_ueber_gemeinsames_kupfer_einer_lage() {
    let pads = || {
        vec![
            pad("a", "N", 0, 0, "F.Cu"),
            pad("b", "N", 10 * MM, 0, "F.Cu"),
        ]
    };

    // Zwei Stücke mit Knick, das zweite beginnt auf dem ersten.
    let bent = status(json!({"pads": pads(), "tracks": [
        track("t1", "N", "F.Cu", (0, 0), (5 * MM, 3 * MM)),
        track("t2", "N", "F.Cu", (5 * MM, 3 * MM), (10 * MM, 0)),
    ]}));
    assert_eq!(xy(&bent, "N"), (2, 2));

    // Lücke von 0,5 mm zwischen den Stücken.
    let gap = status(json!({"pads": pads(), "tracks": [
        track("t1", "N", "F.Cu", (0, 0), (4 * MM, 0)),
        track("t2", "N", "F.Cu", (4 * MM + MM / 2, 0), (10 * MM, 0)),
    ]}));
    assert_eq!(xy(&gap, "N"), (1, 2));

    // Das zweite Stück liegt auf einer anderen Lage, ohne Via.
    let other_layer = status(json!({"pads": pads(), "tracks": [
        track("t1", "N", "F.Cu", (0, 0), (5 * MM, 0)),
        track("t2", "N", "B.Cu", (5 * MM, 0), (10 * MM, 0)),
    ]}));
    assert_eq!(xy(&other_layer, "N"), (1, 2));

    // Eine Leiterbahn läuft durch beide Pads, ohne in ihnen zu enden.
    let through = status(json!({"pads": pads(), "tracks": [
        track("t1", "N", "F.Cu", (-5 * MM, MM / 4), (15 * MM, MM / 4)),
    ]}));
    assert_eq!(xy(&through, "N"), (2, 2));

    // Die Leiterbahn endet knapp neben dem Pad, ihr Kupfer überlappt es.
    let edge = status(json!({"pads": pads(), "tracks": [
        track("t1", "N", "F.Cu", (0, 0), (10 * MM - MM / 2 - MM / 10, 0)),
    ]}));
    assert_eq!(xy(&edge, "N"), (2, 2));

    // Berühren in genau einem Punkt genügt nicht.
    let tangent = status(json!({"pads": pads(), "tracks": [
        track("t1", "N", "F.Cu", (0, 0), (10 * MM - MM / 2 - MM / 8, 0)),
    ]}));
    assert_eq!(xy(&tangent, "N"), (1, 2));

    // Eine Leiterbahn eines fremden Netzes verbindet nichts.
    let foreign = status(json!({"pads": pads(), "tracks": [
        track("t1", "X", "F.Cu", (0, 0), (10 * MM, 0)),
    ]}));
    assert_eq!(xy(&foreign, "N"), (0, 2));
}

/// @relation(RTE-012, scope=function)
#[test]
fn via_wechselt_die_lage() {
    let result = status(json!({
        "pads": [pad("a", "N", 0, 0, "F.Cu"), pad("b", "N", 10 * MM, 0, "B.Cu")],
        "tracks": [
            track("t1", "N", "F.Cu", (0, 0), (5 * MM, 0)),
            track("t2", "N", "B.Cu", (5 * MM, 0), (10 * MM, 0)),
        ],
        "vias": [via("v", "N", 5 * MM, 0)]
    }));
    assert_eq!(xy(&result, "N"), (2, 2));
    assert_eq!(net(&result, "N")["vias"], 1);
    assert_eq!(net(&result, "N")["routed_length"], 10 * MM);
}

/// @relation(RTE-012, SIG-020, scope=function)
#[test]
fn bogen_verbindet_und_hat_bogenlaenge() {
    let r = 5 * MM;
    let result = status(json!({
        "pads": [pad("a", "N", 0, 0, "F.Cu"), pad("b", "N", 2 * r, 0, "F.Cu")],
        "tracks": [{"id": "arc", "net": "N", "layer": "F.Cu", "start": [0, 0], "mid": [r, r],
                    "end": [2 * r, 0], "width": MM / 4}]
    }));
    assert_eq!(xy(&result, "N"), (2, 2));
    let length = net(&result, "N")["routed_length"].as_f64().unwrap();
    assert!(
        (length - std::f64::consts::PI * r as f64).abs() < 10.0,
        "{length}"
    );
}

/// @relation(RTE-011, scope=function)
#[test]
fn kupferflaeche_verbindet_pads_und_vias() {
    // RTE-011: Fläche auf B.Cu, zwei Pads auf F.Cu über je ein Via angebunden,
    // ein Durchsteck-Pad liegt mit Wärmefalle in der Fläche.
    let fill = json!({
        "outline": [[-5 * MM, -5 * MM], [35 * MM, -5 * MM], [35 * MM, 5 * MM], [-5 * MM, 5 * MM]],
        // Freistellung um das Durchsteck-Pad, zwei Stege bleiben stehen.
        "holes": [
            [[19 * MM, -MM], [21 * MM, -MM], [21 * MM, -MM / 10], [19 * MM, -MM / 10]],
            [[19 * MM, MM / 10], [21 * MM, MM / 10], [21 * MM, MM], [19 * MM, MM]]
        ]
    });
    let tht = json!({
        "id": "c", "net": "GND", "position": [20 * MM, 0], "drill": [MM / 2, MM / 2],
        "shapes": [
            {"layer": "F.Cu", "polygons": [rect(20 * MM, 0, MM, MM)]},
            {"layer": "B.Cu", "polygons": [rect(20 * MM, 0, MM, MM)]}
        ]
    });
    let board = |zones: Value| {
        json!({
            "pads": [pad("a", "GND", 0, 0, "F.Cu"), pad("b", "GND", 30 * MM, 0, "F.Cu"), tht],
            "tracks": [
                track("t1", "GND", "F.Cu", (0, 0), (0, 2 * MM)),
                track("t2", "GND", "F.Cu", (30 * MM, 0), (30 * MM, 2 * MM)),
            ],
            "vias": [via("v1", "GND", 0, 2 * MM), via("v2", "GND", 30 * MM, 2 * MM)],
            "zones": zones
        })
    };

    let without = status(board(json!([])));
    assert_eq!(xy(&without, "GND"), (1, 3));

    let with = status(board(json!([
        {"id": "z", "net": "GND", "fills": [{"layer": "B.Cu", "polygons": [fill.clone()]}]}
    ])));
    assert_eq!(xy(&with, "GND"), (3, 3));
    assert_eq!(net(&with, "GND")["routed_length"], 4 * MM);

    // Eine Fläche eines anderen Netzes verbindet nichts.
    let foreign = status(board(json!([
        {"id": "z", "net": "VCC", "fills": [{"layer": "B.Cu", "polygons": [fill]}]}
    ])));
    assert_eq!(xy(&foreign, "GND"), (1, 3));
}

/// @relation(RTE-011, scope=function)
#[test]
fn leiterbahn_schliesst_nur_mit_dem_ende_an_eine_kupferflaeche_an() {
    let board = |end_x: i64| {
        json!({
            "pads": [pad("a", "GND", 0, 0, "F.Cu"), pad("b", "GND", 20 * MM, 0, "B.Cu")],
            "tracks": [track("t", "GND", "B.Cu", (20 * MM, 0), (end_x, 0))],
            "vias": [via("v", "GND", 0, 0)],
            "zones": [{"id": "z", "net": "GND",
                       "fills": [{"layer": "B.Cu", "polygons": [rect(0, 0, 10 * MM, 10 * MM)]}]}]
        })
    };
    // Das Ende liegt in der Fläche.
    assert_eq!(xy(&status(board(4 * MM)), "GND"), (2, 2));
    // Das Ende liegt vor der Fläche.
    assert_eq!(xy(&status(board(6 * MM)), "GND"), (1, 2));
}

/// @relation(RTE-011, scope=function)
#[test]
fn aneinanderstossende_kupferflaechen_und_ueberlappende_pads_sind_verbunden() {
    let zones = json!({
        "pads": [pad("a", "GND", 0, 0, "F.Cu"), pad("b", "GND", 20 * MM, 0, "F.Cu")],
        "zones": [
            {"id": "z1", "net": "GND", "fills": [{"layer": "F.Cu", "polygons": [rect(0, 0, 20 * MM, 4 * MM)]}]},
            {"id": "z2", "net": "GND", "fills": [{"layer": "F.Cu", "polygons": [rect(20 * MM, 0, 20 * MM, 4 * MM)]}]}
        ]
    });
    assert_eq!(xy(&status(zones), "GND"), (2, 2));

    // Zwei Pads im Abstand von 0,8 mm, jedes 1 mm breit.
    let pads =
        json!({"pads": [pad("a", "N", 0, 0, "F.Cu"), pad("b", "N", 8 * MM / 10, 0, "F.Cu")]});
    assert_eq!(xy(&status(pads), "N"), (2, 2));
}

/// @relation(RTE-012, scope=function)
#[test]
fn grafik_auf_kupfer_verbindet() {
    let board = |net: &str| {
        json!({
            "pads": [pad("a", "N", 0, 0, "F.Cu"), pad("b", "N", 10 * MM, 0, "F.Cu")],
            "graphics": [{"id": "g", "net": net, "layer": "F.Cu",
                          "polygons": [rect(5 * MM, 0, 10 * MM, MM / 2)],
                          "strokes": [{"points": [[0, 0], [10 * MM, 0]], "width": MM / 5}]}]
        })
    };
    assert_eq!(xy(&status(board("N")), "N"), (2, 2));
    assert_eq!(xy(&status(board("X")), "N"), (0, 2));
    assert_eq!(
        net(&status(board("N")), "N")["routed_length"],
        0,
        "Grafik ist keine Leiterbahn"
    );
}

/// @relation(RTE-011, scope=function)
#[test]
fn inseln_einer_kupferflaeche_zaehlen_einzeln() {
    let island = |x: i64| rect(x, 0, 4 * MM, 4 * MM);
    let result = status(json!({
        "pads": [pad("a", "GND", 0, 0, "F.Cu"), pad("b", "GND", 10 * MM, 0, "F.Cu")],
        "zones": [{"id": "z", "net": "GND",
                   "fills": [{"layer": "F.Cu", "polygons": [island(0), island(10 * MM)]}]}]
    }));
    assert_eq!(xy(&result, "GND"), (0, 2));
}

/// @relation(RTE-010, scope=function)
#[test]
fn endpunkte_nach_rte_010() {
    let mut nc = pad("nc", "unconnected-(U1-Pad7)", 0, 5 * MM, "F.Cu");
    nc["no_connect"] = json!(true);
    let mut free = pad("free", "", 0, 9 * MM, "F.Cu");
    free["net"] = json!("");
    let result = status(json!({
        "pads": [
            pad("a", "A", 0, 0, "F.Cu"), pad("b", "A", 3 * MM, 4 * MM, "F.Cu"),
            pad("s", "SINGLE", 20 * MM, 0, "F.Cu"), nc, free
        ]
    }));
    let names: Vec<&str> = result["nets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["A", "SINGLE"],
        "nach Name sortiert, ohne No-Connect und ohne Netz"
    );
    assert_eq!(net(&result, "A")["min_length"], 5 * MM);
    assert_eq!(net(&result, "SINGLE")["state"], "single");
    assert_eq!(xy(&result, "SINGLE"), (0, 1));
}

/// @relation(SIG-019, scope=function)
#[test]
fn spannbaum_ueber_mehrere_endpunkte() {
    // Quadrat mit 10 mm Kante: drei Kanten genügen.
    let result = status(json!({"pads": [
        pad("a", "N", 0, 0, "F.Cu"), pad("b", "N", 10 * MM, 0, "F.Cu"),
        pad("c", "N", 10 * MM, 10 * MM, "F.Cu"), pad("d", "N", 0, 10 * MM, "F.Cu")
    ]}));
    assert_eq!(net(&result, "N")["min_length"], 30 * MM);
}

/// @relation(RTE-007, scope=function)
#[test]
fn gesperrte_elemente_werden_gezaehlt() {
    let mut locked = track("t", "N", "F.Cu", (0, 0), (10 * MM, 0));
    locked["locked"] = json!(true);
    let result = status(json!({
        "pads": [pad("a", "N", 0, 0, "F.Cu"), pad("b", "N", 10 * MM, 0, "F.Cu")],
        "tracks": [locked]
    }));
    assert_eq!(net(&result, "N")["locked"], 1);
}

/// @relation(RTE-012, scope=function)
#[test]
fn detail_nennt_die_gruppen() {
    let board = json!({
        "layers": [{"name": "F.Cu"}],
        "pads": four_pads(),
        "tracks": [track("t0", "N", "F.Cu", (0, 0), (10 * MM, 0))]
    });
    let request = json!({"schema": 1, "command": "status", "detail": true, "board": board});
    let response = serde_json::to_value(handle(&request.to_string())).unwrap();
    assert_eq!(
        response["result"]["nets"][0]["islands"],
        json!([["p0", "p1"], ["p2"], ["p3"]])
    );
}

/// @relation(RK-075, scope=function)
#[test]
fn reihenfolge_der_eingabe_aendert_das_ergebnis_nicht() {
    // RK-075: KiCad darf Elemente in anderer Reihenfolge liefern.
    let mut pads = four_pads();
    let mut tracks = vec![
        track("t0", "N", "F.Cu", (0, 0), (10 * MM, 0)),
        track("t2", "N", "F.Cu", (20 * MM, 0), (30 * MM, 0)),
    ];
    let forward = status(json!({"pads": pads.clone(), "tracks": tracks.clone()}));
    pads.reverse();
    tracks.reverse();
    let backward = status(json!({"pads": pads, "tracks": tracks}));
    assert_eq!(forward, backward);
}

/// @relation(ARCH-014, scope=function)
#[test]
fn fehler_kommen_als_antwort() {
    let answer = |text: &str| serde_json::to_value(handle(text)).unwrap();
    assert_eq!(answer("kein json")["error"]["code"], "invalid_request");
    assert_eq!(
        answer(r#"{"schema": 99, "command": "status"}"#)["error"]["code"],
        "unsupported_schema"
    );
    assert_eq!(
        answer(r#"{"schema": 1, "command": "tanzen"}"#)["error"]["code"],
        "unknown_command"
    );
    assert_eq!(
        answer(r#"{"schema": 1, "command": "status"}"#)["error"]["code"],
        "invalid_request"
    );
    let bad_layer = json!({"schema": 1, "command": "status", "board": {
        "layers": [{"name": "F.Cu"}],
        "tracks": [track("t", "N", "Q.Cu", (0, 0), (MM, 0))]
    }});
    let response = answer(&bad_layer.to_string());
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "invalid_board");
}

#[test]
fn netz_ohne_endpunkt_bleibt_mit_leiterbahnen_sichtbar() {
    let result = status(json!({
        "pads": [pad("a", "A", 0, 0, "F.Cu"), pad("b", "A", 5 * MM, 0, "F.Cu")],
        "tracks": [track("t", "REST", "F.Cu", (0, 9 * MM), (4 * MM, 9 * MM))]
    }));
    let rest = net(&result, "REST");
    assert_eq!(xy(&result, "REST"), (0, 0));
    assert_eq!(rest["state"], "single");
    assert_eq!(rest["tracks"], 1);
    assert_eq!(rest["routed_length"], 4 * MM);
}

/// @relation(RK-035, scope=function)
#[test]
fn anschlussart_des_pads_an_die_kupferflaeche() {
    // RK-035: Drei Pads liegen in der Füllung der Fläche. Das erste hat
    // die Anschlussart des Falls, die anderen schließen vollflächig an.
    let board = |first: Value, zone: Value| {
        let mut a = pad("1", "GND", 0, 0, "F.Cu");
        a["zone_connection"] = first;
        let solid = |id: &str, x: i64| {
            let mut p = pad(id, "GND", x, 0, "F.Cu");
            p["zone_connection"] = json!("solid");
            p
        };
        let mut z = json!({"id": "z", "net": "GND",
            "fills": [{"layer": "F.Cu", "polygons": [rect(10 * MM, 0, 30 * MM, 4 * MM)]}]});
        z["pad_connection"] = zone;
        json!({
            "pads": [a, solid("2", 10 * MM), solid("3", 20 * MM)],
            "zones": [z]
        })
    };
    let connected = |first: Value, zone: Value| xy(&status(board(first, zone)), "GND");
    // Ohne Angabe, mit Wärmefallen und vollflächig verbindet die Füllung.
    assert_eq!(connected(json!(null), json!(null)), (3, 3));
    assert_eq!(connected(json!("thermal"), json!(null)), (3, 3));
    assert_eq!(connected(json!("solid"), json!("none")), (3, 3));
    // Ein Pad ohne Anschluss an Flächen ist nicht verbunden, auch wenn die
    // Füllung es berührt.
    assert_eq!(connected(json!("none"), json!(null)), (2, 3));
    // Die Vorgabe der Fläche gilt für Pads ohne eigene Angabe.
    assert_eq!(connected(json!(null), json!("none")), (2, 3));
    // Die Angabe am Pad geht vor.
    assert_eq!(connected(json!("thermal"), json!("none")), (3, 3));
}

/// @relation(SIG-025, SIG-029, scope=function)
#[test]
fn endpunkte_und_laenge_je_lage() {
    // SIG-025: Endpunkte mit Bauteil und Nummer, ohne Pads mit No-Connect.
    // SIG-029: Länge je Lage in der Reihenfolge des Lagenaufbaus, Lagen ohne
    // Leiterbahn fehlen, die Summe ist die geroutete Länge.
    let part = |id: &str, component: &str, number: &str, x: i64| {
        let mut p = pad(id, "N", x, 0, "F.Cu");
        p["component"] = json!(component);
        p["number"] = json!(number);
        p
    };
    let mut unused = part("p4", "U1", "9", 40 * MM);
    unused["no_connect"] = json!(true);
    let board = json!({
        "layers": [{"name": "F.Cu"}, {"name": "In1.Cu"}, {"name": "B.Cu"}],
        "pads": [part("p1", "U1", "7", 0), part("p2", "R10", "1", 10 * MM),
                 part("p3", "U1", "3", 20 * MM), unused],
        "tracks": [
            track("t1", "N", "B.Cu", (0, 0), (3 * MM, 4 * MM)),
            track("t2", "N", "F.Cu", (0, 0), (10 * MM, 0)),
            track("t3", "N", "F.Cu", (10 * MM, 0), (10 * MM, 1_500_000)),
        ],
    });
    let result = status(board);
    let n = net(&result, "N");
    assert_eq!(n["pads"], json!([["R10", "1"], ["U1", "3"], ["U1", "7"]]));
    assert_eq!(
        n["layers"],
        json!([{"name": "F.Cu", "length": 11_500_000}, {"name": "B.Cu", "length": 5 * MM}])
    );
    assert_eq!(n["routed_length"], 16_500_000);
    // Ohne Leiterbahn gibt es keine Lage.
    let none = status(json!({"pads": four_pads()}));
    assert_eq!(net(&none, "N")["layers"], json!([]));
}
