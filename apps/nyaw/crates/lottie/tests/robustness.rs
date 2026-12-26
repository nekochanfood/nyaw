//! 壊れた素材や、描き終わらない素材でも、止まったり落ちたりしないこと。

use std::sync::mpsc;
use std::time::Duration;

use lottie::{Animation, Error};
use serde_json::{Value, json};

fn file(layers: Value, assets: Value) -> Value {
    json!({"w": 40, "h": 40, "fr": 30, "ip": 0, "op": 60, "layers": layers, "assets": assets})
}

fn shapes(list: Value) -> Value {
    json!({"ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0, "ks": {}, "shapes": list})
}

fn rect() -> Value {
    json!({"ty": "rc", "p": {"k": [20, 20]}, "s": {"k": [20, 20]}})
}

fn fill() -> Value {
    json!({"ty": "fl", "c": {"k": [1, 0, 0]}, "o": {"k": 100}})
}

fn solid() -> Value {
    json!({"ty": 1, "ind": 1, "ip": 0, "op": 60, "st": 0, "sw": 40, "sh": 40, "sc": "#ff0000", "ks": {}})
}

/// 読み込んで、1 フレームを描く。スタックが標準の大きさ（2 MiB）のスレッドで行い、30 秒で終わらなければ失敗にする。
fn play(file: Value) -> Result<Vec<u8>, String> {
    let (done, wait) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let drawn = Animation::from_json(&file.to_string()).map(|a| {
                a.render(7., 40, 40)
                    .map(|p| p.data().to_vec())
                    .unwrap_or_default()
            });
            // 大きな JSON を片付ける時間は含めない
            done.send(drawn.map_err(|e| match e {
                Error::Unsupported(why) => format!("対応していない: {why}"),
                other => other.to_string(),
            }))
            .unwrap();
        });
    let out = wait
        .recv_timeout(Duration::from_secs(30))
        .expect("終わらないか、途中で落ちた");
    thread.unwrap().join().unwrap();
    out
}

#[track_caller]
fn refused(file: Value) {
    let got = play(file).map(|p| p.len());
    assert!(
        got.as_ref().is_err_and(|e| e.starts_with("対応していない")),
        "{got:?}"
    );
}

#[track_caller]
fn drawn(file: Value) {
    let got = play(file);
    assert!(
        got.as_ref().is_ok_and(|p| p.iter().any(|v| *v > 0)),
        "{:?}",
        got.map(|p| p.len())
    );
}

/// 前の合成を `times` 回ずつ使う合成を、`count` 個つなげる。
fn nested(count: usize, times: usize, extra: Value) -> Value {
    let layer = |ind: usize, id: String| {
        let mut layer = json!({"ty": 0, "ind": ind, "refId": id, "ip": 0, "op": 60, "st": 0, "w": 40, "h": 40, "ks": {}});
        layer
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        layer
    };
    let mut assets = vec![json!({"id": "0", "layers": [solid()]})];
    assets.extend((1..=count).map(|n| {
        let layers: Vec<Value> = (1..=times).map(|k| layer(k, (n - 1).to_string())).collect();
        json!({"id": n.to_string(), "layers": layers})
    }));
    file(json!([layer(1, count.to_string())]), assets.into())
}

/// 参照を重ねて倍々に増える層と、深すぎる入れ子は断る。ふつうの入れ子は描ける。
#[test]
fn multiplying_compositions_are_refused() {
    let plain = json!({});
    drawn(nested(6, 2, plain.clone()));
    refused(nested(40, 2, plain.clone()));
    // 1 回ずつの参照は、上限の深さまで描ける
    drawn(nested(95, 1, plain.clone()));
    drawn(nested(95, 1, json!({"ks": {"o": {"k": 99}}, "bm": 1})));
    drawn(nested(
        95,
        1,
        json!({"ef": [{"ty": 29, "ef": [{"v": {"k": 1}}]}]}),
    ));
    refused(nested(2_000, 1, plain));
    // 画面からはみ出すグラデーションオーバーレイは、入れ子のたびに 2 回描く
    let shade =
        json!({"ty": 8, "o": {"k": 100}, "gf": {"p": 2, "k": {"k": [0, 1, 0, 0, 1, 0, 0, 1]}}});
    let shaded = json!({"sy": [shade], "ks": {"s": {"k": [110, 110, 100]}}});
    drawn(nested(8, 1, shaded.clone()));
    refused(nested(40, 1, shaded));
    // モーションブラーは、入れ子のたびに回数が掛かる
    let mut blurred = nested(5, 1, json!({"mb": true}));
    blurred["mb"] = json!({"sa": 180, "sp": 0, "spf": 16});
    refused(blurred);
}

/// いちばん深い入れ子の中で、式がいちばん深くまで呼び出しても、スタックは足りる。
#[test]
fn the_deepest_expression_fits_inside_the_deepest_composition() {
    let deepest = "function f() { try { return f(); } catch (e) { return [1, 0]; } } f()";
    let mut file = nested(95, 1, json!({"ef": [{"ty": 29, "ef": [{"v": {"k": 1}}]}]}));
    file["assets"][0]["layers"][0]["ks"]["p"] = json!({"k": [0, 0], "x": deepest});
    drawn(file);
}

/// 型が型を参照する連なりと、親の連なり。
#[test]
fn long_chains_of_layers_are_bounded() {
    let chain = |count: usize, link: &dyn Fn(usize) -> Value| {
        let layers: Vec<Value> = (1..=count)
            .map(|n| {
                let mut layer = solid();
                layer["ind"] = json!(n);
                if n < count {
                    layer
                        .as_object_mut()
                        .unwrap()
                        .extend(link(n).as_object().unwrap().clone());
                }
                layer
            })
            .collect();
        file(layers.into(), json!([]))
    };
    let matte = |n: usize| json!({"tt": 1, "tp": n + 1, "td": i32::from(n > 1)});
    let parent = |n: usize| json!({"parent": n + 1});
    drawn(chain(50, &matte));
    refused(chain(1_000, &matte));
    drawn(chain(300, &parent));
    refused(chain(20_000, &parent));
    // 輪は、どこから始まっても見つける
    let mut looped = chain(3_000, &parent);
    looped["layers"][2_999]["parent"] = json!(1_500);
    assert!(matches!(
        Animation::from_json(&looped.to_string()),
        Err(Error::Format(_))
    ));
}

/// 文字の形に使う合成は、文字の数だけ描く。
#[test]
fn text_made_of_compositions_is_counted_by_letter() {
    let text = |letters: usize, layers: usize| {
        let mut file = file(
            json!([{"ty": 5, "ind": 1, "ip": 0, "op": 60, "st": 0, "ks": {"p": {"k": [0, 30, 0]}}, "t": {"a": [], "m": {},
                "d": {"k": [{"t": 0, "s": {"t": "A".repeat(letters), "f": "F", "s": 20}}]}}}]),
            json!([{"id": "part", "layers": vec![solid(); layers]}]),
        );
        file["fonts"] = json!({"list": [{"fName": "F", "fFamily": "F", "fStyle": ""}]});
        file["chars"] = json!([{"ch": "A", "fFamily": "F", "style": "", "w": 60, "t": 1, "data": {"refId": "part", "ip": 0, "op": 60, "st": 0, "ks": {}}}]);
        file
    };
    drawn(text(3, 2));
    refused(text(2_000, 100));
}

/// 数を増やす項目を重ねた形は、読み込むときに断る。数を式で決めたものは、上限までで止まる。
#[test]
fn multiplying_shapes_are_bounded() {
    let repeat = |count: Value| json!({"ty": "rp", "c": count, "tr": {"p": {"k": [1, 0]}}});
    let zigzag = json!({"ty": "zz", "s": {"k": 1}, "r": {"k": 1000}});
    let twist = json!({"ty": "tw", "a": {"k": 90}, "c": {"k": [20, 20]}});
    let layer = |items: Vec<Value>| file(json!([shapes(items.into())]), json!([]));
    refused(layer(vec![rect(), fill(), repeat(json!({"k": 1e8}))]));
    refused(layer(vec![
        rect(),
        zigzag.clone(),
        zigzag.clone(),
        zigzag.clone(),
        fill(),
    ]));
    refused(layer(
        [vec![rect()], vec![twist.clone(); 9], vec![fill()]].concat(),
    ));
    let growing = json!({"a": 1, "k": [{"t": 0, "s": [1]}, {"t": 50, "s": [1e8]}]});
    refused(layer(vec![rect(), fill(), repeat(growing)]));
    drawn(layer(vec![rect(), zigzag, fill()]));
    drawn(layer(vec![rect(), twist, fill()]));
    let by_expression = json!({"k": 1, "x": "1e9"});
    drawn(layer(vec![rect(), fill(), repeat(by_expression.clone())]));
    drawn(layer(vec![
        rect(),
        fill(),
        repeat(by_expression.clone()),
        repeat(by_expression.clone()),
    ]));
    let ridges = json!({"ty": "zz", "s": {"k": 1}, "r": by_expression});
    drawn(layer(vec![
        rect(),
        ridges.clone(),
        ridges.clone(),
        ridges,
        fill(),
    ]));
}

/// 大きすぎる数を書いた項目も、描き終わる。
#[test]
fn extreme_numbers_are_drawn_in_time() {
    for n in [1e9, 1e300, -1e300, 1e-300] {
        let styles: Vec<Value> = (0..=8)
            .map(|ty| {
                json!({"ty": ty, "s": {"k": n}, "d": {"k": n}, "a": {"k": n}, "o": {"k": 100}, "ch": {"k": n}, "r": {"k": n}, "sr": {"k": n},
                    "sf": {"k": n}, "bs": {"k": 3}, "gf": {"p": 2, "k": {"k": [0, 1, 0, 0, 1, 0, 0, 1]}}})
            })
            .collect();
        let effects: Vec<Value> = ([20, 21, 22, 23, 24, 25, 26, 29, 30, 32, 33, 35].iter())
            .map(|ty| json!({"ty": ty, "mn": "", "ef": vec![json!({"v": {"k": n}}); 12]}))
            .collect();
        for (key, list) in [("sy", styles), ("ef", effects)] {
            for one in list {
                let mut layer = solid();
                layer[key] = json!([one]);
                assert!(
                    play(file(json!([layer]), json!([]))).is_ok(),
                    "{key} {n}: {}",
                    layer[key]
                );
            }
        }
        let line = json!({"ty": "st", "c": {"k": [1, 0, 0]}, "o": {"k": 100}, "w": {"k": n}, "ml": n, "lj": 1,
            "d": [{"n": "d", "v": {"k": 1e-3}}, {"n": "g", "v": {"k": n}}]});
        for item in [
            line,
            json!({"ty": "sr", "sy": 1, "p": {"k": [n, 0]}, "pt": {"k": n}, "r": {"k": n}, "or": {"k": n}, "ir": {"k": n}}),
            json!({"ty": "op", "a": {"k": n}, "lj": 1, "ml": {"k": n}}),
            json!({"ty": "pb", "a": {"k": n}}),
            json!({"ty": "rd", "r": {"k": n}}),
            json!({"ty": "tm", "s": {"k": n}, "e": {"k": 100}, "o": {"k": n}}),
        ] {
            let layer = shapes(json!([rect(), item, fill()]));
            assert!(play(file(json!([layer]), json!([]))).is_ok(), "{n}: {item}");
        }
    }
}

/// 長い文字列を狭い枠で折り返しても、文字の数に比例する時間で終わる。
#[test]
fn long_texts_wrap_in_time() {
    let text: String = "AAAAA AA ".repeat(4_000);
    let mut file = file(
        json!([{"ty": 5, "ind": 1, "ip": 0, "op": 60, "st": 0, "ks": {}, "t": {"a": [], "m": {},
            "d": {"k": [{"t": 0, "s": {"t": text, "f": "F", "s": 10, "sz": [20, 40], "ps": [0, 0]}}]}}}]),
        json!([]),
    );
    file["fonts"] = json!({"list": [{"fName": "F", "fFamily": "F", "fStyle": ""}]});
    let glyph = json!({"shapes": [{"ty": "rc", "p": {"k": [25, -40]}, "s": {"k": [40, 80]}}]});
    file["chars"] = json!([
        {"ch": "A", "fFamily": "F", "style": "", "w": 60, "data": glyph},
        {"ch": " ", "fFamily": "F", "style": "", "w": 30, "data": {}},
    ]);
    assert!(play(file).is_ok());
}

/// 値を 1 か所ずつ壊したファイルは、断るか描くかのどちらかになり、落ちない。
#[test]
fn damaged_files_never_panic() {
    let whole: Value = serde_json::from_str(include_str!("features.json")).unwrap();
    let assets = whole["assets"].as_array().unwrap();
    let part =
        |a: &Value| a.get("layers").is_none() || a["id"].as_str().unwrap().starts_with("part-");
    let parts: Vec<Value> = assets.iter().filter(|a| part(a)).cloned().collect();
    let cells: Vec<&Value> = assets.iter().filter(|a| !part(a)).collect();
    // 乱数は、毎回同じ列になる（xorshift）
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move |most: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % most as u64) as usize
    };
    let (mut accepted, mut rejected) = (0, 0);
    for round in 0..4 {
        for cell in &cells {
            let mut layers = cell["layers"].clone();
            let mut places = Vec::new();
            pointers(&layers, String::new(), &mut places);
            for _ in 0..=round {
                let place = &places[next(places.len())];
                // 前に壊した所の中なら、もうないことがある
                let Some(at) = layers.pointer_mut(place) else {
                    continue;
                };
                *at = match next(10) {
                    0 => Value::Null,
                    1 => json!(-1),
                    2 => json!(0),
                    3 => json!(1e300),
                    4 => json!([]),
                    5 => json!({}),
                    6 => json!("x"),
                    7 => json!([1, 2]),
                    8 => json!(next(100)),
                    _ => json!({"k": [{"t": 5, "s": [next(50)]}, {"t": 5, "s": [1]}]}),
                };
            }
            let mut file = whole.clone();
            file["assets"] = parts.clone().into();
            (file["w"], file["h"]) = (40.into(), 40.into());
            file["layers"] = layers;
            match Animation::from_json(&file.to_string()) {
                Ok(animation) => {
                    accepted += 1;
                    let _ = (animation.render(5., 40, 40), animation.hit(5., 20., 20.));
                }
                Err(_) => rejected += 1,
            }
        }
    }
    assert!(accepted > 300 && rejected > 100, "{accepted} {rejected}");
}

/// `v` の中の、すべての値の場所。
fn pointers(v: &Value, at: String, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => o
            .iter()
            .for_each(|(k, v)| pointers(v, format!("{at}/{k}"), out)),
        Value::Array(list) => {
            (list.iter().enumerate()).for_each(|(n, v)| pointers(v, format!("{at}/{n}"), out));
        }
        _ => {}
    }
    if !at.is_empty() {
        out.push(at);
    }
}
