//! 設定の部品: 設定画面とセットアップウィザードが共有する、全体設定（[`Setting`]）選択用の UI 部品（[`themes`] / [`personal_colors`] /
//! [`dashboard_styles`] / [`watch_faces`] / [`accessibility`]（明るさの調整ダイアログ [`BrightnessDialog`] を含む） / [`keyboard_preview`]）。現在の設定を表示し、選択時に即座に反映する。背景（`background`）上に配置する。開閉等の小状態は呼び出し側が
//! 保持し、変更時は `set` で受け取る（ビューの型を問わない）。詳細は `crates/ui/AGENT.md` の「設定の部品」を参照。

mod dialog;
mod style;
mod watch;

pub use dialog::{BRIGHTNESS_DIALOG_PX, BrightnessDialog, COLOR_DIALOG_PX, ColorDialog};
pub use style::dashboard_styles;
pub use watch::{FacePreview, PluginFace, WatchFaces, watch_faces};

use std::cell::Cell;

use design::components;
use design::{Accent, Scheme, Theme, font_size, icons, radius, spacing};
use gpui::{App, Div, Entity, FontWeight, SharedString, Window, div, prelude::*, px, rgba};
use kernel::config::{Range, UI_SCALE_RANGE};
use kernel::{PanelId, Setting};
use preferences::{PersonalColor, Preference, TEXT_SCALE_RANGE, ThemeChoice};

use crate::keyboard::KeyboardView;
use crate::settings;
use dialog::{brightness_dialog, color_dialog};

/// 画面の操作で変更する値。カーネルの設定（[`Setting`]）と nyaw の設定（[`Preference`]）を、同じ部品で扱うためのもの。
pub trait Change: Copy + 'static {
    /// 変更をキューイングする（フレームループが次の [`crate::sync_settings`] で反映する）。
    fn queue(self, cx: &mut App);
}

impl Change for Setting {
    fn queue(self, cx: &mut App) {
        crate::set(self, cx);
    }
}

impl Change for Preference {
    fn queue(self, cx: &mut App) {
        preferences::set(self, cx);
    }
}

fn accent(c: PersonalColor) -> Accent {
    Accent::new(c.lightness, c.chroma, c.hue)
}

fn personal(a: Accent) -> PersonalColor {
    PersonalColor {
        lightness: a.lightness,
        chroma: a.chroma,
        hue: a.hue,
    }
}

/// 組み込みのテーマと、名前の文言のキー（一覧に並べる順）。
const BUILT_IN: [(ThemeChoice, Scheme, &str); 3] = [
    (ThemeChoice::Dark, Scheme::DARK, "theme.dark"),
    (ThemeChoice::Light, Scheme::LIGHT, "theme.light"),
    (ThemeChoice::Midnight, Scheme::MIDNIGHT, "theme.midnight"),
];

/// 組み込みのテーマ `choice` の色と明暗（プラグインのテーマなら `None`）。
pub fn built_in(choice: ThemeChoice) -> Option<Scheme> {
    let found = BUILT_IN.iter().find(|(c, ..)| *c == choice);
    found.map(|(_, scheme, _)| *scheme)
}

/// テーマの一覧（[`themes`]）に並べる1つ。
pub struct ThemeItem {
    pub choice: ThemeChoice,
    pub name: SharedString,
    pub scheme: Scheme,
}

/// 組み込みのテーマ（一覧に並べる順）。
pub fn built_in_themes(cx: &App) -> Vec<ThemeItem> {
    BUILT_IN
        .map(|(choice, scheme, key)| ThemeItem {
            choice,
            name: i18n::t(cx, key),
            scheme,
        })
        .into()
}

/// テーマの一覧（`setting-theme-<設定の値>`）。押すとすぐにそのテーマに切り替わる。プレビューには、パーソナルカラーを使う
/// テーマなら、今のパーソナルカラーを当てる。
pub fn themes(items: impl IntoIterator<Item = ThemeItem>, cx: &App) -> Div {
    let theme = Theme::current(cx);
    let now = preferences::get(cx);
    let current = now.personal_color.map_or(Accent::DEFAULT, accent);
    let items: Vec<ThemeItem> = items.into_iter().collect();
    // 名前が収まるよう、文字が大きいときは列を減らす。組み込みのテーマは名前が短いので減らさない（ウィザードの1画面に収める）。
    let short = items.iter().all(|item| built_in(item.choice).is_some());
    let columns = if now.text_scale > 1.1 && !short { 2 } else { 3 };
    let tiles = items.into_iter().map(|item| {
        let choice = item.choice;
        let id = format!("setting-theme-{}", choice.key());
        let shown = item.scheme.with(current);
        components::theme_tile(&theme, id, &shown, item.name, choice == now.theme)
            .on_click(move |_, _, cx| preferences::set(Preference::Theme(choice), cx))
    });
    components::choice_grid(&theme, columns, tiles)
}

/// パーソナルカラー: 履歴（`accent-<名前>`）と、カスタムカラー作成（`accent-custom`）。カラー作成ダイアログは `panel` の
/// 子パネルとして開く。今のテーマがパーソナルカラーを使わなければ `None`（選んだ色は設定に残る）。
pub fn personal_colors(panel: PanelId, cx: &mut App) -> Option<Div> {
    if !Scheme::current(cx).personal_color {
        return None;
    }
    let theme = Theme::current(cx);
    let now = preferences::get(cx);
    let current = now.personal_color.map_or(Accent::DEFAULT, accent);
    // 履歴: カスタムカラー（新しい順）の後にプリセットカラーを配置する。
    let custom = now.color_history.into_iter().flatten().map(accent);
    let colors = components::accent_row(
        &theme,
        current,
        &Accent::history(current, custom),
        |name| i18n::t(cx, &format!("color.{name}")),
        |a, _, cx| preferences::set(Preference::PersonalColor(personal(a)), cx),
        move |_, _, cx| {
            let dialog = color_dialog(panel, current);
            crate::dialog::spawn(dialog, cx);
        },
    );
    Some(components::group(
        &theme,
        i18n::t(cx, "settings.appearance.personal_color"),
        components::card(&theme).p(px(spacing::MD)).child(colors),
    ))
}

/// テキストサンプルを配置するコンテナの高さ（px）。最大サイズのテキストでもサンプルが収まり、サイズ変更時に下の項目が動かない。
const SAMPLE_HEIGHT: f32 = 200.0;
/// スライダー行に配置するスライダーの長さ（px）。
const ROW_SLIDER: f32 = 240.0;

/// 刻みのある設定のスライダー行。行の ID は `id`、スライダーの ID は `{id}-slider`。値の範囲と刻みは、設定を丸める側と同じ
/// 定義（`range`）を使う。
pub struct StepRow {
    pub id: &'static str,
    pub glyph: &'static design::Icon,
    pub label: SharedString,
    pub range: Range,
    /// 今の設定の値。
    pub now: f32,
    /// 値の表示。
    pub show: fn(f32) -> SharedString,
}

impl StepRow {
    /// 刻みの境界を越えるたびに設定を変える行。
    pub fn live<C: Change>(self, theme: &Theme, set: fn(f32) -> C) -> components::Button {
        let on_change = stepped(self.range, self.now, set);
        self.item(theme, self.now, |s| s, on_change)
    }

    /// 動かしている間は値だけを見せ、離したときに設定を変える行と、見せている値。変えると画面が動いたり大きさが変わったりする
    /// 設定に使う。
    pub fn on_release<C: Change>(
        self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut App,
        set: fn(f32) -> C,
    ) -> (components::Button, f32) {
        let (range, now) = (self.range, self.now);
        // 動かしている値と、離したか。離した後は、設定が追いつくまで値を保つ。
        let key = SharedString::from(format!("{}-draft", self.id));
        let draft = window.use_keyed_state(key, cx, |_, _| None::<(f32, bool)>);
        let pending = (*draft.read(cx)).filter(|&(to, done)| !(done && range.same(to, now)));
        if pending.is_none() && draft.read(cx).is_some() {
            draft.update(cx, |d, _| *d = None);
        }
        let value = pending.map_or(now, |(to, _)| to);
        let (moving, done) = (draft.clone(), draft);
        let release = move |_: f32, _: &mut Window, cx: &mut App| {
            let to = done.update(cx, |d, cx| {
                cx.notify();
                d.as_mut().map(|(to, released)| {
                    *released = true;
                    *to
                })
            });
            if let Some(to) = to {
                set(to).queue(cx)
            }
        };
        let row = self.item(
            theme,
            value,
            |slider| slider.on_release(release),
            move |at, _, cx| {
                let to = Some((range.at(at), false));
                moving.update(cx, |d, cx| {
                    if *d != to {
                        *d = to;
                        cx.notify();
                    }
                })
            },
        );
        (row, value)
    }

    fn item(
        &self,
        theme: &Theme,
        value: f32,
        finish: impl FnOnce(components::Slider) -> components::Slider,
        on_change: impl Fn(f32, &mut Window, &mut App) + 'static,
    ) -> components::Button {
        let id = format!("{}-slider", self.id);
        let slider = components::slider(theme, id, self.range.position(value), on_change);
        components::slider_item(
            theme,
            self.id,
            self.glyph,
            self.label.clone(),
            (self.show)(value),
            finish(slider).length(ROW_SLIDER),
        )
    }
}

/// スライダーの位置を `range` の刻みに丸め、刻みの境界を越えたときだけ設定を変える処理。
/// 同じ描画のあいだに届く変更（両手で同じつまみを動かすなど）は、まとめて設定に反映される。描画時の値 `now` ではなく直前に
/// キューへ入れた値と比べ、元の値へ戻す変更も捨てない。
fn stepped<C: Change>(
    range: Range,
    now: f32,
    set: fn(f32) -> C,
) -> impl Fn(f32, &mut Window, &mut App) + 'static {
    let queued = Cell::new(now);
    move |at, _, cx| {
        let to = range.at(at);
        if !range.same(to, queued.replace(to)) {
            set(to).queue(cx)
        }
    }
}

/// 倍率の表示（`110%`）。
pub fn percent(scale: f32) -> SharedString {
    format!("{:.0}%", scale * 100.0).into()
}

/// テキストサンプル（`a11y-sample`）: アイコン付き見出し・本文・補足のカード。テキストとアイコンには現在の設定（テキストサイズ・太字）が
/// そのまま適用される。`zoom` はサンプルの拡大率（操作中の UI スケールを、確定後に見えるサイズで表示する）。
fn text_sample(theme: &Theme, zoom: f32, cx: &App) -> Div {
    let s = |v: f32| px(v * zoom);
    let line = |size: f32| div().text_size(s(size));
    components::card(theme)
        .debug_selector(|| "a11y-sample".into())
        .flex_none()
        .flex()
        .flex_col()
        .gap(s(spacing::XS))
        .px(s(spacing::XL))
        .py(s(spacing::LG))
        .rounded(s(radius::LG))
        .whitespace_nowrap()
        .child(
            line(font_size::LG)
                .flex()
                .items_center()
                .gap(s(spacing::SM))
                .font_weight(FontWeight::BOLD)
                .child(design::icon(&icons::TEXT_AA).size(s(font_size::LG)))
                .child(i18n::t(cx, "accessibility.sample_title")),
        )
        .child(line(font_size::MD).child(i18n::t(cx, "accessibility.sample_body")))
        .child(
            line(font_size::SM)
                .text_color(rgba(theme.neutral_text_low))
                .child(i18n::t(cx, "accessibility.sample_caption")),
        )
}

/// アクセシビリティ: 上にテキストサンプル（`a11y-preview` コンテナ内に `a11y-sample`）、下に5つの対等な項目。テキストサイズ
/// （`setting-text-size`）は操作時に即座に反映する。UI スケール（`setting-ui-scale`）は確定時にパネル自体のサイズが変わるため、
/// 操作中はサンプルのみを拡縮して表示し、解放時に確定する。太字（`setting-bold-text`）と動きを減らす（`setting-reduce-motion`）はスイッチ。
/// 明るさ（`setting-brightness`）は今の値を示し、押して明るさの調整ダイアログ（[`BrightnessDialog`]）を `panel` の子パネルとして開く。
/// 倍率は刻みにスナップする。操作中の値はこの部品が内部に保持する（呼び出し側に状態は不要）。
pub fn accessibility(panel: PanelId, window: &mut Window, cx: &mut App) -> Div {
    let theme = Theme::current(cx);
    let now = settings(cx);
    let saved = preferences::get(cx);
    let text = StepRow {
        id: "setting-text-size",
        glyph: &icons::TEXT_AA,
        label: i18n::t(cx, "accessibility.text_size"),
        range: TEXT_SCALE_RANGE,
        now: saved.text_scale,
        show: percent,
    }
    .live(&theme, Preference::TextScale);
    // 操作中の UI スケール（`ui`）は、確定するまでサンプルと値の表示だけに使う。
    let (ui_scale, ui) = StepRow {
        id: "setting-ui-scale",
        glyph: &icons::FRAME_CORNERS,
        label: i18n::t(cx, "accessibility.ui_scale"),
        range: UI_SCALE_RANGE,
        now: now.ui_scale,
        show: percent,
    }
    .on_release(&theme, window, cx, Setting::UiScale);

    let bold = components::switch_item(
        &theme,
        "setting-bold-text",
        &icons::TEXT_B,
        i18n::t(cx, "accessibility.bold_text"),
        saved.bold_text,
    )
    .on_click(move |_, _, cx| preferences::set(Preference::BoldText(!saved.bold_text), cx));

    let reduce_motion = components::switch_item(
        &theme,
        "setting-reduce-motion",
        &icons::WAVE_SINE,
        i18n::t(cx, "accessibility.reduce_motion"),
        saved.reduce_motion,
    )
    .on_click(move |_, _, cx| preferences::set(Preference::ReduceMotion(!saved.reduce_motion), cx));

    let brightness = components::menu_item(
        &theme,
        "setting-brightness",
        &icons::SUN,
        i18n::t(cx, "accessibility.brightness"),
    )
    .child(
        div()
            .debug_selector(|| "setting-brightness-value".into())
            .flex_none()
            .text_color(rgba(theme.neutral_text_low))
            .child(percent(now.brightness)),
    )
    .child(
        design::icon(&icons::CARET_RIGHT)
            .size(px(font_size::MD))
            .color(rgba(theme.neutral_text_low)),
    )
    .on_click(move |_, _, cx| {
        let dialog = brightness_dialog(panel);
        crate::dialog::spawn(dialog, cx);
    });

    div()
        .flex()
        .flex_col()
        .gap(px(spacing::LG))
        .child(
            div()
                .debug_selector(|| "a11y-preview".into())
                .flex_none()
                .w_full()
                .h(px(SAMPLE_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                // 拡大しすぎたサンプルはコンテナでクリップする（下の項目に重ねない）。
                .overflow_hidden()
                .child(text_sample(&theme, ui / now.ui_scale, cx)),
        )
        .child(components::list(
            &theme,
            [text, ui_scale, brightness, bold, reduce_motion],
        ))
}

/// キーボードプレビューコンテナの高さ（px）。設定画面幅ではフルサイズは幅一杯、他の種類は高さ一杯に収まる。
const KEYBOARD_PREVIEW_HEIGHT: f32 = 200.0;

/// [`keyboard_preview`] に表示するキーボードを生成する（呼び出し側が保持する）。`panel` はプレビューを配置するパネル（キー音の再生元）。
pub fn new_keyboard_preview(panel: PanelId, cx: &mut App) -> Entity<KeyboardView> {
    cx.new(|cx| KeyboardView::preview(panel, cx))
}

/// [`new_keyboard_preview`] と同じプレビューを、構築済みの `keyboard` で作る（[`KeyboardView::preview_of`]）。
pub fn keyboard_preview_of(
    panel: PanelId,
    keyboard: kernel::subsystems::keyboard::Keyboard,
    cx: &mut App,
) -> Entity<KeyboardView> {
    cx.new(|cx| KeyboardView::preview_of(panel, keyboard, cx))
}

/// キーボードプレビュー（高さ固定のコンテナ `keyboard-preview` の中央に、背景 `keyboard-preview-card` とキー `virtual-keyboard`）:
/// 現在の設定の種類・OS 配列のキーボードを、表示時と同じ背景に載せ、コンテナに収まるよう縮小表示する（幅変更時も
/// はみ出さない）。キーは押下可能で、キー音設定に従って再生される（入力は送出しない）。種類変更時も下の項目は動かない。
pub fn keyboard_preview(keys: &Entity<KeyboardView>, cx: &App) -> Div {
    div()
        .debug_selector(|| "keyboard-preview".into())
        .flex_none()
        .w_full()
        .h(px(KEYBOARD_PREVIEW_HEIGHT))
        .child(crate::keyboard::preview(keys, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// スライダー位置と倍率は、範囲の端から端まで刻みごとに往復可能（任意の位置で範囲内の刻みにスナップする）。
    #[test]
    fn scale_stops_snap_to_steps_and_round_trip() {
        for range in [TEXT_SCALE_RANGE, UI_SCALE_RANGE] {
            let Range { min, max, step } = range;
            assert!(range.same(range.at(0.0), min));
            assert!(range.same(range.at(1.0), max));
            assert!(range.same(range.at(-3.0), min), "範囲外は端に丸める");
            assert!(range.same(range.at(9.0), max));
            let steps = ((max - min) / step).round() as usize;
            for i in 0..=steps {
                let scale = min + i as f32 * step;
                let at = range.position(scale);
                assert!(range.same(range.at(at), scale), "{scale}");
                // 刻みの間の値は近い刻みにスナップする。
                let nudged = at + 0.3 / steps as f32;
                assert!(range.same(range.at(nudged), scale), "{scale}");
            }
            assert!(range.same(range.at(range.position(1.0)), 1.0));
        }
        assert_eq!(percent(1.0), "100%");
        assert_eq!(percent(0.7 + 2.0 * UI_SCALE_RANGE.step), "90%");
        assert_eq!(percent(1.3000001), "130%");
    }

    /// 同じ描画のあいだに動かして元の値へ戻しても、最後の値を捨てない。刻みの中の動きと、同じ値への動きでは変えない。
    #[gpui::test]
    fn a_return_to_the_starting_value_in_the_same_batch_is_queued(cx: &mut gpui::TestAppContext) {
        let cx = cx.add_empty_window();
        let range = preferences::VOLUME_RANGE;
        let change = stepped(range, 0.5, Preference::KeySoundVolume);
        let queued = cx.update(|window, cx| {
            for at in [0.52, 0.7, 0.71, 0.5] {
                change(at, window, cx);
            }
            std::mem::take(&mut cx.default_global::<preferences::State>().changes)
        });
        let expected = [0.7, 0.5].map(Preference::KeySoundVolume);
        assert_eq!(queued, expected);
    }

    #[test]
    fn colors_round_trip_between_the_setting_and_the_look() {
        let color = PersonalColor {
            lightness: 0.66,
            chroma: 0.21,
            hue: 350.0,
        };
        assert_eq!(personal(accent(color)), color);
        assert_eq!(accent(color).name(), Some("pink"));
    }
}
