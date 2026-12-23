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

#[test]
fn rejects_unsupported_features() {
    let json = r#"{"w":10,"h":10,"fr":60,"ip":0,"op":1,"layers":[{"ty":4,"parent":1,"ks":{},"shapes":[]}]}"#;
    assert!(matches!(
        Animation::from_json(json),
        Err(lottie::Error::Unsupported(_))
    ));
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
