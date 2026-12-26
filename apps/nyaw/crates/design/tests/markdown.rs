//! `components::markdown` を実際に組んで描画する: ブロックが縦に並び、見出しは本文より大きく、一覧の文字はマーカーの右に下がり、
//! 長い行は幅の中で折り返す。記述したリンクも裸の URL も、押すとブラウザーで開く要求になる（直接は開かない）。

use design::{Theme, components::markdown};
use gpui::{
    Bounds, Context, IntoElement, Modifiers, Pixels, Render, TestAppContext, VisualTestContext,
    Window, div, point, prelude::*, px,
};

/// 幅 500px のコンテナに `source` を描画する。
struct View(&'static str);

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().p(px(20.0)).child(
            div()
                .w(px(500.0))
                .debug_selector(|| "md".into())
                .child(markdown(&Theme::LIGHT, "md", self.0, window, cx)),
        )
    }
}

fn draw<'a>(cx: &'a mut TestAppContext, source: &'static str) -> &'a mut VisualTestContext {
    let (_, cx) = cx.add_window_view(move |_, _| View(source));
    cx.simulate_resize(gpui::size(px(800.0), px(1200.0)));
    cx.run_until_parked();
    cx
}

fn bounds(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

const NOTES: &str = "## What's Changed
* feat: logger by @someone in https://github.com/o/r/pull/4
* fix: a much longer line about what changed in this release, long enough that it cannot fit on one line of the box and has to wrap

Plain paragraph.

```
let x = 1;
```
";

#[gpui::test]
fn release_notes_lay_out_as_styled_blocks(cx: &mut TestAppContext) {
    let cx = draw(cx, NOTES);
    let md = bounds(cx, "md");
    let (heading, list, para, code) = (
        bounds(cx, "md-0"),
        bounds(cx, "md-1"),
        bounds(cx, "md-2"),
        bounds(cx, "md-3"),
    );
    // ブロックは上から順に、重ならずに並ぶ。
    for (upper, lower) in [(heading, list), (list, para), (para, code)] {
        assert!(upper.bottom() <= lower.top(), "{upper:?} / {lower:?}");
    }
    assert!(code.bottom() <= md.bottom());
    // 見出しは1行でも本文の1行より高い（大きい文字）。
    assert!(
        heading.size.height > para.size.height,
        "{heading:?} / {para:?}"
    );
    // 一覧の文字はマーカーの右から始まり、一覧の左端より下がる。
    let (marker, first) = (bounds(cx, "md-1-0-marker"), bounds(cx, "md-1-0-0"));
    assert!(marker.right() <= first.left(), "{marker:?} / {first:?}");
    assert!(first.left() > list.left());
    // 長い行はコンテナの幅の中で折り返して、何行にもなる（1行の段落の倍より高い）。
    let long = bounds(cx, "md-1-1-0");
    assert!(long.right() <= md.right(), "{long:?} / {md:?}");
    assert!(
        long.size.height >= para.size.height * 2.0,
        "{long:?} / {para:?}"
    );
    // コードは背景の上に余白を取る（1行でも本文の1行より高い）。
    assert!(code.size.height > para.size.height);
}

/// `name` の左端近く（最初の数文字）を押す。
fn click_start_of(cx: &mut VisualTestContext, name: &'static str) {
    let b = bounds(cx, name);
    let at = point(b.left() + px(6.0), b.top() + b.size.height / 2.0);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// 押して要求されたリンク（`design::link`）を取り出す。開くのは UI 層がユーザーに確認してからで、ここでは何も開かない。
fn requested(cx: &mut VisualTestContext) -> Vec<String> {
    assert_eq!(cx.opened_url(), None, "部品はブラウザを直接開かない");
    cx.update(|window, cx| design::link::take(window, cx))
}

#[gpui::test]
fn links_and_bare_urls_ask_to_open_in_the_browser(cx: &mut TestAppContext) {
    let cx = draw(
        cx,
        "Plain words.\n\n[the docs](https://example.com/docs)\n\nhttps://example.com/bare.",
    );
    click_start_of(cx, "md-0");
    assert!(requested(cx).is_empty(), "リンクの無い文字は何も開かない");
    click_start_of(cx, "md-1");
    assert_eq!(requested(cx), ["https://example.com/docs"]);
    click_start_of(cx, "md-2");
    assert_eq!(
        requested(cx),
        ["https://example.com/bare"],
        "文末の句点は URL に入らない"
    );
}

/// 毎フレーム再描画する画面: 描画した画像を同じ高さで再利用し（リンクも押せる）、元のテキストが変わったら再描画する。
#[gpui::test]
fn redraws_reuse_the_drawing_until_the_source_changes(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| View("[the docs](https://example.com/docs)"));
    cx.simulate_resize(gpui::size(px(800.0), px(1200.0)));
    cx.run_until_parked();
    let first = bounds(cx, "md");
    // 親だけ汚して描画する（フレームループと同じ）。1回目は計測した高さで再描画し、2回目からは再利用する。
    let frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        })
    };
    frame(cx);
    frame(cx);
    assert_eq!(bounds(cx, "md"), first, "測った高さで描く");
    click_start_of(cx, "md-0");
    assert_eq!(requested(cx), ["https://example.com/docs"]);
    assert!(cx.debug_bounds("md-1").is_none());
    view.update(cx, |v, cx| {
        v.0 = "[the docs](https://example.com/docs)\n\nMore.";
        cx.notify();
    });
    frame(cx);
    assert!(cx.debug_bounds("md-1").is_some(), "変わった文字で描き直す");
    assert!(bounds(cx, "md").size.height > first.size.height);
}
