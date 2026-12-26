use super::*;
use crate::test_util::*;

fn click(cx: &mut gpui::VisualTestContext, id: &'static str) {
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id}"))
        .center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// 開くと同梱の 20 個が並んで描かれる。`+20` で増え、上限で止まり、消すと空になる。
#[gpui::test]
fn sprites_are_drawn_added_and_cleared(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| LottieTest::new(0));
    cx.run_until_parked();
    let shown = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |v, _| (v.sprites.len(), v.images.len()))
    };
    assert_eq!(shown(cx), (20, 20));
    click(cx, "lottie-add");
    assert_eq!(shown(cx), (40, 40));
    view.update(cx, |v, _| {
        (0..LOTTIE_LIMIT).for_each(|_| v.add("1f416".into()))
    });
    assert_eq!(view.read_with(cx, |v, _| v.sprites.len()), LOTTIE_LIMIT);
    click(cx, "lottie-clear");
    assert_eq!(shown(cx), (0, 0));
}

/// 一覧は奥に重なり、見えている行だけを描く。押した絵文字は並べる画面に加わり、戻ると再生される。
#[gpui::test]
fn the_catalog_is_nested_and_adds_to_the_stage(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| LottieTest::new(0));
    // 通信しないよう、一覧を先に入れておく。同梱の 20 個の後ろに、画面に入りきらない数の、読めなかったものを足す
    view.update(cx, |v, _| {
        v.clear();
        let bundled = noto::BUNDLED.iter().map(|(code, _)| (*code).to_owned());
        let failed: Vec<String> = (0..980).map(|n| format!("f{n}")).collect();
        for code in &failed {
            let state = Load::Failed("unavailable".into());
            v.animations.insert(code.clone().into(), state);
        }
        let entries = bundled.chain(failed).map(|code| Entry {
            name: code.clone(),
            code,
        });
        v.catalog = Some(Load::Ready(entries.collect()));
    });
    cx.run_until_parked();
    click(cx, "lottie-catalog");
    let (visible, images) = view.read_with(cx, |v, _| (v.visible.len(), v.images.len()));
    assert!(visible > 0 && visible < 100, "{visible}");
    assert!(images > 0, "{images}");
    // 描いたフレームを覚えるのは、見えている絵文字だけ
    let kept = view.read_with(cx, |v, _| {
        let drawn = |frames: &Vec<_>| frames.iter().filter(|f: &&Option<_>| f.is_some()).count();
        v.loops.values().map(drawn).collect::<Vec<_>>()
    });
    assert!(!kept.is_empty() && kept.iter().all(|n| *n == 1), "{kept:?}");
    click(cx, "lottie-pick-1f422");
    click(cx, "lottie-back");
    view.read_with(cx, |v, _| {
        assert_eq!(v.stack, [LottiePage::Stage]);
        assert_eq!(v.sprites.len(), 1);
        assert_eq!(v.sprites[0].code, "1f422");
        assert!(v.images.contains_key(&Slot::Stage(0)));
    });
}

#[test]
fn playback_wraps_at_the_end() {
    let anim = noto::load("1f43e").unwrap();
    assert_eq!(
        (anim.in_point, anim.out_point, anim.frame_rate),
        (0., 66., 60.)
    );
    assert_eq!(loop_length(&anim, CATALOG_RATE), 33);
    assert_eq!(looped(&anim, 0.5), 30.);
    assert_eq!(looped(&anim, 1.5), 24.);
}
