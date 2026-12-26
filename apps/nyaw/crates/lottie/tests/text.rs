//! テキストの配置。文字の形は、JSON に入っているものと、フォントのファイルから読むものの両方で確かめる。

use lottie::{Animation, Error, Pixmap, Resource};
use serde_json::{Value, json};

const FONT: &[u8] = include_bytes!("../../design/fonts/0xProto-Regular.ttf");

/// 1 行のテキストの層を置いた、100×100 の合成。`document` は書式に足す項目、`text` はテキストに足す項目。
fn file(words: &str, document: Value, text: Value) -> Value {
    let mut s = json!({"t": words, "f": "F", "s": 20, "fc": [1, 0, 0], "j": 0});
    s.as_object_mut()
        .unwrap()
        .extend(document.as_object().unwrap().clone());
    let mut t = json!({"a": [], "m": {}, "d": {"k": [{"t": 0, "s": s}]}});
    t.as_object_mut()
        .unwrap()
        .extend(text.as_object().unwrap().clone());
    json!({
        "w": 100, "h": 100, "fr": 30, "ip": 0, "op": 60,
        "layers": [{"ty": 5, "ind": 1, "ip": 0, "op": 60, "st": 0, "ks": {"p": {"k": [0, 50, 0]}}, "t": t}],
        "fonts": {"list": [{"fName": "F", "fFamily": "F", "fStyle": "Regular", "fPath": "f.ttf", "ascent": 75}]},
        "chars": [
            // 幅 60 のうち、左の 50 を塗る。高さは 80
            {"ch": "A", "fFamily": "F", "style": "Regular", "w": 60, "data": {"shapes": [
                {"ty": "rc", "p": {"k": [25, -40]}, "s": {"k": [50, 80]}}]}},
            {"ch": " ", "fFamily": "F", "style": "Regular", "w": 30, "data": {}},
            {"ch": "é", "fFamily": "F", "style": "Regular", "w": 60, "data": {"shapes": [
                {"ty": "rc", "p": {"k": [25, -40]}, "s": {"k": [50, 80]}}]}},
        ],
    })
}

fn draw(file: &Value) -> Pixmap {
    let animation = Animation::from_json(&file.to_string()).unwrap_or_else(|e| panic!("{e}"));
    animation.render(0., 100, 100).unwrap()
}

/// `y` の行で、塗られている区間（始まりと終わり）。
fn spans(pixmap: &Pixmap, y: u32) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for x in (0..pixmap.width()).filter(|x| pixmap.pixel(*x, y).unwrap().alpha() > 127) {
        match out.last_mut().filter(|(_, end)| *end == x) {
            Some((_, end)) => *end += 1,
            None => out.push((x, x + 1)),
        }
    }
    out
}

#[test]
fn letters_advance_by_their_width() {
    let row = |words: &str, document: Value| spans(&draw(&file(words, document, json!({}))), 45);
    assert_eq!(row("AA", json!({})), [(0, 10), (12, 22)]);
    assert_eq!(row("A A", json!({})), [(0, 10), (18, 28)]);
    // 字間は、文字の大きさの 1/1000 で書く
    assert_eq!(row("AA", json!({"tr": 200})), [(0, 10), (16, 26)]);
    assert_eq!(row("AA", json!({"s": 30})), [(0, 15), (18, 33)]);
    // 結合文字は、前の文字と 1 つのまとまりになる
    let mut combined = file("e\u{301}A", json!({}), json!({}));
    combined["chars"][2]["ch"] = json!("e\u{301}");
    assert_eq!(spans(&draw(&combined), 45), [(0, 10), (12, 22)]);
}

/// 揃え方と、最後の行の扱い。折り返す枠の幅は 60。
#[test]
fn lines_are_justified_in_their_box() {
    let rows = |justify: i64| {
        let boxed = json!({"j": justify, "sz": [60, 90], "ps": [10, -40], "lh": 25});
        let pixmap = draw(&file("AA AA A", boxed, json!({})));
        // 1 行目と 2 行目の、塗られた範囲
        [20, 45].map(|y| {
            let row = spans(&pixmap, y);
            (row.first().map(|s| s.0), row.last().map(|s| s.1), row.len())
        })
    };
    let left = rows(0);
    assert_eq!(left[0], (Some(10), Some(62), 4));
    assert_eq!(left[1], (Some(10), Some(20), 1));
    // 右、中央
    let (right, center) = (rows(1), rows(2));
    assert!(
        right[1].0 > Some(50) && right[1].0 > center[1].0 && center[1].0 > left[1].0,
        "{right:?} {center:?}"
    );
    // 両端揃えは、最後の行だけ、左、右、中央、両端に分かれる
    for (justify, last) in [(3, &left), (4, &right), (5, &center)] {
        let full = rows(justify);
        assert!(
            full[0].0 == Some(10) && full[0].1 >= Some(66),
            "{justify}: {full:?}"
        );
        assert_eq!(full[1], last[1], "{justify}");
    }
}

/// 空白のない長い語は、枠の幅で切る。改行の後は、また左から並べる。
#[test]
fn words_break_when_they_do_not_fit() {
    let boxed = |words: &str| {
        draw(&file(
            words,
            json!({"sz": [30, 90], "ps": [0, -40], "lh": 20}),
            json!({}),
        ))
    };
    let rows = |p: &Pixmap| [20, 40, 60].map(|y| spans(p, y).len());
    assert_eq!(rows(&boxed("AAAAA")), [2, 2, 1]);
    assert_eq!(rows(&boxed("A AAA")), [1, 2, 1]);
    assert_eq!(rows(&boxed("A\rAAA")), [1, 2, 1]);
    assert_eq!(rows(&boxed("AA A")), [2, 1, 0]);
}

/// ぼかした文字も、画面の端で切れた所は、広い画面で描いたものと同じになる。
#[test]
fn effects_on_text_cover_every_letter() {
    let styled = |x: f64, size: u32| {
        let mut file = file("AAAAAAAA", json!({"s": 40}), json!({}));
        file["layers"][0]["ef"] = json!([{"ty": 29, "ef": [{"ty": 0, "v": {"k": 15}}]}]);
        file["layers"][0]["ks"]["p"] = json!({"k": [x, x + 80., 0]});
        (file["w"], file["h"]) = (size.into(), size.into());
        Animation::from_json(&file.to_string())
            .unwrap()
            .render(0., size, size)
            .unwrap()
    };
    let (small, large) = (styled(-50., 100), styled(50., 300));
    for (x, y) in (0..100).flat_map(|x| (0..100).step_by(7).map(move |y| (x, y))) {
        let alpha = |p: &Pixmap, by: u32| p.pixel(x + by, y + by).unwrap().alpha();
        assert!(
            alpha(&small, 0).abs_diff(alpha(&large, 100)) <= 3,
            "{x} {y}"
        );
    }
    assert!(small.data().iter().any(|v| *v > 100));
}

/// アニメーターは、選んだ文字だけを変える。
#[test]
fn animators_change_the_selected_letters() {
    let animated = |a: Value, s: Value| {
        let text = json!({"a": [{"a": a, "s": s}]});
        draw(&file("AAA", json!({}), text))
    };
    let first = json!({"t": 0, "b": 1, "r": 1, "s": {"k": 0}, "e": {"k": 34}});
    let color = |p: &Pixmap, x: u32| {
        p.pixel(x, 45)
            .map(|c| [c.red(), c.green(), c.blue(), c.alpha()])
            .unwrap()
    };
    let blue = animated(json!({"fc": {"k": [0, 0, 1, 1]}}), first.clone());
    assert!(color(&blue, 5)[2] > 240 && color(&blue, 30) == [255, 0, 0, 255]);
    // 塗りの色は、色相だけを変えることもできる
    let green = animated(json!({"fh": {"k": 120}}), json!({}));
    assert_eq!(color(&green, 5), [0, 255, 0, 255]);
    let lifted = animated(json!({"p": {"k": [0, 30, 0]}}), first);
    assert_eq!((spans(&lifted, 45).len(), spans(&lifted, 75).len()), (2, 1));
    let blurred = animated(json!({"bl": {"k": [20, 20]}}), json!({}));
    assert!(
        (1..200).contains(&color(&blurred, 11)[3]),
        "{:?}",
        color(&blurred, 11)
    );
    let unknown = file(
        "A",
        json!({}),
        json!({"a": [{"a": {"zz": {"k": 1}}, "s": {}}]}),
    );
    assert!(matches!(
        Animation::from_json(&unknown.to_string()),
        Err(Error::Unsupported(_))
    ));
}

/// キーフレームにせずに書かれた、古い書き方の書式も読む。
#[test]
fn documents_without_keys_are_read() {
    let mut old = file("AA", json!({}), json!({}));
    let document = old["layers"][0]["t"]["d"]["k"][0]["s"].take();
    old["layers"][0]["t"]["d"] = document;
    assert_eq!(spans(&draw(&old), 45), [(0, 10), (12, 22)]);
}

/// 文字の形が JSON になければ、フォントのファイルから読む。
#[test]
fn fonts_are_loaded_by_the_caller() {
    let mut file = file("HH", json!({"s": 50}), json!({}));
    file.as_object_mut().unwrap().remove("chars");
    let load = |wanted: Resource| match wanted {
        Resource::Font {
            family: "F",
            style: "Regular",
            path: "f.ttf",
        } => Some(FONT.to_vec()),
        other => panic!("{other:?}"),
    };
    let animation = Animation::from_json_with(&file.to_string(), &load).unwrap();
    let pixmap = animation.render(0., 100, 100).unwrap();
    // 等幅の文字なので、2 文字目は 1 文字目と同じ形を、幅の分だけずらしたものになる。H は縦の線が 2 本ある
    let row = spans(&pixmap, 45);
    assert_eq!(row.len(), 4, "{row:?}");
    assert_eq!(row[2].0 - row[0].0, row[3].0 - row[1].0);
    assert!((25..=35).contains(&(row[2].0 - row[0].0)), "{row:?}");
    // 横の線は、縦の線の間をつなぐ
    assert!((15..50).any(|y| spans(&pixmap, y).len() == 2));
    // 曲線のある文字（中が抜けている）と、形のない文字
    file["layers"][0]["t"]["d"]["k"][0]["s"]["t"] = json!("O");
    let round = Animation::from_json_with(&file.to_string(), &load).unwrap();
    assert_eq!(spans(&round.render(0., 100, 100).unwrap(), 32).len(), 2);
    file["layers"][0]["t"]["d"]["k"][0]["s"]["t"] = json!("\u{10FFFD}");
    assert!(matches!(
        Animation::from_json_with(&file.to_string(), &load),
        Err(Error::Unsupported(_))
    ));
    // 読めないフォントは、渡されなかったのと同じに扱う
    let broken = Animation::from_json_with(&file.to_string(), &|_| Some(vec![1, 2, 3]));
    assert!(matches!(broken, Err(Error::Unsupported(_))));
}

/// 色相、彩度、明度のアニメーターは、どの色からでも変えられる。塗りも線も、なければアニメーターの色で現れる。
#[test]
fn colors_shift_around_the_wheel() {
    let shifted = |from: [f64; 3], a: Value| {
        let text = json!({"a": [{"a": a, "s": {}}]});
        let pixmap = draw(&file("A", json!({"fc": from}), text));
        let c = pixmap.pixel(5, 45).unwrap();
        [c.red(), c.green(), c.blue()]
    };
    let hue = |by: f64| json!({"fh": {"k": by}});
    assert_eq!(shifted([1., 0., 0.], hue(240.)), [0, 0, 255]);
    assert_eq!(shifted([0., 1., 0.], hue(120.)), [0, 0, 255]);
    assert_eq!(shifted([0., 0., 1.], hue(120.)), [255, 0, 0]);
    assert_eq!(
        shifted([0., 0., 1.], json!({"fb": {"k": -50}})),
        [0, 0, 128]
    );
    assert_eq!(
        shifted([0., 1., 0.], json!({"fs": {"k": -100}})),
        [255, 255, 255]
    );
    assert_eq!(
        shifted([1., 0., 0.], json!({"fc": {"k": [0, 1, 0]}})),
        [0, 255, 0]
    );
    let mut bare = file(
        "A",
        json!({}),
        json!({"a": [{"a": {"fc": {"k": [0, 0, 1]}}, "s": {}}]}),
    );
    bare["layers"][0]["t"]["d"]["k"][0]["s"]
        .as_object_mut()
        .unwrap()
        .remove("fc");
    assert_eq!(draw(&bare).pixel(5, 45).map(|c| c.blue()), Some(255));
}

/// 文字の形に合成を使うときも、文字ごとの不透明度が掛かる。
#[test]
fn letters_made_of_compositions_fade() {
    let mut file = file(
        "AA",
        json!({}),
        json!({"a": [{"a": {"o": {"k": 50}}, "s": {"t": 0, "b": 1, "r": 1, "s": {"k": 0}, "e": {"k": 50}}}]}),
    );
    file["assets"] = json!([{"id": "part", "layers": [
        {"ty": 1, "ind": 1, "ip": 0, "op": 60, "st": 0, "sw": 50, "sh": 80, "sc": "#00ff00", "ks": {"p": {"k": [0, -80, 0]}}}]}]);
    file["chars"][0] = json!({"ch": "A", "fFamily": "F", "style": "Regular", "w": 60, "t": 1, "data": {"refId": "part", "ip": 0, "op": 60, "st": 0, "ks": {}}});
    let pixmap = draw(&file);
    let alpha = |x: u32| pixmap.pixel(x, 45).unwrap().alpha();
    assert!(
        alpha(5).abs_diff(128) <= 1 && alpha(17) == 255 && alpha(11) == 0,
        "{} {}",
        alpha(5),
        alpha(17)
    );
}

/// パスに沿う文字は、線の上に並び、揃え方と字間にも従う。閉じた線では、端を超えると先頭へ回り込む。
#[test]
fn letters_follow_a_path() {
    let line = |closed: bool| {
        let v = json!([[10, 10], [90, 10], [90, 70]]);
        json!([{"mode": "n", "o": {"k": 100}, "pt": {"k": {"c": closed, "v": v, "i": [[0, 0], [0, 0], [0, 0]], "o": [[0, 0], [0, 0], [0, 0]]}}}])
    };
    let followed = |words: &str, justify: i64, path: Value, animators: Value, closed: bool| {
        let mut p = json!({"m": 0, "p": {"k": 1}});
        p.as_object_mut()
            .unwrap()
            .extend(path.as_object().unwrap().clone());
        let mut file = file(
            words,
            json!({"j": justify}),
            json!({"p": p, "a": animators}),
        );
        file["layers"][0]["ks"] = json!({"p": {"k": [0, 20, 0]}});
        file["layers"][0]["masksProperties"] = line(closed);
        draw(&file)
    };
    let filled = |p: &Pixmap| -> Vec<(u32, u32)> {
        (0..100 * 100)
            .map(|n| (n % 100, n / 100))
            .filter(|(x, y)| p.pixel(*x, *y).unwrap().alpha() > 127)
            .collect()
    };
    // 最初の文字は、横の線の上（y は 30 まで）に並ぶ
    let plain = filled(&followed("AA", 0, json!({}), json!([]), false));
    let right = |all: &[(u32, u32)]| all.iter().map(|p| p.0).max().unwrap();
    let low = |all: &[(u32, u32)]| all.iter().map(|p| p.1).max().unwrap();
    assert!(
        right(&plain) < 40 && low(&plain) <= 30,
        "{} {}",
        right(&plain),
        low(&plain)
    );
    // 右揃えは線の終わり（縦の線）に、中央揃えは真ん中に並ぶ
    let ended = filled(&followed("AA", 1, json!({}), json!([]), false));
    let centered = filled(&followed("AA", 2, json!({}), json!([]), false));
    assert!(
        low(&ended) > 80 && right(&ended) > 90,
        "{} {}",
        low(&ended),
        right(&ended)
    );
    assert!(right(&centered) > right(&plain) && low(&centered) < low(&ended));
    // 字間を広げると、先の文字が進む（左揃えのパスでは、lottie-web と同じく掛からない）
    let spaced = |justify: i64| {
        let animators = json!([{"a": {"t": {"k": 20}}, "s": {}}]);
        filled(&followed("AA", justify, json!({}), animators, false))
    };
    assert!(
        low(&spaced(2)) > low(&centered) + 15,
        "{} {}",
        low(&spaced(2)),
        low(&centered)
    );
    assert_eq!(spaced(0), plain);
    // 線を 1 周した先は、始まりと同じ所になる
    let around = 80. + 60. + 80f64.hypot(60.);
    let start = filled(&followed("A", 0, json!({"f": {"k": 0}}), json!([]), true));
    let wrapped = filled(&followed(
        "A",
        0,
        json!({"f": {"k": around}}),
        json!([]),
        true,
    ));
    let same = start.iter().filter(|p| wrapped.contains(p)).count();
    assert!(same * 10 > start.len() * 8, "{same} / {}", start.len());
    // 逆向きの線では、終わりから並ぶ
    assert!(
        low(&filled(&followed(
            "A",
            0,
            json!({"r": {"k": 1}}),
            json!([]),
            false
        ))) > 80
    );
}
