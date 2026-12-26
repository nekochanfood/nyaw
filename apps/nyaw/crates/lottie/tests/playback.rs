//! 公開 API で、読み込みから描画と部品の判定までを通すこと。

use lottie::Animation;

/// 10×10 の合成に、左半分を塗る矩形（`cl` は `left`）を 1 つ置いたアニメーション。
const SQUARE: &str = r#"{"w":10,"h":10,"fr":60,"ip":0,"op":2,
"markers":[{"cm":"intro","tm":0,"dr":2}],
"layers":[{"ty":4,"ip":0,"op":2,"ks":{},"shapes":[
{"ty":"rc","p":{"k":[2.5,5]},"s":{"k":[5,10]}},
{"ty":"fl","cl":"left","c":{"k":[1,0,0,1]},"o":{"k":100}}]}]}"#;

#[test]
fn renders_and_hits_a_shape() {
    let anim = Animation::from_json(SQUARE).unwrap();
    assert_eq!(anim.marker("intro").unwrap().end(), 2.);
    let pixmap = anim.render(0., 10, 10).unwrap();
    let alpha = |x, y| pixmap.pixel(x, y).unwrap().alpha();
    assert_eq!((alpha(2, 5), alpha(7, 5)), (255, 0));
    assert_eq!(anim.hit(0., 2., 5.).as_deref(), Some("left"));
    assert_eq!(anim.hit(0., 7., 5.), None);
}

/// 10×10 の合成に `layers` を置いたアニメーション。
fn composition(layers: &str, assets: &str) -> Result<Animation, lottie::Error> {
    Animation::from_json(&format!(
        r#"{{"w":10,"h":10,"fr":60,"ip":0,"op":10,"layers":[{layers}],"assets":[{assets}]}}"#
    ))
}

/// 左端が 0、幅 4、上下いっぱいの赤い矩形の中身。
const LEFT_BAR: &str = r#""shapes":[{"ty":"rc","p":{"k":[2,5]},"s":{"k":[4,10]}},
    {"ty":"fl","c":{"k":[1,0,0,1]},"o":{"k":100}}]"#;

/// `frame` で、x = 1、4、8 の所の不透明度（0〜255）。
fn alphas(anim: &Animation, frame: f64) -> [u8; 3] {
    let pixmap = anim.render(frame, 10, 10).unwrap();
    [1, 5, 8].map(|x| pixmap.pixel(x, 5).unwrap().alpha())
}

#[test]
fn rejects_unsupported_features() {
    for layer in [
        r#"{"ty":5,"ks":{}}"#,
        r#"{"ty":3,"ks":{"sk":{"k":10}}}"#,
        r#"{"ty":3,"ks":{},"ef":[{"ty":21,"nm":"Fill","en":1}]}"#,
        r#"{"ty":3,"ks":{},"masksProperties":[{"mode":"i","pt":{"k":{"v":[],"i":[],"o":[]}}}]}"#,
    ] {
        assert!(
            matches!(composition(layer, ""), Err(lottie::Error::Unsupported(_))),
            "{layer}"
        );
    }
}

/// 層の番号が指す先がないものと、輪になっているものは、描く前に断る。
#[test]
fn broken_references_are_rejected() {
    let nested = r#"{"id":"a","layers":[{"ty":0,"refId":"a","ks":{}}]}"#;
    for (layers, assets) in [
        (r#"{"ty":3,"ind":1,"parent":9,"ks":{}}"#, ""),
        (r#"{"ty":3,"ind":1,"parent":1,"ks":{}}"#, ""),
        (r#"{"ty":3,"ind":1,"tt":1,"ks":{}}"#, ""),
        (r#"{"ty":3,"ind":1,"tt":1,"tp":1,"ks":{}}"#, ""),
        ("", nested),
    ] {
        assert!(
            matches!(composition(layers, assets), Err(lottie::Error::Format(_))),
            "{layers} {assets}"
        );
    }
}

/// 層は、何も描かない層も含めて、親の変形を受け継ぐ。位置は x と y に分けて書いてもよい。
#[test]
fn layers_inherit_their_parents() {
    let anim = composition(
        &format!(
            r#"{{"ty":4,"parent":1,"ks":{{}},{LEFT_BAR}}},
            {{"ty":3,"ind":1,"parent":2,"ks":{{"p":{{"s":true,"x":{{"k":1}},"y":{{"k":0}}}}}}}},
            {{"ty":3,"ind":2,"ks":{{"p":{{"k":[5,0]}}}}}}"#
        ),
        "",
    )
    .unwrap();
    assert_eq!(alphas(&anim, 0.), [0, 0, 255]);
}

/// 半透明の層は、まとめて透ける（中の形の重なりが濃くならない）。
#[test]
fn a_translucent_layer_fades_as_a_whole() {
    let anim = composition(
        r#"{"ty":4,"ks":{"o":{"k":50}},"shapes":[
        {"ty":"gr","it":[{"ty":"rc","p":{"k":[2,5]},"s":{"k":[12,10]}},{"ty":"fl","c":{"k":[1,0,0]},"o":{"k":100}}]},
        {"ty":"gr","it":[{"ty":"rc","p":{"k":[2,5]},"s":{"k":[4,10]}},{"ty":"fl","c":{"k":[0,1,0]},"o":{"k":100}}]}]}"#,
        "",
    )
    .unwrap();
    let [overlap, single, _] = alphas(&anim, 0.);
    assert!(
        overlap.abs_diff(128) <= 1 && overlap == single,
        "{overlap} {single}"
    );
}

/// プリコンポの中の時計は、速さ（`sr`）で遅くなり、時刻の指定（`tm`、秒）があればそれに従う。
#[test]
fn precomps_can_stretch_and_remap_time() {
    // 4 フレーム目から見える矩形
    let asset =
        format!(r#"{{"id":"a","layers":[{{"ty":4,"ip":4,"op":99,"ks":{{}},{LEFT_BAR}}}]}}"#);
    let shown = |time: &str, frame: f64| {
        let layer = format!(r#"{{"ty":0,"refId":"a","ks":{{}}{time}}}"#);
        alphas(&composition(&layer, &asset).unwrap(), frame)[0] == 255
    };
    assert!(!shown("", 3.) && shown("", 4.));
    assert!(!shown(r#","sr":2"#, 7.) && shown(r#","sr":2"#, 8.));
    assert!(!shown(r#","tm":{"k":0}"#, 9.) && shown(r#","tm":{"k":0.1}"#, 0.));
    assert!(!shown(r#","st":2"#, 5.) && shown(r#","st":2"#, 6.));
}

/// キーフレームの時刻は、層の始まり（`st`）によらず、合成の時刻で読む。
#[test]
fn keyframes_use_the_time_of_the_composition() {
    let keys = r#""p":{"a":1,"k":[{"t":0,"s":[0,0],"h":1},{"t":4,"s":[6,0]}]}"#;
    let layer = format!(r#"{{"ty":4,"st":-20,"ks":{{{keys}}},{LEFT_BAR}}}"#);
    let anim = composition(&layer, "").unwrap();
    assert_eq!(alphas(&anim, 3.), [255, 0, 0]);
    assert_eq!(alphas(&anim, 4.), [0, 0, 255]);
}

/// 引くマスクは、その範囲だけを消す。
#[test]
fn a_subtracting_mask_cuts_a_hole() {
    let anim = composition(
        r##"{"ty":1,"sw":10,"sh":10,"sc":"#ff0000","ks":{},"masksProperties":[{"mode":"s","pt":{"k":
        {"c":true,"v":[[0,0],[4,0],[4,10],[0,10]],"i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]]}}}]}"##,
        "",
    )
    .unwrap();
    assert_eq!(alphas(&anim, 0.), [0, 255, 255]);
}

/// グラデーションは、端から端へ色が変わる。円形では、中心から外へ変わる。
#[test]
fn gradients_blend_between_their_stops() {
    let render = |kind: u8, start: &str| {
        let layer = format!(
            r#"{{"ty":4,"ks":{{}},"shapes":[{{"ty":"rc","p":{{"k":[5,5]}},"s":{{"k":[10,10]}}}},
            {{"ty":"gf","t":{kind},"s":{{"k":{start}}},"e":{{"k":[10,5]}},"o":{{"k":100}},
            "g":{{"p":2,"k":{{"k":[0,0,0,0,1,1,1,1]}}}}}}]}}"#
        );
        let pixmap = composition(&layer, "").unwrap().render(0., 10, 10).unwrap();
        [0, 5, 9].map(|x| pixmap.pixel(x, 5).unwrap().red())
    };
    let [left, middle, right] = render(1, "[0,5]");
    assert!(
        left < 20 && middle.abs_diff(140) < 8 && right > 235,
        "{left} {middle} {right}"
    );
    let [left, middle, right] = render(2, "[5,5]");
    assert!(
        left > 200 && middle < 50 && right > 200,
        "{left} {middle} {right}"
    );
}

/// トリムは、それより前にあるグループの中の線も切る。始まりと終わりは逆でもよい。
#[test]
fn a_trim_cuts_strokes_inside_earlier_groups() {
    for range in [r#""s":{"k":0},"e":{"k":50}"#, r#""s":{"k":50},"e":{"k":0}"#] {
        let layer = format!(
            r#"{{"ty":4,"ks":{{}},"shapes":[{{"ty":"gr","it":[
            {{"ty":"sh","ks":{{"k":{{"v":[[0,5],[10,5]],"i":[[0,0],[0,0]],"o":[[0,0],[0,0]]}}}}}},
            {{"ty":"st","lc":1,"c":{{"k":[1,0,0]}},"o":{{"k":100}},"w":{{"k":4}}}}]}},
            {{"ty":"tm",{range},"o":{{"k":0}}}}]}}"#
        );
        let anim = composition(&layer, "").unwrap();
        assert_eq!(alphas(&anim, 0.), [255, 0, 0], "{range}");
    }
}

/// ほかの層のパスを参照するパスは、参照先と同じ形になる。
#[test]
fn a_linked_path_follows_its_source() {
    let path = |x: &str, name: &str, link: &str| {
        format!(
            r#"{{"ty":"sh","nm":"{name}","ks":{{"k":{{"c":true,"v":[[{x},0],[10,0],[10,10],[{x},10]],
            "i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]]}}{link}}}}}"#
        )
    };
    let link =
        r#","x":"var $bm_rt;\n$bm_rt = thisComp.layer('from').content('g').content('p').path;""#;
    let layers = format!(
        r#"{{"ty":4,"ks":{{}},"shapes":[{},{{"ty":"fl","c":{{"k":[1,0,0]}},"o":{{"k":100}}}}]}},
        {{"ty":4,"nm":"from","ks":{{"o":{{"k":0}}}},"shapes":[{{"ty":"gr","nm":"g","it":[{}]}}]}}"#,
        path("0", "p", link),
        path("7", "p", ""),
    );
    let anim = composition(&layers, "").unwrap();
    assert_eq!(alphas(&anim, 0.), [0, 0, 255]);
}

/// GPUI の画素の並びは、乗算していない BGRA。
#[test]
fn pixels_convert_to_straight_bgra() {
    let layer = format!(r#"{{"ty":4,"ks":{{"o":{{"k":50}}}},{LEFT_BAR}}}"#);
    let mut pixmap = composition(&layer, "").unwrap().render(0., 10, 10).unwrap();
    let [b, g, r, a] = lottie::bgra(&pixmap)[..4] else {
        unreachable!()
    };
    assert_eq!((b, g, r), (0, 0, 255));
    assert!(a.abs_diff(128) <= 1);
    lottie::blacken(&mut pixmap);
    assert_eq!(lottie::bgra(&pixmap)[..4], [0, 0, 0, a]);
}

#[test]
fn the_front_layer_wins_only_during_its_visible_interval() {
    let anim = Animation::from_json(
        r#"{"w":10,"h":10,"fr":60,"ip":0,"op":4,"layers":[
        {"ty":4,"ip":1,"op":3,"ks":{},"shapes":[
            {"ty":"rc","p":{"k":[5,5]},"s":{"k":[6,6]}},
            {"ty":"fl","cl":"front","c":{"k":[1,0,0,1]},"o":{"k":100}}]},
        {"ty":4,"ip":0,"op":4,"ks":{},"shapes":[
            {"ty":"rc","p":{"k":[5,5]},"s":{"k":[10,10]}},
            {"ty":"fl","cl":"back","c":{"k":[0,0,1,1]},"o":{"k":100}}]}
        ]}"#,
    )
    .unwrap();

    for (frame, class, color) in [
        (0.5, "back", [0, 0, 255, 255]),
        (1., "front", [255, 0, 0, 255]),
        (2.5, "front", [255, 0, 0, 255]),
        (3., "back", [0, 0, 255, 255]),
    ] {
        assert_eq!(anim.hit(frame, 5., 5.).as_deref(), Some(class), "{frame}");
        let pixel = anim.render(frame, 10, 10).unwrap().pixel(5, 5).unwrap();
        assert_eq!(
            [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()],
            color,
            "{frame}"
        );
    }
}

#[test]
fn alpha_mattes_clip_rendering_without_drawing_the_source_or_clipping_hits() {
    // 型の層は左半分だけを緑で塗る。実際に描く層は全体を赤で塗る。
    let json = r#"{"w":10,"h":10,"fr":60,"ip":0,"op":2,"layers":[
        {"ty":4,"td":1,"ks":{},"shapes":[
            {"ty":"rc","p":{"k":[2.5,5]},"s":{"k":[5,10]}},
            {"ty":"fl","cl":"matte","c":{"k":[0,1,0,1]},"o":{"k":100}}]},
        {"ty":4,"tt":MODE,"ks":{},"shapes":[
            {"ty":"rc","p":{"k":[5,5]},"s":{"k":[10,10]}},
            {"ty":"fl","cl":"target","c":{"k":[1,0,0,1]},"o":{"k":100}}]}
        ]}"#;
    for (mode, visible_x, clipped_x) in [("1", 2, 7), ("2", 7, 2)] {
        let anim = Animation::from_json(&json.replace("MODE", mode)).unwrap();
        let pixmap = anim.render(0., 10, 10).unwrap();
        let visible = pixmap.pixel(visible_x, 5).unwrap();
        assert_eq!(
            (visible.red(), visible.green(), visible.alpha()),
            (255, 0, 255)
        );
        assert_eq!(pixmap.pixel(clipped_x, 5).unwrap().alpha(), 0);
        for x in [2., 7.] {
            assert_eq!(anim.hit(0., x, 5.).as_deref(), Some("target"));
        }
    }
}

/// `keys` のキーフレームで動くパス 1 つを塗るアニメーション（10×10、10 フレーム）。
fn keyed_path(keys: &str) -> Result<Animation, lottie::Error> {
    Animation::from_json(
        &r#"{"w":10,"h":10,"fr":60,"ip":0,"op":10,"layers":[{"ty":4,"ip":0,"op":10,"ks":{},"shapes":[
        {"ty":"sh","ks":{"a":1,"k":[KEYS]}},
        {"ty":"fl","cl":"path","c":{"k":[1,0,0,1]},"o":{"k":100}}]}]}"#
            .replace("KEYS", keys),
    )
}

/// 左端が `x`、幅 4、上下いっぱいの矩形のパス。
fn bar(x: u32) -> String {
    let r = x + 4;
    format!(
        r#"{{"c":true,"v":[[{x},0],[{r},0],[{r},10],[{x},10]],
        "i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]]}}"#
    )
}

/// 左の三角形（頂点が 3 つ）。
const TRIANGLE: &str =
    r#"{"c":true,"v":[[0,0],[4,0],[0,10]],"i":[[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0]]}"#;

/// `frame` で、x = 1、4、8 の所にパスがあるか。
fn covered(anim: &Animation, frame: f64) -> [bool; 3] {
    [1., 4., 8.].map(|x| anim.hit(frame, x, 2.).is_some())
}

/// 頂点の数が同じキーフレームの間は、形を補間する。最初より前と最後より後は、端の形のまま。
#[test]
fn a_keyed_path_moves_between_its_shapes() {
    let anim = keyed_path(&format!(
        r#"{{"t":2,"s":[{}],"o":{{"x":0,"y":0}},"i":{{"x":[1],"y":[1]}}}},{{"t":6,"s":[{}]}}"#,
        bar(0),
        bar(6)
    ))
    .unwrap();
    assert_eq!(covered(&anim, 0.), [true, false, false]);
    assert_eq!(covered(&anim, 3.), [false, true, false], "1.5 to 5.5");
    assert_eq!(covered(&anim, 4.), [false, true, false], "3 to 7");
    assert_eq!(covered(&anim, 6.), [false, false, true]);
    assert_eq!(covered(&anim, 9.), [false, false, true]);
    let pixmap = anim.render(4., 10, 10).unwrap();
    let alpha = |x| pixmap.pixel(x, 5).unwrap().alpha();
    assert_eq!([alpha(1), alpha(5), alpha(8)], [0, 255, 0]);
}

/// 止めるキーフレームと、頂点の数が違う形の間では、次のキーフレームまで前の形を保つ。
#[test]
fn a_path_that_cannot_blend_keeps_its_shape_until_the_next_key() {
    let hold = format!(r#"{{"t":0,"h":1,"s":[{}]}}"#, bar(0));
    let other = format!(r#"{{"t":0,"s":[{TRIANGLE}]}}"#);
    for first in [hold, other] {
        let keys = format!(r#"{first},{{"t":4,"s":[{}]}}"#, bar(6));
        let anim = keyed_path(&keys).unwrap();
        assert_eq!(covered(&anim, 3.9), [true, false, false], "{first}");
        assert_eq!(covered(&anim, 4.), [false, false, true], "{first}");
    }
}

#[test]
fn malformed_paths_are_rejected() {
    let uneven = r#"{"t":0,"s":[{"v":[[0,0],[1,1]],"i":[[0,0]],"o":[[0,0],[0,0]]}]}"#;
    let scalar = r#"{"t":0,"s":[{"v":[0],"i":[[0,0]],"o":[[0,0]]}]}"#;
    for keys in ["", r#"{"s":[]}"#, r#"{"t":0}"#, uneven, scalar] {
        assert!(
            matches!(keyed_path(keys), Err(lottie::Error::Format(_))),
            "{keys}"
        );
    }
}
