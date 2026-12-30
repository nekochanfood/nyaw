//! 文字盤の面に出す一覧: コンポーズモードの「メニュー」と「…」のボタンが開く。丸い面が下から滑り上がって文字盤を覆い、
//! 末尾の「戻る」で文字盤に戻る。背景が常に黒いため、画面のテーマによらずダークの色を使う。

use super::*;
use design::animation::{Motion, Transition};
use design::cue;
use design::dial::{Pen, fade};
use std::f32::consts::{FRAC_PI_2, PI};

const RADIUS: f32 = FACE_PX / 2.0;
/// コンテンツをクリッピングする円の半径（px）。外側にスクロール位置の弧を置く。
const CLIP: f32 = RADIUS - 12.0;
/// 行の幅と、行どうしの間隔（px）。行の高さは周りのボタンと同じ。
const ROW_WIDTH: f32 = 255.0;
const ROW_GAP: f32 = 6.0;
/// 見出しの中心の位置と、最初の行の上端（px）。
const TITLE: f32 = 52.0;
const FIRST: f32 = 72.0;
/// 「戻る」の高さと、左右の端の丸みの半径（px）。
const BACK: f32 = 75.0;
const BACK_CAP: f32 = 24.0;
/// スクロール位置の弧の、3時からの開き（周の割合）、中心からの距離（半径に対する割合）、太さ（px）。
const BAR_SPAN: f32 = 0.053;
const BAR_REACH: f32 = 0.95;
const BAR_WIDTH: f32 = 4.5;

/// 文字盤の面に開いている一覧。
pub(super) struct Listing {
    /// 開いたボタン（[`Act::Menu`] か [`Act::More`]）。
    pub(super) of: Act,
    /// どこまで開いたか（0..=1）。
    shown: Transition,
    scroll: ScrollHandle,
}

impl Listing {
    /// `from` は開き始めの [`Self::shown`]。
    fn open(of: Act, from: f32, cx: &App) -> Self {
        let mut shown = Transition::rest(from);
        let animated = design::drive::animated(cx);
        shown.go(1.0, Motion::Morph, design::drive::now(), animated);
        Self {
            of,
            shown,
            scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn close(&mut self, cx: &App) {
        let animated = design::drive::animated(cx);
        (self.shown).go(0.0, Motion::Morph, design::drive::now(), animated);
    }

    /// 開いているか（閉じる途中なら `false`）。
    pub(super) fn is_open(&self) -> bool {
        self.shown.target() == 1.0
    }
}

fn row_top(i: usize) -> f32 {
    FIRST + i as f32 * (BUTTON + ROW_GAP)
}

/// 行が `rows` 個のときの「戻る」の上端。短い一覧では文字盤の下の縁に、長い一覧では最後の行の下に置く。
fn back_top(rows: usize) -> f32 {
    row_top(rows).max(RADIUS + CLIP - BACK)
}

/// 行が `rows` 個のときのコンテンツの高さ。最後までスクロールすると、「戻る」が文字盤の下の縁に来る。
fn content_height(rows: usize) -> f32 {
    back_top(rows) + BACK + RADIUS - CLIP
}

/// 中心の高さが `y` の行の倍率。上下の縁に近いほど、円の幅に合わせて縮める。
fn shrink(y: f32) -> f32 {
    let far = ((y - RADIUS).abs() / RADIUS - 0.3).clamp(0.0, 0.7);
    // スクロールの間に文字の大きさの種類が増えすぎないよう、段階に丸める。
    ((1.0 - 0.5 * far) * 32.0).round() / 32.0
}

/// 中心の高さが `y` で倍率が `k` の行の幅。左右の丸い端がクリッピングの円に収まるまで狭める（円の外へ出ていく間は、
/// 読める幅で止める）。
fn row_width(y: f32, k: f32) -> f32 {
    const LEAST: f32 = 150.0;
    let cap = BUTTON * k / 2.0;
    let half = ((CLIP - cap).powi(2) - (y - RADIUS).powi(2))
        .max(0.0)
        .sqrt()
        + cap;
    (2.0 * half).clamp(LEAST, ROW_WIDTH * k)
}

/// 「戻る」の輪郭（幅が文字盤の直径、高さが [`BACK`] の枠の左上が原点）。上の辺と、下のクリッピングの円の両方に接する
/// 丸みで左右の端をつなぐ。
fn back_outline() -> Vec<(f32, f32)> {
    let top = CLIP - BACK;
    let y = top + BACK_CAP;
    let x = ((CLIP - BACK_CAP).powi(2) - y * y).sqrt();
    let join = y.atan2(x);
    let arc = |(cx, cy): (f32, f32), r: f32, from: f32, to: f32| {
        const STEPS: usize = 24;
        (0..=STEPS).map(move |i| {
            let a = from + (to - from) * i as f32 / STEPS as f32;
            (RADIUS + cx + r * a.cos(), cy + r * a.sin() - top)
        })
    };
    arc((x, y), BACK_CAP, -FRAC_PI_2, join)
        .chain(arc((0.0, 0.0), CLIP, join, PI - join))
        .chain(arc((-x, y), BACK_CAP, PI - join, PI + FRAC_PI_2))
        .collect()
}

impl Compose {
    /// 文字盤の面に一覧を開く: `more` が `None` ならメニュー、`Some(top)` なら弧に入りきらないボタン。
    /// スクリーンショット撮影用。
    #[cfg(any(test, feature = "test-support"))]
    pub fn show_list(&mut self, more: Option<bool>, cx: &mut Context<Self>) {
        self.toggle_list(more.map_or(Act::Menu, Act::More), cx);
    }

    /// 一覧 `of` が開いているか。
    pub(super) fn list_open(&self, of: &Act) -> bool {
        (self.list.as_ref()).is_some_and(|l| l.is_open() && l.of == *of)
    }

    /// 一覧 `of` を文字盤の面に開く（開いていれば閉じる）。
    pub(super) fn toggle_list(&mut self, of: Act, cx: &mut Context<Self>) {
        if self.list_open(&of) {
            self.close_list(cx);
        } else {
            // 別の一覧が開いていれば、文字盤を挟まずに内容だけを替える。
            let open = self.list.as_ref().is_some_and(Listing::is_open);
            self.list = Some(Listing::open(of, f32::from(u8::from(open)), cx));
            ui::notify(self.panel, cx);
        }
    }

    pub(super) fn close_list(&mut self, cx: &mut Context<Self>) {
        if let Some(list) = &mut self.list {
            list.close(cx);
            ui::notify(self.panel, cx);
        }
    }

    /// 開いている一覧と、トランジション中か。閉じ終えた一覧は破棄する。
    pub(super) fn draw_list(&mut self, cx: &mut Context<Self>) -> (Option<Div>, bool) {
        let Some(of) = self.list.as_ref().map(|l| l.of.clone()) else {
            return (None, false);
        };
        let (title, entries) = match of {
            Act::More(top) => (more_label(top, cx), self.arc(top, cx).1),
            _ => (i18n::t(cx, "dashboard.menu"), menu_entries(cx)),
        };
        let Some(list) = &mut self.list else {
            return (None, false);
        };
        // 開いている間に項目が無くなったら（ミラーリングが終わった、など）、文字盤に戻す。
        if entries.is_empty() {
            list.close(cx);
        }
        let (shown, moving) = list.shown.at(design::drive::now());
        if shown == 0.0 && !moving {
            self.list = None;
            return (None, false);
        }
        let (live, scroll) = (list.is_open(), list.scroll.clone());
        let current = Theme::current(cx).for_bar();
        let themed = current.surfaces.card.material.is_some();
        let has_surfaces = current.surfaces != design::Surfaces::default();
        let theme = if themed {
            current
        } else if has_surfaces {
            Theme {
                surfaces: current.surfaces,
                ..Theme::DARK
            }
        } else {
            Theme::DARK
        };
        let height = content_height(entries.len());
        let room = height - FACE_PX;
        let scrolled = (-f32::from(scroll.offset().y)).clamp(0.0, room);

        let content = |id: &'static str| {
            let rows = entries.iter().enumerate().map(|(i, e)| {
                let top = row_top(i);
                let y = top + BUTTON / 2.0 - scrolled;
                let k = shrink(y);
                let (w, h) = (row_width(y, k), BUTTON * k);
                let row = components::tile(&theme, e.key.clone())
                    .flex_row()
                    .justify_start()
                    .absolute()
                    .left(px(RADIUS - w / 2.0))
                    .top(px(top + (BUTTON - h) / 2.0))
                    .w(px(w))
                    .h(px(h))
                    .p_0()
                    .px(px(21.0 * k))
                    .gap(px(spacing::MD * k))
                    .rounded(px(h / 2.0))
                    .text_size(px(font_size::MD * k))
                    .when(e.act == Act::Quit, |b| {
                        b.text_color(rgba(theme.danger_text))
                    })
                    .child(e.glyph.draw(font_size::LG * k))
                    .child(div().flex_1().min_w_0().truncate().child(e.label.clone()))
                    .children(
                        (e.primary)
                            .then(|| design::icon(&icons::CHECK).size(px(font_size::MD * k))),
                    );
                // 閉じていく間の行は押せない（二重に選ばないように）。
                if !live {
                    return row;
                }
                let act = e.act.clone();
                row.on_click(cx.listener(move |this, _, window, cx| {
                    this.close_list(cx);
                    let (act, panel) = (act.clone(), this.panel);
                    let _ = (this.dashboard).update(cx, |d, cx| d.act(act, panel, window, cx));
                }))
            });
            let back = components::shaped_button(&theme, "compose-back", back_outline(), 0.0)
                .colors([theme.control, theme.control_hover, theme.control_active])
                .size_full()
                .pb(px(9.0))
                .gap(px(spacing::SM))
                .font_weight(FontWeight::NORMAL)
                .content(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(spacing::SM))
                        .child(design::icon(&icons::ARROW_LEFT).size(px(font_size::LG)))
                        .child(i18n::t(cx, "common.back")),
                )
                .on_press(|_, window, cx| cue::emit(cue::Cue::Click, window, cx))
                .on_click(cx.listener(|this, _, _, cx| this.close_list(cx)));
            div()
                .id(id)
                .debug_selector(move || id.into())
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .w_full()
                        .h(px(height))
                        .child(
                            div()
                                .absolute()
                                .top(px(TITLE - 10.0))
                                .left(px(RADIUS - 95.0))
                                .w(px(190.0))
                                .text_center()
                                .truncate()
                                .text_size(px(font_size::SM))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgba(theme.neutral_text))
                                .child(title.clone()),
                        )
                        .children(rows)
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(back_top(entries.len())))
                                .w_full()
                                .h(px(BACK))
                                .child(back),
                        ),
                )
        };
        let bar = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                if room < 1.0 {
                    return;
                }
                let (from, span) = (0.25 - BAR_SPAN, 2.0 * BAR_SPAN);
                let len = (FACE_PX / height).max(0.25);
                let start = (1.0 - len) * scrolled / room;
                let mut pen = Pen::new(window, bounds, 1.0);
                let mut arc = |a: f32, b: f32, color| {
                    pen.rounded_arc(
                        from + span * a,
                        from + span * b,
                        BAR_REACH,
                        BAR_WIDTH,
                        color,
                    )
                };
                arc(0.0, 1.0, fade(theme.neutral_text, 0.25));
                arc(start, start + len, theme.neutral_text);
            },
        )
        .size_full();

        // 一覧の円が、文字盤の円の中を下から滑ってくる。`circle` はクリッピングの円の、`inner` はその中のコンテンツの位置。
        let drop = (1.0 - shown) * FACE_PX;
        let disc = |r: f32, circle: f32, inner: f32, content: Div| {
            div()
                .absolute()
                .left(px(RADIUS - r))
                .top(px(RADIUS - r + circle))
                .size(px(2.0 * r))
                .rounded(px(r))
                .circular_corners()
                .overflow_hidden()
                .clip_rounded()
                .child(
                    content
                        .absolute()
                        .left(px(r - RADIUS))
                        .top(px(r - RADIUS + inner))
                        .size(px(FACE_PX)),
                )
        };
        // 重ねた円のクリッピングは内側の1つしか効かない。2つの円が重なる範囲は、交わる高さより上が一覧の円、下が
        // 文字盤の円で決まるので、滑っている間は上下に分けて描く。
        let split = if drop > 0.0 {
            (RADIUS + drop / 2.0).round()
        } else {
            0.0
        };
        let part = |id, from: f32, to: f32, circle: f32| {
            div()
                .absolute()
                .left_0()
                .top(px(from))
                .w_full()
                .h(px(to - from))
                .overflow_hidden()
                .child(disc(
                    CLIP,
                    circle - from,
                    drop - circle,
                    div().child(content(id)),
                ))
        };
        let start = px(RES as f32 / 2.0 - RADIUS);
        let disc_background = div()
            .map(|d| {
                theme.surfaces.card.apply(
                    d,
                    if themed {
                        theme.card
                    } else {
                        design::scale::BLACK
                    },
                    0.0,
                )
            })
            .rounded(px(RADIUS))
            .circular_corners()
            .child(bar);
        let view = div()
            .absolute()
            .left(start)
            .top(start)
            .size(px(FACE_PX))
            .child(disc(RADIUS, 0.0, drop, disc_background))
            .children((split > 0.0).then(|| part("compose-list-upper", 0.0, split, drop)))
            .child(part("compose-list", split, FACE_PX, 0.0));
        (Some(view), moving)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 「戻る」の輪郭には尖った角が無く、クリッピングの円の中に収まる。
    #[test]
    fn the_back_button_has_no_sharp_corner() {
        let mut points = back_outline();
        points.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 1e-2);
        let n = points.len();
        for i in 0..n {
            let (a, b, c) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
            let (u, v) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
            let turn = (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1);
            assert!((-0.01..0.2).contains(&turn), "{b:?}: {turn}");
            let from_center = (b.0 - RADIUS).hypot(b.1 + CLIP - BACK);
            assert!(from_center < CLIP + 1e-2, "{b:?}");
        }
    }

    /// 短い一覧はスクロールせずに「戻る」まで見え、長い一覧は最後までスクロールすると「戻る」が同じ所に来る。
    #[test]
    fn back_sits_at_the_bottom_of_the_face() {
        let bottom = RADIUS + CLIP - BACK;
        assert_eq!((back_top(2), content_height(2)), (bottom, FACE_PX));
        let room = content_height(8) - FACE_PX;
        assert!(room > 0.0);
        assert!((back_top(8) - room - bottom).abs() < 1e-3);
    }

    /// 画面に出ている行は縁に近いほど縮み、中央の行は元の大きさのまま。
    #[test]
    fn rows_shrink_towards_the_rim() {
        assert_eq!(shrink(RADIUS), 1.0);
        assert!(shrink(40.0) < shrink(80.0) && shrink(80.0) < 1.0);
        assert_eq!(shrink(40.0), shrink(FACE_PX - 40.0));
        assert_eq!(row_width(RADIUS, 1.0), ROW_WIDTH);
        // 丸い端が円に収まる（縁に接するまで）。
        for y in [60.0, 80.0, 100.0] {
            let (k, cap) = (shrink(y), BUTTON * shrink(y) / 2.0);
            let end = (row_width(y, k) / 2.0 - cap).hypot(y - RADIUS) + cap;
            assert!(end < CLIP + 1e-2, "{y}: {end}");
        }
    }
}
