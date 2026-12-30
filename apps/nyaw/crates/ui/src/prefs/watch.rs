//! 手首の時計の文字盤の選択（[`watch_faces`]）とプレビュー。

use std::rc::Rc;

use design::components::{self, Variant};
use design::{Theme, font_size, icons, radius, spacing};
use gpui::{App, ClickEvent, Div, FontWeight, SharedString, Window, div, prelude::*, px, rgba};
use kernel::PanelId;
use preferences::{Preference, WristChoice, WristFace};

use crate::{PopoverAlign, PopoverItem, popover_button};

/// 選べるプラグインの文字盤。
#[derive(Clone, Debug)]
pub struct PluginFace {
    pub choice: WristChoice,
    pub title: SharedString,
    /// 種類（プラグインが書いていなければ `None`。すべての種類を出すときだけ並べる）。
    pub kind: Option<WristFace>,
    /// nyaw に同梱したプラグインの文字盤か（名前の下に、プラグインではなく種類を出す）。
    pub bundled: bool,
}

/// wrist の文字盤プレビュー（文字盤と直径 px）を描画する関数と、選べるプラグインの文字盤。画面間で直接依存
/// しないため、文字盤を持つ wrist が GPUI のグローバルに設定し、選択画面（[`watch_faces`]）が参照する。未設定の場合、
/// プレビューは背景色の円のみで、プラグインの文字盤は並べない。
#[derive(Clone, Copy)]
pub struct FacePreview {
    pub draw: fn(WristChoice, f32, &mut App) -> Div,
    pub plugins: fn(&App) -> Vec<PluginFace>,
}

impl gpui::Global for FacePreview {}

/// 文字盤プレビュー（中央）の直径と、使用中文字盤を囲むリングの太さ・プレビューとの間隔（px。中央サイズでの値）。
const FACE_PX: f32 = 200.0;
const FACE_RING: f32 = 4.0;
const FACE_RING_GAP: f32 = 6.0;

/// [`watch_faces`] の内部状態。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WatchFaces {
    /// フィルターする種類（`None` = 全種類）。
    pub face: Option<WristFace>,
    /// 中央に表示中の文字盤（`None` = 現在使用中のもの）。
    pub at: Option<WristChoice>,
}

impl WatchFaces {
    /// 表示する文字盤の一覧（種類でフィルター済み。組み込みのデザインを定義順に並べ、後ろにプラグインの文字盤 `plugins` を
    /// 並べる）。
    pub fn designs(&self, plugins: &[PluginFace]) -> Vec<WristChoice> {
        let kinds = WristFace::ALL.iter();
        let kinds = kinds.filter(|&&f| self.face.is_none_or(|only| only == f));
        let builtin = kinds.flat_map(|f| f.designs().iter().copied().map(WristChoice::from));
        let plugins = plugins.iter();
        let plugins = plugins.filter(|p| self.face.is_none() || p.kind == self.face);
        builtin.chain(plugins.map(|p| p.choice)).collect()
    }

    /// 中央に表示する文字盤: 閲覧中のもの。一覧にない場合（フィルター変更時）は使用中の `used`、それもなければ先頭。
    pub fn shown(&self, used: WristChoice, plugins: &[PluginFace]) -> WristChoice {
        self.shown_in(used, &self.designs(plugins))
    }

    fn shown_in(&self, used: WristChoice, designs: &[WristChoice]) -> WristChoice {
        let wanted = [self.at, Some(used)].into_iter().flatten();
        let found = wanted.into_iter().find(|d| designs.contains(d));
        found.unwrap_or(designs[0])
    }
}

/// 文字盤プレビュー1つ（一辺 `side` の正方形。`watch-face-<設定の値>`）。使用中のものは控えめなテキスト色のリングで囲む（ライトは
/// 濃い灰、ダークは明るい灰。塗り色だと文字盤デザインの一部に見えるものがあり、テキスト色そのままでは文字盤より目立つ）。
fn face(design: WristChoice, used: bool, side: f32, theme: &Theme, cx: &mut App) -> Div {
    let k = side / FACE_PX;
    let (ring, gap) = (FACE_RING * k, FACE_RING_GAP * k);
    let color = if used { theme.neutral_text_low } else { 0 };
    let d = side - 2.0 * (ring + gap);
    let dial = match cx.try_global::<FacePreview>().copied() {
        Some(preview) => (preview.draw)(design, d, cx),
        None => div()
            .size(px(d))
            .rounded(px(radius::FULL))
            .circular_corners()
            .bg(rgba(theme.card)),
    };
    div()
        .debug_selector(move || format!("watch-face-{}", design.key()))
        .size(px(side))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::FULL))
        // リングは正円（全域のスーパーエリプスからは外す）。
        .circular_corners()
        .border(px(ring))
        .border_color(rgba(color))
        .child(dial)
}

/// wrist の文字盤: 上から種類フィルター（`watch-kind` → `watch-kind-all` / `-<種類>`）、弧状に並ぶプレビュー（`watch-faces`。押下したまま
/// 左右に移動。端はループする）、中央のデザイン名（左右の `watch-prev` / `watch-next` でも切替可能）、`watch-set`（押下で該当
/// デザインに設定。使用中デザインでは無効表示で「設定中」）。使用中デザインのプレビューはリングで囲む。`panel` は置くパネル
/// （種類の選択肢をその子パネルで開く）。
pub fn watch_faces(
    panel: PanelId,
    state: WatchFaces,
    set: impl Fn(WatchFaces, &mut Window, &mut App) + Clone + 'static,
    cx: &mut App,
) -> Div {
    let theme = Theme::current(cx);
    let used = preferences::get(cx).wrist_design;
    let plugins = match cx.try_global::<FacePreview>() {
        Some(preview) => (preview.plugins)(cx),
        None => Vec::new(),
    };
    let designs: Rc<[WristChoice]> = state.designs(&plugins).into();
    let shown = state.shown_in(used, &designs);
    let plugin = plugins.iter().find(|p| p.choice == shown);
    let at = designs.iter().position(|&d| d == shown).unwrap_or(0);
    let len = designs.len();

    // 種類のフィルター。
    let kind = |face: Option<WristFace>, cx: &App| match face {
        Some(f) => i18n::t(cx, &format!("watch.face.{}", f.key())),
        None => i18n::t(cx, "watch.all"),
    };
    let kinds = [None]
        .into_iter()
        .chain(WristFace::ALL.iter().copied().map(Some));
    let options = kinds
        .map(|face| {
            let set = set.clone();
            let id = format!("watch-kind-{}", face.map_or("all", WristFace::key));
            PopoverItem::option(
                id,
                kind(face, cx),
                face == state.face,
                move |_, window, cx| set(WatchFaces { face, ..state }, window, cx),
            )
        })
        .collect();
    let kinds = components::dropdown(
        &theme,
        "watch-kind",
        Variant::OnBackground,
        None,
        kind(state.face, cx),
    );
    let kinds = popover_button(kinds, panel, PopoverAlign::Center, options);

    // 弧状に並ぶプレビュー。中央に表示するデザインの切替は `pick`（引数は一覧内のインデックス）。
    let pick = {
        let (set, designs) = (set.clone(), designs.clone());
        move |i: usize, window: &mut Window, cx: &mut App| {
            let next = WatchFaces {
                at: Some(designs[i]),
                ..state
            };
            set(next, window, cx)
        }
    };
    let faces = {
        let designs = designs.clone();
        move |i: usize, side: f32, _: &mut Window, cx: &mut App| {
            let theme = Theme::current(cx);
            face(designs[i], designs[i] == used, side, &theme, cx).into_any_element()
        }
    };
    let carousel = components::carousel(
        "watch-faces",
        len,
        at,
        components::arc(FACE_PX),
        faces,
        pick.clone(),
    );
    let turn = |id: &'static str, glyph, tip: SharedString, to: usize| {
        let pick = pick.clone();
        components::icon_button(&theme, id, glyph, tip, Variant::OnBackground)
            .on_click(move |_: &ClickEvent, window, cx| pick(to, window, cx))
    };
    let previous = turn(
        "watch-prev",
        &icons::CARET_LEFT,
        i18n::t(cx, "watch.previous"),
        (at + len - 1) % len,
    );
    let next = turn(
        "watch-next",
        &icons::CARET_RIGHT,
        i18n::t(cx, "watch.next"),
        (at + 1) % len,
    );

    // 使用中デザインでは無効状態で「設定中」を表示する。
    let apply = if shown == used {
        components::disabled_button(&theme, "watch-set", i18n::t(cx, "watch.in_use"))
    } else {
        components::button(
            &theme,
            "watch-set",
            i18n::t(cx, "watch.set"),
            Variant::Primary,
        )
        .on_click(move |_, _, cx| preferences::set(Preference::WristDesign(shown), cx))
    };
    // 名前と種類。幅をプレビューと同一に固定し、名前の長さで左右のボタンが移動しないようにする。
    let name = div()
        .w(px(FACE_PX))
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .child(
            div()
                .debug_selector(|| "watch-name".into())
                .max_w_full()
                .truncate()
                .text_size(px(font_size::LG))
                .font_weight(FontWeight::BOLD)
                .child(match shown {
                    WristChoice::Builtin(d) => i18n::t(cx, &format!("watch.design.{}", d.key())),
                    WristChoice::Plugin(_) => plugin.map(|p| p.title.clone()).unwrap_or_default(),
                }),
        )
        .child(
            div()
                .text_size(px(font_size::SM))
                .text_color(rgba(theme.neutral_text_low))
                .child(match shown {
                    WristChoice::Builtin(d) => kind(Some(d.face()), cx),
                    WristChoice::Plugin(_) => match plugin {
                        Some(p) if p.bundled && p.kind.is_some() => kind(p.kind, cx),
                        _ => i18n::t(cx, "watch.plugin"),
                    },
                }),
        );
    // プレビューの上下に同じ余白を設ける（上は中央プレビューの上端、下は弧で下がった隣接プレビューの下端から）。
    div()
        .flex()
        .flex_col()
        .items_center()
        .child(kinds)
        .child(div().w_full().my(px(spacing::XL)).child(carousel))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(spacing::XL))
                .child(previous)
                .child(name)
                .child(next),
        )
        .child(div().mt(px(spacing::LG)).child(apply))
}

#[cfg(test)]
mod tests {
    use super::*;
    use preferences::WristDesign;

    #[test]
    fn faces_are_filtered_by_kind_and_keep_what_is_shown() {
        let built_in = |f: WristFace| f.designs().iter().copied().map(WristChoice::from);
        let face = |id: &str, kind| PluginFace {
            choice: WristChoice::plugin(&format!("com.example.faces/{id}")).unwrap(),
            title: id.to_string().into(),
            kind,
            bundled: false,
        };
        let plugins = [face("a", None), face("b", Some(WristFace::Digital))];
        let [a, b] = [0, 1].map(|i| plugins[i].choice);
        let first = WristChoice::from(WristDesign::Numbers);
        let all = WatchFaces::default();
        // プラグインの文字盤は、組み込みの後ろに並ぶ。
        let every = built_in(WristFace::Analog).chain(built_in(WristFace::Digital));
        let every: Vec<_> = every.chain([a, b]).collect();
        assert_eq!(all.designs(&plugins), every);
        assert_eq!(all.shown(a, &plugins), a, "使用中の文字盤");
        let looking = WatchFaces { at: Some(b), ..all };
        assert_eq!(looking.shown(a, &plugins), b, "閲覧中の文字盤");
        // 種類で絞ると、その種類のものだけが並ぶ。種類を書いていないプラグインの文字盤は並ばない。閲覧中のものも使用中の
        // ものも一覧に無ければ、先頭を表示する。
        let digital = WatchFaces {
            face: Some(WristFace::Digital),
            at: Some(a),
        };
        let digital_only: Vec<_> = built_in(WristFace::Digital).chain([b]).collect();
        assert_eq!(digital.designs(&plugins), digital_only);
        assert_eq!(digital.shown(a, &plugins), digital_only[0]);
        // 使っているプラグインの文字盤が一覧に無ければ（プラグインを無効にしたなど）、先頭を表示する。
        assert_eq!(all.shown(a, &[]), first);
    }
}
