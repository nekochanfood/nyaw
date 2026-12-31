//! キーボードの外観（入力 → キーボード（`settings-keyboard`）から開く `settings-keyboard-looks`）: 上部にプレビュー（入力操作可能・打鍵音あり、テキスト出力なし）、
//! 下部に種類・サイズ・キー間隔・Enter の右側の幅（Enter が6角形の配列のときのみ表示）・打鍵音・その種類と音量（打鍵音有効時のみ表示）。

use design::{Theme, components};
use gpui::{App, Context, Div, prelude::*};
use kernel::subsystems::keyboard::KeyboardType;
use preferences::{
    ENTER_STRETCH_RANGE, KEY_GAP_RANGE, KEYBOARD_SCALE_RANGE, KeySoundChoice, Preference,
    VOLUME_RANGE,
};
use ui::prefs::{StepRow, percent};

use crate::{Settings, change};

/// ほかのアプリの入力欄でも nyaw のキーボードを使うかのスイッチ。登録が要る環境（Windows）では、OS 側の部品を PC に登録する。管理者の
/// 許可が下りて登録が済むまで、表示は変わらない。登録の要らない環境（Linux）では、地球儀のキーでの選択と同じ設定を変える。使えない
/// 環境では出さない。
pub(crate) fn desktop_switch(theme: &Theme, cx: &App) -> Option<Div> {
    let registered = ui::keyboard::desktop_registered(cx);
    let on = registered.or_else(|| ui::keyboard::desktop_chosen(cx))?;
    let (set, note): (fn(bool, &mut App), _) = match registered {
        Some(_) => (
            ui::keyboard::register_desktop,
            "settings.keyboard.desktop_ime_note",
        ),
        None => (
            ui::keyboard::choose_desktop,
            "settings.keyboard.desktop_ime_choice_note",
        ),
    };
    let switch = components::switch_item(
        theme,
        "setting-desktop-ime",
        &design::icons::APP_WINDOW,
        i18n::t(cx, "settings.keyboard.desktop_ime"),
        on,
    )
    .on_click(move |_, _, cx| set(!on, cx));
    Some(components::noted(
        theme,
        components::list(theme, [switch]),
        i18n::t(cx, note),
    ))
}

pub(crate) fn page(s: &Settings, theme: &Theme, cx: &mut Context<Settings>) -> Vec<Div> {
    let now = preferences::get(cx);
    let keys = s
        .keyboard_preview
        .get_or_init(|| ui::prefs::new_keyboard_preview(s.panel, cx));
    let preview = ui::prefs::keyboard_preview(keys, cx);
    let kind = s.select(
        theme,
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
    // サイズは VR 上のキーボードに反映される（プレビューは実寸ではないため変化なし）。間隔はプレビューに即時反映。
    let size = StepRow {
        id: "setting-keyboard-size",
        glyph: &design::icons::ARROWS_OUT,
        label: i18n::t(cx, "settings.keyboard.size"),
        range: KEYBOARD_SCALE_RANGE,
        now: now.keyboard_scale,
        show: percent,
    }
    .live(theme, Preference::KeyboardScale);
    let gap = StepRow {
        id: "setting-key-gap",
        glyph: &design::icons::SQUARES_FOUR,
        label: i18n::t(cx, "settings.keyboard.key_gap"),
        range: KEY_GAP_RANGE,
        now: now.key_gap,
        show: percent,
    }
    .live(theme, Preference::KeyGap);
    // Enter の右側の幅は、Enter が6角形（ISO / JIS）の配列のときだけ効くので、そのときだけ出す。最小（+0u）が標準の幅で、
    // 伸ばすと右端のキーも伸び、プレビューに即時反映する。
    let stepped = keys.read(cx).stepped_enter();
    let stretch = StepRow {
        id: "setting-enter-stretch",
        glyph: &design::icons::KEY_RETURN,
        label: i18n::t(cx, "settings.keyboard.enter_stretch"),
        range: ENTER_STRETCH_RANGE,
        now: now.enter_stretch,
        show: |u| format!("+{u}u").into(),
    }
    .live(theme, Preference::EnterStretch);
    let sound = components::switch_item(
        theme,
        "setting-key-sound",
        &design::icons::WAVEFORM,
        i18n::t(cx, "settings.keyboard.key_sound"),
        now.key_sound,
    )
    .on_click(change(Preference::KeySound(!now.key_sound)));
    let sounds = (plugins::key_sounds(cx).into_iter())
        .filter_map(|s| Some((s.title.into(), KeySoundChoice::plugin(&s.name)?)))
        .collect();
    let sound_kind = s.select(
        theme,
        "setting-key-sound-kind",
        &design::icons::MUSIC_NOTE,
        i18n::t(cx, "settings.keyboard.key_sound_kind"),
        now.key_sound_kind,
        crate::plugin_options(
            "setting-key-sound-kind",
            KeySoundChoice::Standard,
            now.key_sound_kind,
            sounds,
            KeySoundChoice::key,
            cx,
        ),
        Preference::KeySoundKind,
    );
    let volume = StepRow {
        id: "setting-key-volume",
        glyph: &design::icons::SPEAKER_HIGH,
        label: i18n::t(cx, "settings.keyboard.key_sound_volume"),
        range: VOLUME_RANGE,
        now: now.key_sound_volume,
        show: percent,
    }
    .live(theme, Preference::KeySoundVolume);
    let rows = [kind, size, gap]
        .into_iter()
        .chain(stepped.then_some(stretch))
        .chain([sound])
        .chain(
            now.key_sound
                .then_some([sound_kind, volume])
                .into_iter()
                .flatten(),
        );
    vec![preview, components::list(theme, rows)]
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, px};

    use crate::{Category, PX, Page, Settings};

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

    /// Enter の右側の幅の行は、プレビューの配列の Enter が6角形（JIS）のときだけ出る。いちばん伸ばすと、プレビューは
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
