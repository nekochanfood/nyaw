//! 設定の部品: 設定画面とセットアップウィザードが共有する、全体設定（[`Setting`]）選択用の UI 部品（[`themes`] / [`personal_colors`] /
//! [`dashboard_styles`] / [`watch_faces`] / [`accessibility`]（明るさの調整ダイアログ [`BrightnessDialog`] を含む） / [`keyboard_preview`]）。現在の設定を表示し、選択時に即座に反映する。背景（`background`）上に配置する。開閉等の小状態は呼び出し側が
//! 保持し、変更時は `set` で受け取る（ビューの型を問わない）。詳細は `crates/ui/AGENT.md` の「設定の部品」を参照。

mod style;
pub use style::dashboard_styles;

use std::cell::Cell;

use design::components::{self, Variant};
use design::{Accent, Scheme, Theme, Weight, font_size, icons, radius, spacing};
use gpui::{
    App, ClickEvent, Context, Div, Entity, FontWeight, IntoElement, Render, SharedString, Window,
    div, prelude::*, px, rgba,
};
use kernel::config::{BRIGHTNESS_RANGE, Range, UI_SCALE_RANGE};
use kernel::{PanelCommand, PanelId, Setting, Vec2};
use preferences::{
    PersonalColor, Preference, TEXT_SCALE_RANGE, ThemeChoice, WristChoice, WristFace,
};

use crate::keyboard::KeyboardView;
use crate::{PanelControl, PanelSpec, settings};
use crate::{PopoverAlign, PopoverItem, popover_button};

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
            cx.default_global::<PanelControl>().spawns.push(dialog);
        },
    );
    Some(components::group(
        &theme,
        i18n::t(cx, "settings.appearance.personal_color"),
        components::card(&theme).p(px(spacing::MD)).child(colors),
    ))
}

/// カラー作成ダイアログのサイズ（px。1px = 1mm）。縦に見出し・プレビュー・スライダー3本・ボタン2個（横1列）を配置する。
pub const COLOR_DIALOG_PX: (u32, u32) = (480, 674);

/// カラー作成ダイアログを `from` の子パネルとして開く起動仕様。`accent` を初期値として編集を開始する。
fn color_dialog(from: PanelId, accent: Accent) -> PanelSpec {
    let (w, h) = COLOR_DIALOG_PX;
    PanelSpec::child(from, true, move |id, _, _| ColorDialog::new(id, accent))
        .sized(Vec2::new(w as f32 / 1000.0, h as f32 / 1000.0), (w, h))
        // 応答して閉じるダイアログ。ナビゲーションバーは付けない。
        .without_nav_bar()
}

/// カスタムパーソナルカラー作成ダイアログ（[`personal_colors`] の `accent-custom` から開く子パネル）。スライダーで作成した色を
/// プレビューで確認し、`color-ok` でパーソナルカラーに設定して履歴に保存する（[`Preference::CustomColor`]）。`color-cancel` か外側の
/// クリックで変更せずに閉じる。
pub struct ColorDialog {
    panel: PanelId,
    /// 編集中の色。
    pub accent: Accent,
}

impl ColorDialog {
    pub fn new(panel: PanelId, accent: Accent) -> Self {
        Self { panel, accent }
    }
}

impl Render for ColorDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let (panel, draft) = (self.panel, self.accent);
        // プレビューは現在のテーマに編集中の色を適用したもの（確定まで他の画面の色は変更しない）。
        let scheme = Scheme::current(cx);
        let (w, _) = COLOR_DIALOG_PX;
        let width = w as f32 - 2.0 * (components::PANEL_MARGIN + spacing::XL);
        let this = cx.entity();
        let sliders = components::accent_sliders(
            &theme,
            draft,
            width,
            |name| i18n::t(cx, &format!("color.{name}")),
            move |a, _, cx| {
                this.update(cx, |dialog, cx| {
                    dialog.accent = a;
                    cx.notify();
                })
            },
        );
        let close = move |cx: &mut App| {
            let control = cx.default_global::<PanelControl>();
            let commands = &mut control.panels.entry(panel).or_default().commands;
            commands.push(PanelCommand::Close);
        };
        let ok = components::button(
            &theme,
            "color-ok",
            i18n::t(cx, "common.ok"),
            Variant::Primary,
        )
        .on_click(move |_, _, cx| {
            preferences::set(Preference::CustomColor(personal(draft)), cx);
            close(cx)
        });
        let cancel = components::button(
            &theme,
            "color-cancel",
            i18n::t(cx, "common.cancel"),
            Variant::Default,
        )
        .secondary(&theme)
        .on_click(move |_, _, cx| close(cx));
        components::dialog_panel(&theme)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(spacing::XL))
            .p(px(spacing::XL))
            // 見出しは左揃え、ボタンは横1列でキャンセルを左・OK を右に配置（`components::dialog` と同様）。
            .child(
                div()
                    .self_start()
                    .text_size(px(font_size::LG))
                    .font_weight(FontWeight::BOLD)
                    .child(i18n::t(cx, "color.custom")),
            )
            .child(components::theme_preview(&scheme.with(draft)))
            .child(sliders)
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(spacing::SM))
                    .children([cancel.flex_1(), ok.flex_1()]),
            )
    }
}

/// テキストサンプルを配置するコンテナの高さ（px）。最大サイズのテキストでもサンプルが収まり、サイズ変更時に下の項目が動かない。
pub const SAMPLE_HEIGHT: f32 = 200.0;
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
        let release = move |_: &mut Window, cx: &mut App| {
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
        cx.default_global::<PanelControl>().spawns.push(dialog);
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

/// 明るさの調整ダイアログのサイズ（px。1px = 1mm）。縦に見出し・サンプル・説明・項目1行・ボタン2個（横1列）を配置する。
pub const BRIGHTNESS_DIALOG_PX: (u32, u32) = (480, 556);
/// 明るさのダイアログのスライダーの長さ（px）。ダイアログの幅に行が収まるよう、設定画面（[`ROW_SLIDER`]）より短くする。
const BRIGHTNESS_SLIDER: f32 = 180.0;
/// 明るさのサンプルの高さ（px）。
const BRIGHTNESS_SAMPLE_HEIGHT: f32 = 168.0;
/// 明るさのサンプルに並べる猫の色（sRGB の灰色の値）。左から、暗い所でかろうじて見える濃さ、中間、まぶしさを確認する白。
/// サンプルの背景は黒（暗いゲームの場面）で、テーマによらず同じ色にする。ダイアログ自体にも明るさが掛かるので、見え方をそのまま確認できる。
pub const BRIGHTNESS_MARKS: [u8; 3] = [0x22, 0x66, 0xff];
/// 明るさのサンプルの猫の大きさ（px）。
const BRIGHTNESS_MARK: f32 = 72.0;

/// 明るさの調整ダイアログを `from` の子パネルとして開く起動仕様。
fn brightness_dialog(from: PanelId) -> PanelSpec {
    let (w, h) = BRIGHTNESS_DIALOG_PX;
    PanelSpec::child(from, true, move |id, _, cx| BrightnessDialog::new(id, cx))
        .sized(Vec2::new(w as f32 / 1000.0, h as f32 / 1000.0), (w, h))
        // 応答して閉じるダイアログ。ナビゲーションバーは付けない。
        .without_nav_bar()
}

/// 明るさのサンプル（`brightness-sample`）: 黒い背景（暗いゲームの場面）に、[`BRIGHTNESS_MARKS`] の濃さの猫を左から暗い順に並べる。
fn brightness_sample() -> Div {
    let mark = |gray: u8| {
        let gray = u32::from(gray);
        design::icon(&icons::CAT)
            .weight(Weight::Fill)
            .size(px(BRIGHTNESS_MARK))
            .color(rgba(gray << 24 | gray << 16 | gray << 8 | 0xff))
    };
    div()
        .debug_selector(|| "brightness-sample".into())
        .flex_none()
        .w_full()
        .h(px(BRIGHTNESS_SAMPLE_HEIGHT))
        .rounded(px(radius::LG))
        .bg(rgba(0x000000ff))
        .flex()
        .items_center()
        .justify_around()
        .children(BRIGHTNESS_MARKS.map(mark))
}

/// 明るさの調整ダイアログ（[`accessibility`] の `setting-brightness` から開く子パネル）。ゲームの明るさの調整と同じく、サンプルの猫の
/// 見え方を確認しながらスライダー（`brightness-slider`）で UI の明るさを合わせる。動かした時点で全パネルに試しに掛け
/// （[`Setting::BrightnessPreview`]。ダイアログ自体にも掛かるので、サンプルの見え方をそのまま確認できる）、`brightness-ok` で確定して
/// 保存する（[`Setting::Brightness`]）。`brightness-cancel` か外側のクリックで閉じると、開いたときの値に戻す。設定ファイルには
/// 確定した値しか書かないので、ダイアログを開いたまま終了しても次の起動では保存済みの値に戻る。
pub struct BrightnessDialog {
    panel: PanelId,
    /// 編集中の明るさ。
    pub brightness: f32,
    /// 確定したか（閉じたときに元に戻さない）。
    committed: bool,
}

impl BrightnessDialog {
    /// 今の設定から編集を始める。閉じたときに確定していなければ、開いたときの値に戻す（外側のクリックでも閉じるため、
    /// ボタンではなくビューの解放で戻す）。
    pub fn new(panel: PanelId, cx: &mut Context<Self>) -> Self {
        let now = settings(cx);
        let brightness = now.brightness;
        cx.on_release(move |dialog: &mut Self, cx| {
            if !dialog.committed && dialog.brightness != brightness {
                crate::set(Setting::BrightnessPreview(brightness), cx);
            }
        })
        .detach();
        Self {
            panel,
            brightness,
            committed: false,
        }
    }
}

impl Render for BrightnessDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let (panel, brightness) = (self.panel, self.brightness);
        let this = cx.entity();
        let slide = this.clone();
        let slider = components::slider_item(
            &theme,
            "brightness",
            &icons::SUN,
            i18n::t(cx, "accessibility.brightness"),
            percent(brightness),
            components::slider(
                &theme,
                "brightness-slider",
                BRIGHTNESS_RANGE.position(brightness),
                move |at, _, cx| {
                    let to = BRIGHTNESS_RANGE.at(at);
                    slide.update(cx, |dialog, cx| {
                        if !BRIGHTNESS_RANGE.same(dialog.brightness, to) {
                            dialog.brightness = to;
                            crate::set(Setting::BrightnessPreview(to), cx);
                            cx.notify();
                        }
                    })
                },
            )
            .length(BRIGHTNESS_SLIDER),
        );
        let close = move |cx: &mut App| {
            let control = cx.default_global::<PanelControl>();
            let commands = &mut control.panels.entry(panel).or_default().commands;
            commands.push(PanelCommand::Close);
        };
        let ok = components::button(
            &theme,
            "brightness-ok",
            i18n::t(cx, "common.ok"),
            Variant::Primary,
        )
        .on_click(move |_, _, cx| {
            let to = this.update(cx, |dialog, _| {
                dialog.committed = true;
                dialog.brightness
            });
            crate::set(Setting::Brightness(to), cx);
            close(cx)
        });
        let cancel = components::button(
            &theme,
            "brightness-cancel",
            i18n::t(cx, "common.cancel"),
            Variant::Default,
        )
        .secondary(&theme)
        .on_click(move |_, _, cx| close(cx));
        components::dialog_panel(&theme)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(spacing::XL))
            .p(px(spacing::XL))
            // 見出しは左揃え、ボタンは横1列でキャンセルを左・OK を右に配置（カラー作成ダイアログと同様）。
            .child(
                div()
                    .self_start()
                    .text_size(px(font_size::LG))
                    .font_weight(FontWeight::BOLD)
                    .child(i18n::t(cx, "accessibility.brightness_title")),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(spacing::MD))
                    .child(brightness_sample())
                    .child(
                        div()
                            .text_size(px(font_size::SM))
                            .text_color(rgba(theme.neutral_text_low))
                            .child(i18n::t(cx, "accessibility.brightness_hint")),
                    ),
            )
            .child(components::list(&theme, [slider]).w_full())
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(spacing::SM))
                    .children([cancel.flex_1(), ok.flex_1()]),
            )
    }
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
        let designs = self.designs(plugins);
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
    let designs = state.designs(&plugins);
    let shown = state.shown(used, &plugins);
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
