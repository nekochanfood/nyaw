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
