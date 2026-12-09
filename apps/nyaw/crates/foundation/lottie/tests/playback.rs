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
