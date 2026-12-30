//! 子ダイアログの起動仕様とパネルの起動要求の共通処理。

use gpui::{App, Context, Render, Window};
use kernel::{PanelId, Vec2};
use panels::{PanelControl, PanelSpec};

/// `from` の子パネルとして開く、ナビゲーションバーを付けないダイアログの起動仕様。
pub(crate) fn child_spec<V: Render>(
    from: PanelId,
    size: (u32, u32),
    build: impl FnOnce(PanelId, &mut Window, &mut Context<V>) -> V + 'static,
) -> PanelSpec {
    let (w, h) = size;
    PanelSpec::child(from, true, build)
        .sized(Vec2::new(w as f32 / 1000.0, h as f32 / 1000.0), (w, h))
        // 応答して閉じるダイアログ。ナビゲーションバーは付けない。
        .without_nav_bar()
}

/// パネルの起動を `spawns` に積む。
pub(crate) fn spawn(spec: PanelSpec, cx: &mut App) {
    cx.default_global::<PanelControl>().spawns.push(spec);
}
