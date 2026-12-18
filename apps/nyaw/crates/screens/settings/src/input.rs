//! 入力（`settings-input`）: 利き手（主操作手）の選択、ダッシュボード表示中のゲーム入力ブロック。
//! ポインタ、キーボード、キーボードの一覧は詳細画面（`pointer.rs` / `keyboard.rs` / `keyboards.rs`）に分離。

use design::Theme;
use design::components;
use gpui::{Context, Div, Window, prelude::*};
use kernel::{DominantHand, Setting};

use crate::{Page, Settings, change};

pub(crate) fn page(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Div> {
    let now = ui::settings(cx);
    let hand = s.select(
        theme,
        window,
        cx,
        "setting-dominant-hand",
        &design::icons::HAND,
        i18n::t(cx, "settings.input.dominant_hand"),
        now.dominant_hand,
        vec![
            (
                "setting-hand-right",
                i18n::t(cx, "settings.input.right"),
                DominantHand::Right,
            ),
            (
                "setting-hand-left",
                i18n::t(cx, "settings.input.left"),
                DominantHand::Left,
            ),
        ],
        Setting::DominantHand,
    );
    let block = components::switch_item(
        theme,
        "setting-block-input",
        &design::icons::PROHIBIT,
        i18n::t(cx, "settings.input.block_input"),
        now.block_input,
    )
    .on_click(change(Setting::BlockInput(!now.block_input)));
    vec![
        components::list(theme, [hand, block]),
        s.page_rows(theme, [Page::Pointer, Page::Keyboard, Page::Keyboards], cx),
    ]
}
