//! 手首の時計に並ぶ画面の登録先。文字盤の隣に出す画面を、機能を持つ側が登録し（[`register_wrist_screen`]）、時計が
//! 登録順に並べて、左右のスワイプで切り替える。

use gpui::{AnyElement, App, Global, Window};

/// 手首の時計に出す画面。
#[derive(Clone, Copy)]
pub struct WristScreen {
    /// 画面の識別子。同じ識別子で登録し直すと置き換わる。
    pub id: &'static str,
    /// 今、並べるか（再生中のメディアが無い間は並べない、など）。
    pub shown: fn(&App) -> bool,
    /// 直径（px）の円に収まるコンテンツを描画する。はみ出した分は時計が円にクリッピングするが、背景に色や画像を敷く
    /// ときは、切り替えの途中で四角い端が見えないよう、自分でも円にする。背景は黒。左右の動きは切り替えに使うので、
    /// 横へ動かす部品は置かない。
    pub draw: fn(f32, &mut Window, &mut App) -> AnyElement,
}

#[derive(Default)]
struct WristScreens(Vec<WristScreen>);

impl Global for WristScreens {}

/// 手首の時計に画面を足す。
pub fn register_wrist_screen(screen: WristScreen, cx: &mut App) {
    let screens = &mut cx.default_global::<WristScreens>().0;
    match screens.iter_mut().find(|s| s.id == screen.id) {
        Some(old) => *old = screen,
        None => screens.push(screen),
    }
}

/// 今並べる画面（登録順）。
pub fn wrist_screens(cx: &App) -> Vec<WristScreen> {
    let Some(screens) = cx.try_global::<WristScreens>() else {
        return Vec::new();
    };
    (screens.0.iter().copied())
        .filter(|s| (s.shown)(cx))
        .collect()
}
