//! 層の描画の細部。画素で確かめる。

use lottie::{Animation, Pixmap};
use serde_json::{Value, json};

const RED: [u8; 4] = [255, 0, 0, 255];
const CLEAR: [u8; 4] = [0; 4];

fn file(size: (u32, u32), layers: Value, assets: Value) -> Value {
    json!({"w": size.0, "h": size.1, "fr": 30, "ip": 0, "op": 60, "layers": layers, "assets": assets})
}

fn read(file: &Value) -> Animation {
    Animation::from_json(&file.to_string()).unwrap_or_else(|e| panic!("{e}: {file}"))
}

/// 合成と同じ大きさで描く。
fn draw(file: &Value, frame: f64) -> Pixmap {
    let animation = read(file);
    let (w, h) = (animation.width as u32, animation.height as u32);
    animation.render(frame, w, h).unwrap()
}

fn at(pixmap: &Pixmap, x: u32, y: u32) -> [u8; 4] {
    let c = pixmap.pixel(x, y).unwrap();
    [c.red(), c.green(), c.blue(), c.alpha()]
}

#[track_caller]
fn near(got: [u8; 4], want: [u8; 4], by: u8) {
    let same = got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= by);
    assert!(same, "{got:?} ≠ {want:?}");
}

/// `(x, y)` に左上を置いた、赤い平面。
fn solid(x: f64, y: f64, w: u32, h: u32) -> Value {
    json!({"ty": 1, "ind": 1, "ip": 0, "op": 60, "st": 0, "sw": w, "sh": h, "sc": "#ff0000", "ks": {"p": {"k": [x, y, 0]}}})
}

fn with(mut layer: Value, key: &str, value: Value) -> Value {
    layer[key] = value;
    layer
}

fn shapes(list: Value) -> Value {
    json!({"ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0, "ks": {}, "shapes": list})
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Value {
    json!({"ty": "rc", "p": {"k": [x + w / 2., y + h / 2.]}, "s": {"k": [w, h]}})
}

fn fill() -> Value {
    json!({"ty": "fl", "c": {"k": [1, 0, 0]}, "o": {"k": 100}})
}

/// 2 枚の画像の差が最大の画素。
fn difference(a: &Pixmap, b: &Pixmap, shift: u32) -> (u8, (u32, u32)) {
    let mut most = (0, (0, 0));
    for (y, x) in (0..a.height()).flat_map(|y| (0..a.width()).map(move |x| (y, x))) {
        let (p, q) = (at(a, x, y), at(b, x + shift, y + shift));
        let d = p.iter().zip(q).map(|(p, q)| p.abs_diff(q)).max().unwrap();
        if d > most.0 {
            most = (d, (x, y));
        }
    }
    most
}

/// 画面の端で切れる層も、広い画面で描いたものの一部と同じに見える。
#[test]
fn layers_cut_by_the_edge_look_the_same() {
    let style = |v: Value| ("sy", json!([v]));
    let effect = |ty: i64, params: Value| {
        let ef: Vec<Value> = (params.as_array().unwrap().iter())
            .map(|k| json!({"ty": 0, "v": {"k": k}}))
            .collect();
        ("ef", json!([{"ty": ty, "mn": "", "ef": ef}]))
    };
    let shade = json!({"p": 2, "k": {"k": [0, 1, 1, 0, 1, 0, 0, 1]}});
    let cases = [
        (
            "境界線",
            style(json!({"ty": 0, "c": {"k": [0, 0, 1]}, "o": {"k": 100}, "s": {"k": 6}})),
        ),
        (
            "影",
            style(
                json!({"ty": 1, "c": {"k": [0, 0, 1]}, "o": {"k": 90}, "s": {"k": 8}, "d": {"k": 12}, "a": {"k": 30}}),
            ),
        ),
        (
            "内側の影",
            style(
                json!({"ty": 2, "c": {"k": [0, 0, 1]}, "o": {"k": 90}, "s": {"k": 12}, "d": {"k": 12}, "a": {"k": 30}}),
            ),
        ),
        (
            "外側の光彩",
            style(json!({"ty": 3, "c": {"k": [0, 1, 0]}, "o": {"k": 90}, "s": {"k": 12}})),
        ),
        (
            "内側の光彩",
            style(
                json!({"ty": 4, "c": {"k": [1, 1, 0]}, "o": {"k": 100}, "s": {"k": 20}, "r": {"k": 50}, "sr": {"k": 1}}),
            ),
        ),
        (
            "ベベル",
            style(
                json!({"ty": 5, "bs": {"k": 3}, "s": {"k": 8}, "ho": {"k": 80}, "so": {"k": 80}}),
            ),
        ),
        (
            "サテン",
            style(
                json!({"ty": 6, "c": {"k": [0, 0, 1]}, "o": {"k": 80}, "s": {"k": 10}, "d": {"k": 12}, "in": {"k": 0}}),
            ),
        ),
        (
            "カラー",
            style(json!({"ty": 7, "c": {"k": [0, 0, 1]}, "so": {"k": 50}})),
        ),
        (
            "線形のグラデーション",
            style(
                json!({"ty": 8, "o": {"k": 100}, "a": {"k": 30}, "s": {"k": 100}, "gt": {"k": 1}, "gf": shade}),
            ),
        ),
        (
            "円形のグラデーション",
            style(
                json!({"ty": 8, "o": {"k": 100}, "a": {"k": 0}, "s": {"k": 80}, "gt": {"k": 2}, "gf": shade}),
            ),
        ),
        (
            "反射のグラデーション",
            style(
                json!({"ty": 8, "o": {"k": 100}, "a": {"k": 90}, "s": {"k": 100}, "gt": {"k": 4}, "re": {"k": 1}, "gf": shade}),
            ),
        ),
        (
            "ひし形のグラデーション",
            style(
                json!({"ty": 8, "o": {"k": 100}, "a": {"k": 0}, "s": {"k": 100}, "gt": {"k": 5}, "of": {"k": [10, -10]}, "gf": shade}),
            ),
        ),
        ("ブラー", effect(29, json!([20, 1, 0]))),
        (
            "ドロップシャドウ",
            effect(25, json!([[0, 0, 1, 1], 200, 135, 10, 12])),
        ),
    ];
    // 左上だけ、右下だけ、四方のすべてが、画面の外に出る
    for (x, y, w, h) in [
        (-30., -20., 90, 80),
        (50., 40., 90, 80),
        (-30., -20., 170, 150),
    ] {
        for (name, (key, value)) in &cases {
            let layer = |by: f64| with(solid(x + by, y + by, w, h), key, value.clone());
            let small = draw(&file((100, 100), json!([layer(0.)]), json!([])), 0.);
            let large = draw(&file((300, 300), json!([layer(100.)]), json!([])), 0.);
            let (most, place) = difference(&small, &large, 100);
            // 範囲を縮めて調べるグラデーションは、少しだけずれる
            let slack = if name.ends_with("グラデーション") {
                6
            } else {
                3
            };
            assert!(most <= slack, "{name} {x} {y}: {place:?} で {most}");
        }
    }
}

/// 縁取りは層と一緒に透け、内側に重ならない。半透明の塗りの下にも見えない。
#[test]
fn outlines_fade_together_with_their_layer() {
    let sy = json!([{"ty": 0, "c": {"k": [0, 0, 1]}, "o": {"k": 100}, "s": {"k": 5}}]);
    let mut faded = with(solid(20., 20., 60, 60), "sy", sy.clone());
    faded["ks"]["o"] = json!({"k": 50});
    let pixmap = draw(&file((100, 100), json!([faded]), json!([])), 0.);
    near(at(&pixmap, 50, 50), [128, 0, 0, 128], 1);
    near(at(&pixmap, 17, 50), [0, 0, 128, 128], 1);
    let mut translucent = fill();
    translucent["o"] = json!({"k": 50});
    let layer = with(
        shapes(json!([rect(20., 20., 60., 60.), translucent])),
        "sy",
        sy,
    );
    let pixmap = draw(&file((100, 100), json!([layer]), json!([])), 0.);
    near(at(&pixmap, 50, 50), [128, 0, 0, 128], 1);
    near(at(&pixmap, 17, 50), [0, 0, 255, 255], 1);
}

/// ベベルは、外側にも内側にも付けられる。「枕」では、外側の光の向きが逆になる。
#[test]
fn bevels_shade_either_side() {
    let bevel = |kind: i64| {
        let sy = json!([{"ty": 5, "bs": {"k": kind}, "s": {"k": 8}, "a": {"k": 180}, "ho": {"k": 100}, "so": {"k": 100}, "sr": {"k": 200}}]);
        draw(
            &file(
                (100, 100),
                json!([with(solid(30., 30., 40, 40), "sy", sy)]),
                json!([]),
            ),
            0.,
        )
    };
    // 左からの光。左の縁の外と内、右の縁の内と外
    let at = |p: &Pixmap| [27, 32, 67, 72].map(|x| at(p, x, 50));
    let [outer, inner, both, pillow] = [1, 2, 3, 4].map(|kind| at(&bevel(kind)));
    assert_eq!((outer[1], outer[2]), (RED, RED));
    assert_eq!((inner[0], inner[3]), (CLEAR, CLEAR));
    // 光の当たる側は白く、陰の側は黒くなる
    assert!(inner[1][1] > 50 && inner[2][0] < 200, "{inner:?}");
    assert!(
        outer[0][0] > 50 && outer[3][0] < 5 && outer[3][3] > 50,
        "{outer:?}"
    );
    assert_eq!((both[0], both[1], both[3]), (outer[0], inner[1], outer[3]));
    assert!(pillow[0][0] < 5 && pillow[3][0] > 50, "{pillow:?}");
}

/// 同じ位置に置いた 2 つの色は、にじまずに切り替わる。
#[test]
fn gradients_can_change_abruptly() {
    let hard = json!({"ty": "gf", "t": 1, "s": {"k": [0, 0]}, "e": {"k": [100, 0]}, "o": {"k": 100},
        "g": {"p": 4, "k": {"k": [0, 1, 0, 0, 0.5, 1, 0, 0, 0.5, 0, 0, 1, 1, 0, 0, 1]}}});
    let pixmap = draw(
        &file(
            (100, 100),
            json!([shapes(json!([rect(0., 0., 100., 100.), hard]))]),
            json!([]),
        ),
        0.,
    );
    for x in [2, 25, 45, 48] {
        near(at(&pixmap, x, 50), RED, 2);
        near(at(&pixmap, 99 - x, 50), [0, 0, 255, 255], 2);
    }
}

/// リピーターを重ねた格子は、途中で途切れない。形のないリピーターは、何も描かない。
#[test]
fn repeated_grids_are_complete() {
    let repeat =
        |count: Value, x: f64, y: f64| json!({"ty": "rp", "c": count, "tr": {"p": {"k": [x, y]}}});
    let grid = json!([
        rect(0., 0., 1., 1.),
        fill(),
        repeat(json!({"k": 100}), 2., 0.),
        repeat(json!({"k": 100}), 0., 2.)
    ]);
    let pixmap = draw(&file((200, 200), json!([shapes(grid)]), json!([])), 0.);
    let drawn = |x: u32, y: u32| at(&pixmap, x, y) == RED;
    let count = (0..200 * 200).filter(|n| drawn(n % 200, n / 200)).count();
    assert_eq!(count, 100 * 100);
    let empty = json!([fill(), repeat(json!({"k": 1e7}), 2., 0.)]);
    let pixmap = draw(&file((10, 10), json!([shapes(empty)]), json!([])), 0.);
    assert!(pixmap.data().iter().all(|v| *v == 0));
}

/// 正面から見るカメラでは、カメラがないときと同じに見える。
#[test]
fn a_camera_in_front_changes_nothing() {
    let camera = json!({"ty": 13, "ind": 99, "ddd": 1, "ip": 0, "op": 60, "st": 0, "pe": {"k": 500},
        "ks": {"a": {"k": [50, 50, 0]}, "p": {"k": [50, 50, -500]}}});
    let blur = json!([{"ty": 29, "ef": [{"ty": 0, "v": {"k": 15}}]}]);
    let glow = json!([{"ty": 3, "c": {"k": [0, 1, 0]}, "o": {"k": 90}, "s": {"k": 8}}]);
    let moving =
        json!({"p": {"a": 1, "k": [{"t": 0, "s": [10, 30, 0]}, {"t": 10, "s": [60, 30, 0]}]}});
    let star = json!([{"ty": "sr", "sy": 1, "p": {"k": [50, 50]}, "pt": {"k": 5}, "r": {"k": 0}, "or": {"k": 30}, "ir": {"k": 15}}, fill()]);
    let part = json!([{"id": "part", "layers": [solid(10., 10., 40, 30)]}]);
    let nested = json!({"ty": 0, "ind": 1, "refId": "part", "w": 60, "h": 60, "ip": 0, "op": 60, "st": 0, "ks": {"p": {"k": [20, 20, 0]}}});
    let cases = [
        ("平面", solid(20., 30., 50, 40)),
        ("はみ出す平面", solid(-20., 30., 200, 40)),
        ("シェイプ", shapes(star)),
        ("プリコンポ", nested),
        ("ブラー", with(solid(20., 30., 50, 40), "ef", blur)),
        ("光彩", with(solid(20., 30., 50, 40), "sy", glow)),
        (
            "動き",
            with(with(solid(0., 0., 20, 40), "ks", moving), "mb", json!(true)),
        ),
    ];
    for (name, layer) in cases {
        let draw = |layers: Value| {
            let mut file = file((100, 100), layers, part.clone());
            file["mb"] = json!({"sa": 180, "sp": 0, "spf": 16});
            draw(&file, 5.)
        };
        let plain = draw(json!([layer]));
        let deep = with(layer, "ddd", json!(1));
        let empty = json!({"ty": 3, "ind": 7, "ddd": 1, "ip": 0, "op": 60, "st": 0, "ks": {}});
        let seen = draw(json!([camera, empty, deep]));
        // 2 倍の細かさで描いて縮めるので、縁の画素は少しだけ変わる
        let far = (plain.data().iter().zip(seen.data()))
            .filter(|(a, b)| a.abs_diff(**b) > 24)
            .count();
        assert!(plain.data().iter().any(|v| *v > 0), "{name}");
        assert!(far < 60, "{name}: {far} 個の値が違う");
    }
}

/// カメラを回すと、近い側は大きく、遠い側は小さく見える。視点の後ろまで続く面も描ける。
#[test]
fn turned_layers_are_seen_in_perspective() {
    let camera = json!({"ty": 13, "ind": 99, "ddd": 1, "ip": 0, "op": 60, "st": 0, "pe": {"k": 100},
        "ks": {"a": {"k": [50, 50, 0]}, "p": {"k": [50, 50, -100]}}});
    let turned = |w: u32, by: f64| {
        let mut layer = solid(50., 50., w, 40);
        layer["ddd"] = json!(1);
        layer["ks"]["a"] = json!({"k": [f64::from(w) / 2., 20, 0]});
        layer["ks"]["ry"] = json!({"k": by});
        draw(&file((100, 100), json!([camera, layer]), json!([])), 0.)
    };
    let tall = |p: &Pixmap, x: u32| (0..100).filter(|y| at(p, x, *y)[3] > 127).count();
    let pixmap = turned(60, 45.);
    let (left, right) = (tall(&pixmap, 35), tall(&pixmap, 65));
    assert!(
        left.abs_diff(right) > 8 && tall(&pixmap, 50).abs_diff(40) <= 1,
        "{left} {right}"
    );
    let floor = turned(2000, 80.);
    let heights: Vec<usize> = (0..10).map(|n| tall(&floor, n * 10 + 5)).collect();
    assert!(
        heights.iter().any(|h| *h > 60) && heights.windows(2).any(|w| w[0] != w[1]),
        "{heights:?}"
    );
}

/// カメラの親の変形は、映る範囲を動かす。
#[test]
fn cameras_follow_their_parents() {
    let camera = json!({"ty": 13, "ind": 99, "parent": 2, "ddd": 1, "ip": 0, "op": 60, "st": 0, "pe": {"k": 500},
        "ks": {"a": {"k": [50, 50, 0]}, "p": {"k": [50, 50, -500]}}});
    let rig = json!({"ty": 3, "ind": 2, "ddd": 1, "ip": 0, "op": 60, "st": 0, "ks": {"p": {"k": [30, 0, 0]}}});
    let layer = with(solid(40., 40., 20, 20), "ddd", json!(1));
    let pixmap = draw(
        &file((100, 100), json!([camera, rig, layer]), json!([])),
        0.,
    );
    assert_eq!((at(&pixmap, 20, 50), at(&pixmap, 50, 50)), (RED, CLEAR));
}

/// 「マットを設定」は、層に「なし」を選ぶと何もせず、自分を選ぶと自分の成分を使う。
#[test]
fn mattes_accept_no_layer_and_the_layer_itself() {
    let matte = |ind: i64, channel: i64, invert: i64| {
        let ef = json!([{"ty": 28, "mn": "ADBE Set Matte3", "ef": [
            {"ty": 10, "v": {"k": ind}}, {"ty": 7, "v": {"k": channel}}, {"ty": 7, "v": {"k": invert}}]}]);
        with(solid(0., 0., 10, 10), "ef", ef)
    };
    let color = |layer: Value| at(&draw(&file((10, 10), json!([layer]), json!([])), 0.), 5, 5);
    assert_eq!(color(matte(0, 4, 0)), RED);
    // 自分のアルファ、赤、青、反転したアルファ
    assert_eq!(color(matte(1, 4, 0)), RED);
    assert_eq!(color(matte(1, 1, 0)), RED);
    assert_eq!(color(matte(1, 3, 0)), CLEAR);
    assert_eq!(color(matte(1, 4, 1)), CLEAR);
    let missing = file((10, 10), json!([matte(9, 4, 0)]), json!([]));
    assert!(matches!(
        Animation::from_json(&missing.to_string()),
        Err(lottie::Error::Format(_))
    ));
}

/// 暗い色でも、「カラー」や「輝度」は仕様のとおりに重なる。層でも塗りでも同じになる。
#[test]
fn tonal_blends_keep_black_black() {
    let black = with(solid(0., 0., 10, 10), "sc", json!("#000000"));
    for mode in [12, 13, 14] {
        let layer = with(solid(0., 0., 10, 10), "bm", json!(mode));
        let paint = shapes(json!([
            rect(0., 0., 10., 10.),
            with(fill(), "bm", json!(mode))
        ]));
        for top in [layer, paint] {
            let pixmap = draw(&file((10, 10), json!([top, black]), json!([])), 0.);
            assert_eq!(at(&pixmap, 5, 5), [0, 0, 0, 255], "{mode}");
        }
    }
}

/// 1 画素おきに白と黒の並ぶ、`size` 四方の画像を PNG にした data URL。
fn checkers(size: u32) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut pixmap = Pixmap::new(size, size).unwrap();
    for (n, p) in pixmap
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let white = (n as u32 % size + n as u32 / size).is_multiple_of(2);
        *p = if white { [255; 4] } else { [0, 0, 0, 255] };
    }
    let mut out = String::from("data:image/png;base64,");
    for three in pixmap.encode_png().unwrap().chunks(3) {
        let all = (0..3).fold(0u32, |a, k| a << 8 | u32::from(*three.get(k).unwrap_or(&0)));
        for k in 0..4 {
            let letter = LETTERS[(all >> (18 - 6 * k) & 63) as usize] as char;
            out.push(if k > three.len() { '=' } else { letter });
        }
    }
    out
}

/// 大きく縮めた画像は、元の画素を平均した色になる（間引くと、細かい模様が崩れる）。
#[test]
fn shrunken_images_are_averaged() {
    let asset = |p: String| json!([{"id": "image", "w": 80, "h": 80, "u": "", "p": p, "e": 1}]);
    let layer = |by: f64| json!({"ty": 2, "ind": 1, "refId": "image", "ip": 0, "op": 60, "st": 0, "ks": {"s": {"k": [by, by, 100]}}});
    let animation = read(&file((20, 20), json!([layer(25.)]), asset(checkers(80))));
    let first = animation.render(0., 20, 20).unwrap();
    for (x, y) in [(3, 3), (10, 11), (16, 9)] {
        near(at(&first, x, y), [128, 128, 128, 255], 3);
    }
    // 控えた縮小画像を使っても、大きさを変えても、同じ色になる
    assert_eq!(animation.render(1., 20, 20).unwrap().data(), first.data());
    near(
        at(&animation.render(0., 10, 10).unwrap(), 5, 5),
        [128, 128, 128, 255],
        3,
    );
    assert_eq!(animation.render(0., 20, 20).unwrap().data(), first.data());
    let broken = file(
        (20, 20),
        json!([layer(25.)]),
        asset("data:image/png,abc".into()),
    );
    assert!(matches!(
        Animation::from_json(&broken.to_string()),
        Err(lottie::Error::Unsupported(_))
    ));
}

/// マスクの「なし」は、マスクがないのと同じになる。
#[test]
fn a_disabled_mask_hides_nothing() {
    let square = json!({"c": true, "v": [[0, 0], [5, 0], [5, 5], [0, 5]],
        "i": [[0, 0], [0, 0], [0, 0], [0, 0]], "o": [[0, 0], [0, 0], [0, 0], [0, 0]]});
    let masked = |modes: &[&str]| {
        let masks: Vec<Value> = modes
            .iter()
            .map(|m| json!({"mode": m, "o": {"k": 100}, "pt": {"k": square}}))
            .collect();
        let pixmap = draw(
            &file(
                (10, 10),
                json!([with(solid(0., 0., 10, 10), "masksProperties", masks.into())]),
                json!([]),
            ),
            0.,
        );
        (at(&pixmap, 2, 2)[3], at(&pixmap, 8, 8)[3])
    };
    assert_eq!(masked(&["n"]), (255, 255));
    assert_eq!(masked(&["a"]), (255, 0));
    assert_eq!(masked(&["n", "a"]), (255, 0));
    assert_eq!(masked(&["a", "n"]), (255, 0));
    assert_eq!(masked(&["s"]), (0, 255));
}

/// 押した位置の判定は、プリコンポの中、線、偶数と奇数で塗り分ける形、時間の伸び縮みにも合わせる。
#[test]
fn hits_reach_every_kind_of_paint() {
    let named = |mut paint: Value, class: &str| {
        paint["cl"] = json!(class);
        paint
    };
    let line = |cap: i64, join: i64| json!({"ty": "st", "c": {"k": [0, 0, 1]}, "o": {"k": 100}, "w": {"k": 6}, "lc": cap, "lj": join, "ml": 4});
    let path = json!({"ty": "sh", "ks": {"k": {"c": false, "v": [[10, 30], [30, 30]], "i": [[0, 0], [0, 0]], "o": [[0, 0], [0, 0]]}}});
    let ring = with(fill(), "r", json!(2));
    let inside = json!([
        shapes(json!([
            rect(0., 0., 20., 20.),
            rect(5., 5., 10., 10.),
            named(ring, "ring")
        ])),
        with(
            shapes(json!([path.clone(), named(line(2, 2), "round")])),
            "ind",
            json!(2)
        ),
    ]);
    let nested = json!({"ty": 0, "ind": 1, "refId": "part", "w": 50, "h": 50, "ip": 0, "op": 60, "st": 0, "ks": {"p": {"k": [40, 0, 0]}}});
    let square = with(
        shapes(json!([path, named(line(3, 3), "square")])),
        "ind",
        json!(3),
    );
    let animation = read(&file(
        (100, 50),
        json!([nested, square]),
        json!([{"id": "part", "layers": inside}]),
    ));
    for (x, y, want) in [
        (42., 2., Some("ring")),
        (50., 10., None),
        (48., 30., Some("round")),
        (47.2, 27.6, None),
        (7.5, 27.5, Some("square")),
        (20., 34., None),
        (99., 49., None),
    ] {
        assert_eq!(animation.hit(0., x, y).as_deref(), want, "{x} {y}");
    }
    let mut stretched = file(
        (50, 50),
        json!([{"ty": 0, "ind": 1, "refId": "part", "w": 50, "h": 50, "ip": 0, "op": 60, "st": 0,
        "tm": {"a": 1, "k": [{"t": 0, "s": [0]}, {"t": 60, "s": [4]}]}, "ks": {}}]),
        json!([]),
    );
    let mut late = shapes(json!([rect(0., 0., 20., 20.), named(fill(), "late")]));
    late["ip"] = json!(60);
    late["op"] = json!(120);
    stretched["assets"] = json!([{"id": "part", "layers": [late]}]);
    let animation = read(&stretched);
    assert_eq!(animation.hit(20., 5., 5.), None);
    assert_eq!(animation.hit(40., 5., 5.).as_deref(), Some("late"));
}

#[test]
fn markers_and_errors_are_described() {
    let mut named = file((10, 10), json!([]), json!([]));
    named["markers"] = json!([{"cm": "a", "tm": 1, "dr": 2}, {"cm": "b", "tm": 5, "dr": 0}]);
    let animation = read(&named);
    let names: Vec<&str> = animation
        .markers()
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(names, ["a", "b"]);
    assert!(animation.marker("c").is_none());
    let why = |text: &str| Animation::from_json(text).unwrap_err().to_string();
    assert!(why("{").starts_with("JSON を読めない: "));
    assert!(why("{}").starts_with("Lottie の形でない: "));
    let layer = json!([{"ty": 9, "ks": {}}]);
    assert!(why(&file((10, 10), layer, json!([])).to_string()).starts_with("対応していない機能: "));
}

/// 層のスタイルは、書かれた順によらず、決まった順に重なる。使わないと書かれたものは描かない。
#[test]
fn styles_stack_in_a_fixed_order() {
    let outline = json!({"ty": 0, "c": {"k": [0, 0, 1]}, "o": {"k": 100}, "s": {"k": 5}});
    let shadow = json!({"ty": 1, "c": {"k": [0, 0, 0]}, "o": {"k": 100}, "s": {"k": 0}, "d": {"k": 4}, "a": {"k": 180}});
    let overlay = json!({"ty": 7, "c": {"k": [0, 1, 0]}, "so": {"k": 100}});
    let shade =
        json!({"ty": 8, "o": {"k": 100}, "gf": {"p": 2, "k": {"k": [0, 1, 1, 0, 1, 1, 1, 0]}}});
    let color = |sy: Value| {
        let pixmap = draw(
            &file(
                (60, 60),
                json!([with(solid(20., 20., 20, 20), "sy", sy)]),
                json!([]),
            ),
            0.,
        );
        (at(&pixmap, 30, 30), at(&pixmap, 42, 30))
    };
    let (green, blue) = ([0, 255, 0, 255], [0, 0, 255, 255]);
    // 縁取りは影の手前に、単色はグラデーションの手前に重なる
    assert_eq!(
        color(json!([outline, shadow, overlay, shade])),
        (green, blue)
    );
    assert_eq!(
        color(json!([shade, overlay, shadow, outline])),
        (green, blue)
    );
    assert_eq!(color(json!([with(overlay, "en", json!(0))])), (RED, CLEAR));
    let unknown = file(
        (10, 10),
        json!([with(solid(0., 0., 10, 10), "sy", json!([{"ty": 99}]))]),
        json!([]),
    );
    assert!(matches!(
        Animation::from_json(&unknown.to_string()),
        Err(lottie::Error::Unsupported(_))
    ));
}

/// 角度のグラデーションは、中心から見た向きで色が決まる。
#[test]
fn angular_gradients_turn_around_the_center() {
    let sy = json!([{"ty": 8, "o": {"k": 100}, "a": {"k": 0}, "gt": {"k": 3}, "gf": {"p": 2, "k": {"k": [0, 0, 0, 0, 1, 1, 1, 1]}}}]);
    let pixmap = draw(
        &file(
            (100, 100),
            json!([with(solid(0., 0., 100, 100), "sy", sy)]),
            json!([]),
        ),
        0.,
    );
    let shade =
        [(90, 51), (50, 90), (10, 50), (50, 10), (90, 49)].map(|(x, y)| at(&pixmap, x, y)[0]);
    // 半周で真ん中の色になり、1 周の境目で急に戻る
    assert!(
        shade[2].abs_diff(128) < 6 && shade[0].abs_diff(shade[4]) > 240,
        "{shade:?}"
    );
    assert_eq!(
        shade[1].abs_diff(128).abs_diff(shade[3].abs_diff(128)) / 6,
        0,
        "{shade:?}"
    );
}

/// リピーターの不透明度は、グラデーションの塗りにも掛かる。
#[test]
fn repeated_gradients_fade() {
    let shade = json!({"ty": "gf", "t": 1, "s": {"k": [0, 0]}, "e": {"k": [100, 0]}, "o": {"k": 100},
        "g": {"p": 2, "k": {"k": [0, 1, 0, 0, 1, 1, 0, 0]}}});
    let repeat = json!({"ty": "rp", "c": {"k": 3}, "tr": {"p": {"k": [20, 0]}, "so": {"k": 100}, "eo": {"k": 0}}});
    let pixmap = draw(
        &file(
            (60, 10),
            json!([shapes(json!([rect(0., 0., 10., 10.), shade, repeat]))]),
            json!([]),
        ),
        0.,
    );
    let alpha = [5, 25, 45].map(|x| at(&pixmap, x, 5)[3]);
    assert!(
        alpha[0] == 255 && alpha[1].abs_diff(128) <= 1 && alpha[2] == 0,
        "{alpha:?}"
    );
}

/// 動く向きに合わせる回転は、x と y を分けた位置でも、3 次元の変形でも同じ向きになる。
#[test]
fn layers_turn_toward_their_motion() {
    let keys =
        |from: f64, to: f64| json!({"a": 1, "k": [{"t": 0, "s": [from]}, {"t": 40, "s": [to]}]});
    let joined = json!({"a": 1, "k": [{"t": 0, "s": [50, 10, 0]}, {"t": 40, "s": [50, 90, 0]}]});
    let split = json!({"s": true, "x": {"a": 1, "k": [{"t": 0, "s": [50]}, {"t": 40, "s": [50]}]}, "y": keys(10., 90.)});
    for position in [joined, split] {
        for turns in [json!({}), json!({"rx": {"k": 0}})] {
            let mut layer = with(solid(0., 0., 40, 10), "ao", json!(1));
            layer["ks"] = json!({"p": position, "a": {"k": [20, 5, 0]}});
            layer["ks"]
                .as_object_mut()
                .unwrap()
                .extend(turns.as_object().unwrap().clone());
            let file = file((100, 100), json!([layer]), json!([]));
            // 下へ動くので、横長の平面が縦になる。動く前と後も、向きは変わらない
            for (frame, y) in [(0., 10), (20., 50), (50., 90)] {
                let pixmap = draw(&file, frame);
                let ahead = if y < 50 { y + 15 } else { y - 15 };
                assert_eq!(
                    (at(&pixmap, 50, ahead), at(&pixmap, 65, y)),
                    (RED, CLEAR),
                    "{position} {turns} {frame}"
                );
            }
        }
    }
}

/// 開いた線のオフセットは、両側をひと回りする帯になる。角のつなぎ方は 3 種類ある。
#[test]
fn offset_lines_become_bands() {
    let corner = json!({"ty": "sh", "ks": {"k": {"c": false, "v": [[10, 80], [80, 80], [80, 10]],
        "i": [[0, 0], [0, 0], [0, 0]], "o": [[0, 0], [0, 0], [0, 0]]}}});
    let band = |join: i64| {
        let offset = json!({"ty": "op", "a": {"k": 8}, "lj": join, "ml": {"k": 100}});
        draw(
            &file(
                (100, 100),
                json!([shapes(json!([corner, offset, fill()]))]),
                json!([]),
            ),
            0.,
        )
    };
    let filled = |p: &Pixmap, x: u32, y: u32| at(p, x, y)[3] > 127;
    let [miter, round, bevel] = [1, 2, 3].map(band);
    for (name, p) in [("留め継ぎ", &miter), ("丸", &round), ("斜め", &bevel)] {
        // 線の両側に 8 ずつ広がり、内側の角は埋まらない
        let along = [
            filled(p, 40, 74),
            filled(p, 40, 86),
            filled(p, 40, 70),
            filled(p, 40, 90),
            filled(p, 60, 60),
        ];
        assert_eq!(along, [true, true, false, false, false], "{name}");
    }
    // 外側の角の先まで届くのは、留め継ぎだけ
    let reach = |p: &Pixmap| (80..95).take_while(|n| filled(p, *n, *n)).count();
    assert!(
        reach(&miter) > reach(&round) && reach(&round) > reach(&bevel),
        "{} {} {}",
        reach(&miter),
        reach(&round),
        reach(&bevel)
    );
}

/// 長さを 1 つだけ書いた破線では、間も同じ長さになる。
#[test]
fn a_single_dash_repeats_evenly() {
    let path = json!({"ty": "sh", "ks": {"k": {"c": false, "v": [[0, 5], [60, 5]], "i": [[0, 0], [0, 0]], "o": [[0, 0], [0, 0]]}}});
    let line = json!({"ty": "st", "c": {"k": [1, 0, 0]}, "o": {"k": 100}, "w": {"k": 4}, "lc": 1, "d": [{"n": "d", "v": {"k": 10}}]});
    let pixmap = draw(
        &file((60, 10), json!([shapes(json!([path, line]))]), json!([])),
        0.,
    );
    let row: Vec<bool> = [5, 15, 25, 35, 45, 55]
        .map(|x| at(&pixmap, x, 5)[3] > 127)
        .into();
    assert_eq!(row, [true, false, true, false, true, false]);
}

/// 「変形」の縦横をそろえる指定、「放射状ワイプ」の逆回り、「線」のすべてのマスク。
#[test]
fn effect_options_are_followed() {
    let effect = |ty: i64, params: Value| {
        let ef: Vec<Value> = (params.as_array().unwrap().iter())
            .map(|k| json!({"v": {"k": k}}))
            .collect();
        with(
            solid(0., 0., 40, 40),
            "ef",
            json!([{"ty": ty, "mn": "", "ef": ef}]),
        )
    };
    let draw = |layer: Value| draw(&file((40, 40), json!([layer]), json!([])), 0.);
    // アンカー、位置、そろえる、高さ、幅（使わない）
    let scaled = draw(effect(35, json!([[0, 0], [0, 0], 1, 50, 100])));
    assert_eq!((at(&scaled, 10, 10), at(&scaled, 30, 10)), (RED, CLEAR));
    let quarter = |way: i64| {
        let p = draw(effect(26, json!([25, 0, [20, 20], way, 0])));
        [(30, 10), (30, 30), (10, 30), (10, 10)].map(|(x, y)| at(&p, x, y)[3] > 0)
    };
    assert_eq!(quarter(1), [false, true, true, true]);
    assert_eq!(quarter(2), [true, true, true, false]);
    let mask = |x: f64| {
        let v = [[x, 10.], [x + 10., 10.], [x + 10., 30.], [x, 30.]];
        json!({"mode": "n", "o": {"k": 100}, "pt": {"k": {"c": true, "v": v, "i": [[0, 0], [0, 0], [0, 0], [0, 0]], "o": [[0, 0], [0, 0], [0, 0], [0, 0]]}}})
    };
    let lines = |all: i64| {
        // マスクの番号、すべてのマスク、（順に描く）、色、太さ、硬さ、不透明度、始まり、終わり、間隔、描き方
        let layer = effect(22, json!([1, all, 0, [0, 0, 1], 2, 100, 1, 0, 100, 0, 1]));
        let p = draw(with(layer, "masksProperties", json!([mask(5.), mask(25.)])));
        [5, 25].map(|x| at(&p, x, 20)[2] > 200)
    };
    assert_eq!((lines(0), lines(1)), ([true, false], [true, true]));
}

/// 古い書き出し元のファイルは、キーフレームの色と形、マスクも直して読む。
#[test]
fn keyed_values_of_old_files_are_upgraded() {
    let square = |x: f64| {
        json!({"v": [[x, 0], [x + 20., 0], [x + 20., 40], [x, 40]],
        "i": [[0, 0], [0, 0], [0, 0], [0, 0]], "o": [[0, 0], [0, 0], [0, 0], [0, 0]]})
    };
    let mut old = file(
        (40, 40),
        json!([shapes(json!([
            {"ty": "sh", "closed": true, "ks": {"a": 1, "k": [{"t": 0, "s": [square(0.)], "e": [square(20.)]}, {"t": 10}]}},
            {"ty": "st", "c": {"a": 1, "k": [{"t": 0, "s": [255, 0, 0, 255], "e": [0, 0, 255, 255]}, {"t": 10}]}, "o": {"k": 100}, "w": {"k": 8}},
        ]))]),
        json!([]),
    );
    old["v"] = json!("4.1.0");
    old["layers"][0]["masksProperties"] =
        json!([{"mode": "a", "cl": true, "o": {"k": 100}, "pt": {"k": square(0.)}}]);
    let pixmap = draw(&old, 0.);
    // 閉じた形の左の縁（閉じていなければ、線がない）
    assert_eq!((at(&pixmap, 2, 20), at(&pixmap, 10, 20)), (RED, CLEAR));
    // 終わりでは右へ移って青くなり、左半分のマスクの中に縁の半分が残る
    assert_eq!(
        (at(&draw(&old, 10.), 18, 20), at(&draw(&old, 10.), 22, 20)),
        ([0, 0, 255, 255], CLEAR)
    );
}

/// 仕様にない種類の番号と、足りない項目は、理由を付けて断る。
#[test]
fn unknown_kinds_are_named_in_errors() {
    let empty = json!({"c": true, "v": [], "i": [], "o": []});
    let base = || solid(0., 0., 10, 10);
    let mut lost = base();
    lost.as_object_mut().unwrap().remove("ks");
    let mut half = base();
    half["ks"]["p"] = json!({"s": true, "x": {"k": 0}});
    let mut kindless = base();
    kindless.as_object_mut().unwrap().remove("ty");
    for (layers, why) in [
        (
            json!([shapes(json!([rect(0., 0., 5., 5.), {"ty": "mm", "mm": 9}]))]),
            "パスの結合の種類 9",
        ),
        (
            json!([with(
                base(),
                "masksProperties",
                json!([{"mode": "z", "pt": {"k": empty}}])
            )]),
            "マスクの種類 z",
        ),
        (
            json!([
                with(base(), "td", json!(1)),
                with(with(base(), "ind", json!(2)), "tt", json!(9))
            ]),
            "型の種類 9",
        ),
        (json!([lost]), "層に ks がない"),
        (json!([half]), "分けた位置に値がない"),
        (json!([kindless]), "層に ty がない"),
    ] {
        let got = Animation::from_json(&file((10, 10), layers, json!([])).to_string())
            .map(|_| ())
            .unwrap_err();
        assert!(got.to_string().contains(why), "{got} に「{why}」がない");
    }
    // 音声とデータの層は、変形がなくても読み、何も描かない
    let silent = file(
        (10, 10),
        json!([{"ty": 6, "ind": 1, "ip": 0, "op": 60, "st": 0}]),
        json!([]),
    );
    assert!(draw(&silent, 0.).data().iter().all(|v| *v == 0));
}

/// 「線」のエフェクトは、描き方が「元のイメージを表示」のときだけ、層をマスクで切り抜いたままにする。
#[test]
fn stroke_effects_replace_the_mask() {
    let v = json!([[10, 10], [30, 10], [30, 30], [10, 30]]);
    let flat = json!([[0, 0], [0, 0], [0, 0], [0, 0]]);
    let mask = json!({"mode": "a", "o": {"k": 100}, "pt": {"k": {"c": true, "v": v, "i": flat, "o": flat}}});
    let drawn = |way: i64| {
        let params = json!([1, 0, 0, [0, 0, 1], 4, 100, 1, 0, 100, 0, way]);
        let ef: Vec<Value> = (params.as_array().unwrap().iter())
            .map(|k| json!({"v": {"k": k}}))
            .collect();
        let layer = with(solid(0., 0., 40, 40), "masksProperties", json!([mask]));
        let layer = with(layer, "ef", json!([{"ty": 22, "mn": "", "ef": ef}]));
        let pixmap = draw(&file((40, 40), json!([layer]), json!([])), 0.);
        // マスクの外、線の外側の半分
        [at(&pixmap, 3, 20)[3], at(&pixmap, 8, 20)[3]]
    };
    assert_eq!(drawn(1), [255, 255]);
    assert_eq!(drawn(3), [0, 0]);
}

/// 4.1.9 から 4.4.17 までのファイルは、色はそのままで、形の閉じ方だけを直す。
#[test]
fn versions_decide_what_is_upgraded() {
    let flat = json!([[0, 0], [0, 0], [0, 0], [0, 0]]);
    let square = json!({"v": [[4, 4], [36, 4], [36, 36], [4, 36]], "i": flat, "o": flat});
    let left = |version: &str, color: Value| {
        let line = json!({"ty": "st", "c": {"k": color}, "o": {"k": 100}, "w": {"k": 4}});
        let path = json!({"ty": "sh", "closed": true, "ks": {"k": square}});
        let mut old = file((40, 40), json!([shapes(json!([path, line]))]), json!([]));
        old["v"] = json!(version);
        at(&draw(&old, 0.), 4, 20)
    };
    assert_eq!(left("4.1.8", json!([255, 0, 0, 255])), RED);
    assert_eq!(left("4.1.9", json!([1, 0, 0, 1])), RED);
    assert_eq!(left("4.4.17", json!([1, 0, 0, 1])), RED);
    assert_eq!(left("4.4.18", json!([1, 0, 0, 1])), CLEAR);
}

/// 「エッジピクセルを繰り返す」ぼかしは、縁を薄くせず、層の外へも広げない。
#[test]
fn repeated_edges_keep_the_outline_sharp() {
    let drawn = |edges: i64| {
        let ef: Vec<Value> = ([json!(20), json!(1), json!(edges)].iter())
            .map(|k| json!({"v": {"k": k}}))
            .collect();
        let layer = with(solid(10., 10., 20, 20), "ef", json!([{"ty": 29, "ef": ef}]));
        let pixmap = draw(&file((40, 40), json!([layer]), json!([])), 0.);
        [
            (20, 20),
            (11, 20),
            (20, 28),
            (8, 20),
            (32, 20),
            (20, 8),
            (20, 32),
        ]
        .map(|(x, y)| at(&pixmap, x, y)[3])
    };
    assert_eq!(drawn(1), [255, 255, 255, 0, 0, 0, 0]);
    let soft = drawn(0);
    assert!(soft[1] < 255 && soft[3] > 0 && soft[5] > 0, "{soft:?}");
}

/// 真上から光を当てたベベルは、左右が同じ陰になり、明るい側ができない。
#[test]
fn bevels_lit_from_above_have_no_bright_side() {
    let sy = json!([{"ty": 5, "bs": {"k": 2}, "s": {"k": 8}, "a": {"k": 180}, "ll": {"k": 90}, "ho": {"k": 100}, "so": {"k": 100}, "sr": {"k": 200}}]);
    let layer = with(solid(30., 30., 40, 40), "sy", sy);
    let pixmap = draw(&file((100, 100), json!([layer]), json!([])), 0.);
    let [left, right] = [32, 67].map(|x| at(&pixmap, x, 50));
    near(left, right, 1);
    assert!(left[0] < 250 && left[1] == 0, "{left:?}");
}

/// 「ディスプレイスメントマップ」の「中央に配置」では、大きさの違う層を、真ん中に置いてから読む。
#[test]
fn displacement_maps_are_centered() {
    let drawn = |map: Value| {
        let ef: Vec<Value> = ([2, 1, 15, 1, 0, 1, 0].iter())
            .map(|k| json!({"v": {"k": k}}))
            .collect();
        let layer = with(solid(0., 0., 40, 40), "ef", json!([{"ty": 27, "ef": ef}]));
        let map = with(with(map, "ind", json!(2)), "hd", json!(true));
        let file = file((40, 40), json!([layer, map]), json!([]));
        draw(&file, 0.).data().to_vec()
    };
    let small = drawn(solid(0., 0., 20, 10));
    let placed = drawn(shapes(json!([rect(10., 15., 20., 10.), fill()])));
    assert!(small == placed);
    let empty = drawn(shapes(json!([])));
    assert!(small != empty);
    assert!(small != drawn(shapes(json!([rect(0., 0., 20., 10.), fill()]))));
}
