//! 設定の子ダイアログ（カラー作成と明るさの調整）。

use design::components::{self, Variant};
use design::{Accent, Scheme, Theme, Weight, font_size, icons, radius, spacing};
use gpui::{App, Context, Div, FontWeight, Render, Window, div, prelude::*, px, rgba};
use kernel::config::BRIGHTNESS_RANGE;
use kernel::{PanelCommand, PanelId, Setting};
use preferences::Preference;

use super::{percent, personal, settings};
use crate::PanelSpec;

/// ダイアログの外枠（中央揃えの縦並び）。
fn dialog_shell(theme: &Theme) -> Div {
    components::dialog_panel(theme)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(spacing::XL))
        .p(px(spacing::XL))
}

/// 左揃えの見出し。
fn dialog_title(key: &str, cx: &App) -> Div {
    div()
        .self_start()
        .text_size(px(font_size::LG))
        .font_weight(FontWeight::BOLD)
        .child(i18n::t(cx, key))
}

// ボタンは横1列でキャンセルを左・OK を右に配置。
fn dialog_buttons(cancel: components::Button, ok: components::Button) -> Div {
    div()
        .w_full()
        .flex()
        .gap(px(spacing::SM))
        .children([cancel.flex_1(), ok.flex_1()])
}

/// カラー作成ダイアログのサイズ（px。1px = 1mm）。縦に見出し・プレビュー・スライダー3本・ボタン2個（横1列）を配置する。
pub const COLOR_DIALOG_PX: (u32, u32) = (480, 674);

/// カラー作成ダイアログを `from` の子パネルとして開く起動仕様。`accent` を初期値として編集を開始する。
pub(super) fn color_dialog(from: PanelId, accent: Accent) -> PanelSpec {
    crate::dialog::child_spec(from, COLOR_DIALOG_PX, move |id, _, _| {
        ColorDialog::new(id, accent)
    })
}

/// カスタムパーソナルカラー作成ダイアログ（[`crate::prefs::personal_colors`] の `accent-custom` から開く子パネル）。スライダーで作成した色を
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
        let close = move |cx: &mut App| crate::command(panel, PanelCommand::Close, cx);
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
        dialog_shell(&theme)
            .child(dialog_title("color.custom", cx))
            .child(components::theme_preview(&scheme.with(draft)))
            .child(sliders)
            .child(dialog_buttons(cancel, ok))
    }
}

/// 明るさの調整ダイアログのサイズ（px。1px = 1mm）。縦に見出し・サンプル・説明・項目1行・ボタン2個（横1列）を配置する。
pub const BRIGHTNESS_DIALOG_PX: (u32, u32) = (480, 556);
/// 明るさのダイアログのスライダーの長さ（px）。ダイアログの幅に行が収まるよう、設定画面（[`super::ROW_SLIDER`]）より短くする。
const BRIGHTNESS_SLIDER: f32 = 180.0;
/// 明るさのサンプルの高さ（px）。
const BRIGHTNESS_SAMPLE_HEIGHT: f32 = 168.0;
/// 明るさのサンプルに並べる猫の色（sRGB の灰色の値）。左から、暗い所でかろうじて見える濃さ、中間、まぶしさを確認する白。
/// サンプルの背景は黒（暗いゲームの場面）で、テーマによらず同じ色にする。ダイアログ自体にも明るさが掛かるので、見え方をそのまま確認できる。
const BRIGHTNESS_MARKS: [u8; 3] = [0x22, 0x66, 0xff];
/// 明るさのサンプルの猫の大きさ（px）。
const BRIGHTNESS_MARK: f32 = 72.0;

/// 明るさの調整ダイアログを `from` の子パネルとして開く起動仕様。
pub(super) fn brightness_dialog(from: PanelId) -> PanelSpec {
    crate::dialog::child_spec(from, BRIGHTNESS_DIALOG_PX, |id, _, cx| {
        BrightnessDialog::new(id, cx)
    })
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

/// 明るさの調整ダイアログ（[`crate::prefs::accessibility`] の `setting-brightness` から開く子パネル）。ゲームの明るさの調整と同じく、サンプルの猫の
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
        let close = move |cx: &mut App| crate::command(panel, PanelCommand::Close, cx);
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
        dialog_shell(&theme)
            .child(dialog_title("accessibility.brightness_title", cx))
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
            .child(dialog_buttons(cancel, ok))
    }
}
