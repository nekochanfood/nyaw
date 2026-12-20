//! キーボードの外観（入力 → キーボード（`settings-keyboard`）から開く `settings-keyboard-looks`）: 上部にプレビュー（入力操作可能・打鍵音あり、テキスト出力なし）、
//! 下部に種類・サイズ・キー間隔・Enter の右側の幅（Enter が 6 角形の配列のときのみ表示）・打鍵音・音量（打鍵音有効時のみ表示）。

use design::{Theme, components, spacing};
use gpui::{App, Context, Div, Window, div, prelude::*, px, rgba};
use kernel::SCALE_STEP;
use kernel::subsystems::keyboard::KeyboardType;
use preferences::{
    ENTER_STRETCH_MAX, ENTER_STRETCH_STEP, KEY_GAP_MAX, KEY_GAP_MIN, KEYBOARD_SCALE_MAX,
    KEYBOARD_SCALE_MIN, Preference,
};

use crate::{ROW_SLIDER_PX, Settings, change};
use std::{cell::Cell, rc::Rc};

/// ほかのアプリの入力欄でも変換できるように、OS 側の部品を PC に登録するスイッチ。登録が要る環境（Windows）だけで出す。管理者の
/// 許可が下りて登録が済むまで、表示は変わらない。
pub(crate) fn desktop_switch(theme: &Theme, cx: &App) -> Option<Div> {
    let on = ui::keyboard::desktop_registered(cx)?;
    let switch = components::switch_item(
        theme,
        "setting-desktop-ime",
        &design::icons::APP_WINDOW,
        i18n::t(cx, "settings.keyboard.desktop_ime"),
        on,
    )
    .on_click(move |_, _, cx| ui::keyboard::register_desktop(!on, cx));
    let note = div()
        .px(px(spacing::LG))
        .pb(px(spacing::MD))
        .text_color(rgba(theme.neutral_text_low))
        .child(i18n::t(cx, "settings.keyboard.desktop_ime_note"));
    Some(components::list(theme, [switch]).child(note))
}

pub(crate) fn page(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Div> {
    let now = preferences::get(cx);
    let keys = s
        .keyboard_preview
        .get_or_init(|| ui::prefs::new_keyboard_preview(s.panel, cx));
    let preview = ui::prefs::keyboard_preview(keys, cx);
    let kind = s.select(
        theme,
        window,
        cx,
        "setting-keyboard",
        &design::icons::KEYBOARD,
        i18n::t(cx, "settings.keyboard.layout"),
        now.keyboard,
        [
            ("setting-keyboard-full", "keyboard.full", KeyboardType::Full),
            (
                "setting-keyboard-tkl",
                "keyboard.tkl",
                KeyboardType::Tenkeyless,
            ),
            (
                "setting-keyboard-compact",
                "keyboard.compact",
                KeyboardType::Compact,
            ),
        ]
        .map(|(id, key, k)| (id, i18n::t(cx, key), k))
        .to_vec(),
        Preference::Keyboard,
    );
    // 倍率スライダー。`SCALE_STEP` にスナップし、ステップ境界を越えた場合のみ設定を更新する。
    let scale_item = |id: &'static str,
                      slider_id: &'static str,
                      glyph: &'static design::Icon,
                      key: &str,
                      (min, max, now): (f32, f32, f32),
                      set: fn(f32) -> Preference| {
        components::slider_item(
            theme,
            id,
            glyph,
            i18n::t(cx, key),
            format!("{:.0}%", now * 100.0),
            components::slider(
                theme,
                slider_id,
                (now - min) / (max - min),
                move |at, _, cx| {
                    let to = kernel::config::clamp_scale(min + at * (max - min), min, max);
                    if (to - now).abs() > SCALE_STEP / 2.0 {
                        preferences::set(set(to), cx)
                    }
                },
            )
            .length(ROW_SLIDER_PX),
        )
    };
    // サイズは VR 上のキーボードに反映される（プレビューは実寸ではないため変化なし）。間隔はプレビューに即時反映。
    let size = scale_item(
        "setting-keyboard-size",
        "setting-keyboard-size-slider",
        &design::icons::ARROWS_OUT,
        "settings.keyboard.size",
        (KEYBOARD_SCALE_MIN, KEYBOARD_SCALE_MAX, now.keyboard_scale),
        Preference::KeyboardScale,
    );
    let gap = scale_item(
        "setting-key-gap",
        "setting-key-gap-slider",
        &design::icons::SQUARES_FOUR,
        "settings.keyboard.key_gap",
        (KEY_GAP_MIN, KEY_GAP_MAX, now.key_gap),
        Preference::KeyGap,
    );
    // Enter の右側の幅は、Enter が 6 角形（ISO / JIS）の配列のときだけ効くので、そのときだけ出す。最小（+0u）が標準の幅で、
    // 0.25u 刻み（`preferences` 側も同じ刻みで丸める）。伸ばすと右端のキーも伸び、プレビューに即時反映する。
    let stepped = keys.read(cx).stepped_enter();
    let stretch = now.enter_stretch;
    // 同じ描画のあいだに届く変更（両手で同じつまみを動かすなど）は、まとめて設定に反映される。描画時の値ではなく直前に
    // キューへ入れた値と比べ、元の値へ戻す変更も捨てない。
    let queued = Rc::new(Cell::new(stretch));
    let stretch = components::slider_item(
        theme,
        "setting-enter-stretch",
        &design::icons::KEY_RETURN,
        i18n::t(cx, "settings.keyboard.enter_stretch"),
        format!("+{stretch}u"),
        components::slider(
            theme,
            "setting-enter-stretch-slider",
            stretch / ENTER_STRETCH_MAX,
            move |at, _, cx| {
                let step = ENTER_STRETCH_STEP;
                let to = (at * ENTER_STRETCH_MAX / step).round() * step;
                if moved_a_step(&queued, to, step) {
                    preferences::set(Preference::EnterStretch(to), cx)
                }
            },
        )
        .length(ROW_SLIDER_PX),
    );
    let sound = components::switch_item(
        theme,
        "setting-key-sound",
        &design::icons::WAVEFORM,
        i18n::t(cx, "settings.keyboard.key_sound"),
        now.key_sound,
    )
    .on_click(change(Preference::KeySound(!now.key_sound)));
    // 音量は 10% 刻み（`preferences` 側も同一ステップで丸める）。ステップ境界を越えた場合のみ設定を更新する。
    let (volume, step) = (now.key_sound_volume, SCALE_STEP);
    let slider = components::slider(
        theme,
        "setting-key-volume-slider",
        volume,
        move |at, _, cx| {
            let to = (at / step).round() * step;
            if (to - volume).abs() > step / 2.0 {
                preferences::set(Preference::KeySoundVolume(to), cx)
            }
        },
    );
    let volume = components::slider_item(
        theme,
        "setting-key-volume",
        &design::icons::SPEAKER_HIGH,
        i18n::t(cx, "settings.keyboard.key_sound_volume"),
        format!("{:.0}%", volume * 100.0),
        slider.length(ROW_SLIDER_PX),
    );
    let rows = [kind, size, gap]
        .into_iter()
        .chain(stepped.then_some(stretch))
        .chain([sound])
        .chain(now.key_sound.then_some(volume));
    vec![preview, components::list(theme, rows)]
}

/// 丸めた値 `to` が、直前にキューへ入れた値 `queued` から 1 刻み（`step`）以上離れていれば、`queued` を `to` にして `true`。
fn moved_a_step(queued: &Cell<f32>, to: f32, step: f32) -> bool {
    let moved = (to - queued.get()).abs() > step / 2.0;
    if moved {
        queued.set(to);
    }
    moved
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, px};

    use super::{Cell, moved_a_step};
    use crate::{Category, PX, Page, Settings};

    /// 同じ描画のあいだに 0 → 0.25 → 0 と動かしても、最後の 0 を捨てない。
    #[test]
    fn a_return_to_the_starting_value_in_the_same_batch_is_queued() {
        let queued = Cell::new(0.0);
        assert!(moved_a_step(&queued, 0.25, 0.25));
        assert!(!moved_a_step(&queued, 0.25, 0.25));
        assert!(moved_a_step(&queued, 0.0, 0.25));
        assert_eq!(queued.get(), 0.0);
    }

    /// キーボードプレビューは、本番同一レイアウト（影余白内）の設定画面でも狭い画面でも全種類において
    /// 下部行の幅とプレビュー領域に収まり、背景がキー領域を四方から囲む。幅または高さの一方は最大まで使用する。
    #[gpui::test]
    fn keyboard_preview_fits_the_settings_screen_for_every_type(cx: &mut TestAppContext) {
        cx.update(ui::install);
        use gpui::AppContext;
        use kernel::subsystems::keyboard::{Database, KeyboardType, Layout};
        let keyboard = Database::bundled().unwrap();
        let keyboard = keyboard.keyboard(&Layout::new("us", "")).unwrap();
        let (_, cx) = cx.add_window_view(|_, cx| {
            let keys = ui::prefs::keyboard_preview_of(0, keyboard, cx);
            let settings = Settings {
                category: Category::Input,
                pages: vec![Page::Keyboard, Page::KeyboardLooks],
                ..Settings::new(0)
            };
            assert!(settings.keyboard_preview.set(keys).is_ok());
            ui::PanelRoot::new(cx.new(|_| settings).into())
        });
        for width in [PX.0, 800] {
            cx.simulate_resize(gpui::size(px(width as f32), px(PX.1 as f32)));
            for kind in KeyboardType::ALL {
                cx.update(|window, cx| {
                    cx.default_global::<preferences::State>().current.keyboard = kind;
                    window.refresh();
                });
                cx.run_until_parked();
                let [row, place, card, keys] = [
                    "setting-keyboard",
                    "keyboard-preview",
                    "keyboard-preview-card",
                    "virtual-keyboard",
                ]
                .map(|s| cx.debug_bounds(s).unwrap_or_else(|| panic!("{s}")));
                let slack = px(0.01);
                let at = format!("{width}px {kind:?}: {card:?} in {place:?}, rows {row:?}");
                assert!(
                    card.left() >= row.left() - slack && card.right() <= row.right() + slack,
                    "{at}"
                );
                assert!(
                    card.top() >= place.top() - slack && card.bottom() <= place.bottom() + slack,
                    "{at}"
                );
                let free =
                    (row.size.width - card.size.width).min(place.size.height - card.size.height);
                assert!(free < px(1.0), "{at}");
                // 背景余白は四方均一。キーはアスペクト比を維持し、実寸（1u = 64px）より縮小される（配置はピクセルに丸められる）。
                let pad = keys.left() - card.left();
                assert!(pad > px(1.0), "{at}");
                for other in [
                    keys.top() - card.top(),
                    card.right() - keys.right(),
                    card.bottom() - keys.bottom(),
                ] {
                    assert!((other - pad).abs() < px(1.0), "{at}: {keys:?}");
                }
                let unit = f32::from(keys.size.width) / kind.width();
                assert!(unit < 64.0, "{at}");
                assert!(
                    (f32::from(keys.size.height) - kind.height() * unit).abs() < 1.0,
                    "{at}: {keys:?}"
                );
                // 押せない閉じるボタンも、召喚したキーボードと同じく F キーの段の、地球儀のキーの右（1u）にある。
                let close = cx
                    .debug_bounds("keyboard-preview-close")
                    .expect("keyboard-preview-close");
                let near = |a: gpui::Pixels, b: gpui::Pixels| (a - b).abs() < px(unit * 0.2);
                assert!(
                    near(close.left(), keys.left() + px(14. * unit)),
                    "{at}: {close:?}"
                );
                assert!(near(close.top(), keys.top()), "{at}: {close:?}");
                assert!(near(close.size.width, px(unit)), "{at}: {close:?}");
            }
        }
    }

    /// Enter の右側の幅の行は、プレビューの配列の Enter が 6 角形（JIS）のときだけ出る。いちばん伸ばすと、プレビューは
    /// 伸ばした幅で、行の幅に収まる。
    #[gpui::test]
    fn the_enter_stretch_row_shows_only_for_a_stepped_enter(cx: &mut TestAppContext) {
        cx.update(ui::install);
        use gpui::AppContext;
        use kernel::subsystems::keyboard::{Database, KeyboardType, Layout};
        let db = Database::bundled().unwrap();
        for layout in ["us", "jp"] {
            let keyboard = db.keyboard(&Layout::new(layout, "")).unwrap();
            let (_, cx) = cx.add_window_view(|_, cx| {
                let keys = ui::prefs::keyboard_preview_of(0, keyboard, cx);
                let settings = Settings {
                    category: Category::Input,
                    pages: vec![Page::Keyboard, Page::KeyboardLooks],
                    ..Settings::new(0)
                };
                assert!(settings.keyboard_preview.set(keys).is_ok());
                ui::PanelRoot::new(cx.new(|_| settings).into())
            });
            cx.simulate_resize(gpui::size(px(PX.0 as f32), px(PX.1 as f32)));
            cx.update(|window, cx| {
                let current = &mut cx.default_global::<preferences::State>().current;
                (current.keyboard, current.enter_stretch) =
                    (KeyboardType::Compact, preferences::ENTER_STRETCH_MAX);
                window.refresh();
            });
            cx.run_until_parked();
            assert_eq!(
                cx.debug_bounds("setting-enter-stretch").is_some(),
                layout == "jp",
                "{layout}"
            );
            let [row, card, keys, enter] = [
                "setting-keyboard",
                "keyboard-preview-card",
                "virtual-keyboard",
                "key-RTRN",
            ]
            .map(|s| cx.debug_bounds(s).unwrap_or_else(|| panic!("{s}")));
            assert!(card.left() >= row.left() && card.right() <= row.right());
            let unit = f32::from(keys.size.height) / KeyboardType::Compact.height();
            let wide = if layout == "jp" { 16. } else { 15. };
            assert!(
                (f32::from(keys.size.width) / unit - wide).abs() < 0.05,
                "{layout}: {keys:?}"
            );
            assert!(enter.right() <= keys.right(), "{layout}");
        }
    }
}
