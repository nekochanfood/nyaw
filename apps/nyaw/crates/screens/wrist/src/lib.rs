//! Layer 6画面: 常駐パネル「`wrist`」。利き手の反対（既定は左）の手首に手首の時計のようにアタッチする（ダッシュボード表示中のみ
//! グラブして、手から [`REACH`] 以内に再配置・リサイズ可能。リリースすると設定に保存し、次回起動でも同一位置・同一サイズでアタッチする。
//! グラブしたままダッシュボードが非表示になれば元に戻る）。丸い文字盤に日付・時刻を表示する（デザインは設定の `wrist_design`。[`face`]）。
//! 利き手の設定が変更されれば、自動で反対の手首へ再アタッチする。
//! 見ていない間（[`kernel::PanelStatus::gazed`] でも、グラブもポインティングもしていない間）は常時表示（AOD）の暗い文字盤にし、
//! 分が変わるときだけ再描画する。見ると、デザインごとの動きで通常の表示に戻る。
//! プラグインが登録した画面（[`plugins::screens`]）があれば、文字盤の隣に並べ、左右のスワイプで切り替える（端はつながって
//! 回る）。目を離して [`RETURN_AFTER`] たったとき、フォーカスモードに入ったときは、文字盤に戻す。

mod dots;
mod face;
pub use face::{Awake, FACE_PREVIEW, preview, preview_at};

use std::f32::consts::FRAC_1_SQRT_2;
use std::time::Duration;

use chrono::Timelike;
use design::animation::{Motion, Transition};
use design::components;
use design::{Theme, drive, radius, scale};
use gpui::{AnyElement, Context, Div, SharedString, Task, Window, div, prelude::*, px, rgba};
use kernel::vr::{Device, Hand, Pose, Quat, Vec2, Vec3};
use kernel::{PanelCommand, PanelId, Settings};
use preferences::{Preference, Preferences};
use ui::{PanelControl, PanelSpec};

/// `hand` の手首に巻いた手首の時計の相対姿勢（コントローラーの tip の座標系。-Z が前・+Y が天面（親指の側））。
/// 手首の関節（tip から [`kernel::vr::GRIP_FROM_WRIST`] の逆）から腕側へ 3cm・手の甲の側（握った手の外側。左手は -X、
/// 右手は +X）へ [`LIFT`]。文字盤の表は手の甲の外、12時は小指の側を向き、3時は左手なら指先・右手なら肘の側（本物の
/// 腕時計と同じ）。腕を胸の前で横にして手の甲を顔へ向けると正立して読める。骨格だけの手も、アタッチ先の姿勢
/// （`HandSkeleton::grip`）が握ったコントローラーの tip に当たるので、同じ値で手首に来る。
pub fn watch_offset(hand: Hand) -> Pose {
    let side = if hand == Hand::Left { -1.0 } else { 1.0 };
    Pose::new(
        -kernel::vr::GRIP_FROM_WRIST + Vec3::new(side * LIFT, 0.0, 0.03),
        // 左手は (1, 0, -1) 軸の半回転（右手はその鏡写し）: 3時 → -Z、12時 → -Y、表 → -X。
        Quat::from_xyzw(FRAC_1_SQRT_2, 0.0, side * FRAC_1_SQRT_2, 0.0),
    )
}

/// `hand` の手首にアタッチする姿勢: グラブして再配置した姿勢（設定の `wrist_offset`。左手首での値で、右手首にはミラーリング）があれば
/// それ、なければ [`watch_offset`]。
pub fn offset(hand: Hand, preferences: &Preferences) -> Pose {
    preferences
        .wrist_offset
        .map_or_else(|| watch_offset(hand), |o| mirror(o, hand))
}

/// 左手首での姿勢を `hand` の手首での姿勢にする（右手首は X を裏返した鏡写し。[`watch_offset`] の左右と同じ）。
/// 鏡写しは2回で元に戻るので、`hand` の手首での姿勢を左手首での値に直すのにも使う。
fn mirror(pose: Pose, hand: Hand) -> Pose {
    if hand == Hand::Left {
        return pose;
    }
    let (p, q) = (pose.position, pose.orientation);
    Pose::new(
        Vec3::new(-p.x, p.y, p.z),
        Quat::from_xyzw(q.x, -q.y, -q.z, q.w),
    )
}

/// 手首関節から文字盤までの高さ（手の甲側。m）。実物の腕時計なら 3.5cm 程度だが、手の甲側まで回る
/// コントローラー（Index のストラップなど）の描画に文字盤がめり込むため、そこから 2cm 浮かせて 5.5cm。
// ponytail: 機種を問わない目分量。めり込む機種や浮きすぎて見える機種があれば、この値（か機種ごとの値）で合わせる。
const LIFT: f32 = 0.055;

/// ダッシュボード表示中にグラブして再配置可能な範囲（アタッチ先の手のコントローラーから m）。手の甲・前腕・手の周囲に到達する。
pub const REACH: f32 = 0.3;

/// アタッチ先の手をトラッキングできない間（起動直後・novr のエミュレーター）の配置位置。表示時の頭部から見て左下 0.4m
/// （右手首にアタッチする場合は右下）。
pub const IN_VIEW: Pose = Pose::new(Vec3::new(-0.32, -0.2, -0.4), Quat::IDENTITY);

/// 丸い文字盤（直径 0.1m）と、周りの影の余白（[`components::PANEL_MARGIN`]）が収まる正方形。
/// 4px/mm（旧来の 0.12m / 480px と同じ密度）。
const SIZE_M: Vec2 = Vec2::new(0.112, 0.112);
const RES_PX: (u32, u32) = (448, 448);
// 文字盤（カード）の直径は、文字盤の寸法を決めた基準と同じ。
const _: () = assert!(RES_PX.0 as f32 - 2.0 * components::PANEL_MARGIN == face::BASE);

/// 腕時計の配置を使い、指定したビューをパネルに載せる。
pub fn spec_with<V: Render>(
    settings_now: &Settings,
    saved: &Preferences,
    build: impl FnOnce(PanelId, &mut Window, &mut Context<V>) -> V + 'static,
) -> PanelSpec {
    let hand = settings_now.dominant_hand.off_hand();
    let side = if hand == Hand::Left { 1.0 } else { -1.0 };
    let in_view = Pose::new(
        IN_VIEW.position * Vec3::new(side, 1.0, 1.0),
        IN_VIEW.orientation,
    );
    PanelSpec::root(Pose::IDENTITY, build)
        .sized(SIZE_M * saved.wrist_scale, RES_PX)
        .in_view(in_view)
        .attached(Device::Controller(hand), offset(hand, saved))
        .locked()
        .reach(REACH)
        .without_grab_face_hmd()
        .without_nav_bar()
        // 小さく高精細なパネルなので、LOD の距離（密度で換算）は実際の4倍になり、腕の長さの 0.5m でも解像度が下がる
        // （`kernel.lod_quality` が Mid のとき）。手首の時計はいつも読めるよう、距離で解像度を下げない。
        .full_detail()
}

/// 時計だけを表示するパネル。
pub fn spec(settings_now: &Settings, saved: &Preferences) -> PanelSpec {
    spec_with(settings_now, saved, |panel, _, cx| Wrist::new(panel, cx))
}

pub struct Wrist {
    /// このパネル。
    panel: PanelId,
    /// 付いている手首（利き手の反対。設定が変われば自分で付け替える）。
    hand: Hand,
    /// 前回見たときにグラブされていたか（離した瞬間に配置位置を保持する）。
    grabbed: bool,
    /// 前回見たときに、設定の姿勢か大きさが既定と違っていたか（既定に戻ったら付け直す）。
    moved: bool,
    /// 通常の表示へどこまで移ったか（0が AOD、1が通常。[`face::Awake::at`]）。
    awake: Transition,
    /// 今の移り変わりを、通常の表示から始めたか（[`face::Awake::leaving`]）。
    leaving: bool,
    /// 最後に描いた時刻。AOD へ戻る間は、この時刻のまま描く。
    drawn: chrono::DateTime<chrono::Local>,
    /// 最後に時刻で再描画した時の、0時からの分。AOD では、これが変わるまで再描画しない。
    minute: u32,
    /// 出している画面（[`plugins::screens`] の名前）。文字盤なら `None`。
    screen: Option<SharedString>,
    /// 文字盤のほかの画面を出したまま目を離してから、AOD へ移すまでのタイマー（見直したら捨てる）。
    leave: Option<Task<()>>,
    /// ページの点。
    dots: dots::Dots,
}

/// 文字盤のほかの画面を出しているとき、目を離してから AOD（文字盤）へ移り始めるまでの猶予。
const RETURN_AFTER: Duration = Duration::from_secs(5);

/// 見たときに通常の表示へ移る動きと、目を離したときに AOD へ戻る動き。戻るほうはゆっくり消える。
const WAKE: Motion = Motion::Morph;
const SLEEP: Motion = Motion::Fade;

impl Wrist {
    pub fn new(panel: PanelId, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this
                    .update(cx, |wrist, cx| {
                        if wrist.tick(i18n::now()) {
                            ui::notify(panel, cx);
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        cx.observe_global::<PanelControl>(Self::follow_dominant_hand)
            .detach();
        cx.observe_global::<PanelControl>(Self::remember_placement)
            .detach();
        cx.observe_global::<PanelControl>(Self::follow_reset)
            .detach();
        cx.observe_global::<PanelControl>(Self::follow_gaze)
            .detach();
        cx.observe_global::<ui::FocusMode>(|w, cx| {
            if ui::focus_mode(cx) {
                w.show(None, cx);
            }
        })
        .detach();
        cx.set_global(FACE_PREVIEW);
        // 選んだプラグインの文字盤のプラグインが止まったり戻ったりしたら、AOD の間でも分を待たずに再描画する。描いている最中にも
        // 呼ばれるので、描画し終えてから要求する。
        let this = cx.weak_entity();
        plugins::on_faces_changed(cx, move |cx| {
            let this = this.clone();
            cx.defer(move |cx| {
                let _ = this.update(cx, |w, cx| ui::notify(w.panel, cx));
            });
        });
        // 出している画面は、そのプラグインの状態が変わりうるたびに再描画する（文字盤は毎秒描くので、対象にしない）。
        let this = cx.weak_entity();
        plugins::on_screen_changed(cx, move |key, cx| {
            let (this, key) = (this.clone(), key.to_string());
            cx.defer(move |cx| {
                let _ = this.update(cx, |w, cx| {
                    let shown = w.screen.as_ref().and_then(|s| s.rsplit_once('/'));
                    if shown.is_some_and(|(plugin, _)| plugin == key) {
                        ui::notify(w.panel, cx);
                    }
                });
            });
        });
        Self {
            panel,
            hand: off_hand(cx),
            grabbed: false,
            moved: moved(cx),
            awake: Transition::rest(0.0),
            leaving: false,
            drawn: i18n::now(),
            minute: u32::MAX,
            screen: None,
            leave: None,
            dots: Default::default(),
        }
    }

    /// 操作で選んだ画面に切り替える。フォーカスモードに入って中断した操作では切り替えない。
    fn pick(&mut self, screen: Option<SharedString>, cx: &mut Context<Self>) {
        if !ui::focus_mode(cx) {
            self.show(screen, cx);
        }
    }

    /// 画面 `screen`（`None` は文字盤）に切り替える。
    fn show(&mut self, screen: Option<SharedString>, cx: &mut Context<Self>) {
        if self.screen != screen {
            self.screen = screen;
            ui::notify(self.panel, cx);
        }
    }

    /// 毎秒の時刻の更新。再描画するなら `true`: 通常の表示（と移っている途中）は毎秒、AOD は分が変わったときだけ。
    fn tick(&mut self, now: chrono::DateTime<chrono::Local>) -> bool {
        let minute = now.hour() * 60 + now.minute();
        let changed = std::mem::replace(&mut self.minute, minute) != minute;
        changed || self.awake.at(drive::now()) != (0.0, false)
    }

    /// 見ている（掴んでいる・指している）間は通常の表示へ、目を離したら AOD へ移す。文字盤のほかの画面を出していれば、
    /// [`RETURN_AFTER`] の間はそのまま残す。
    /// フレームループが状態を書き戻すたびに呼ばれるので、変わっていなければ何もしない。
    fn follow_gaze(&mut self, cx: &mut Context<Self>) {
        let Some(state) = cx.global::<PanelControl>().panels.get(&self.panel) else {
            return;
        };
        let status = &state.status;
        let looking = status.gazed || status.grabbed || status.pointed;
        if looking || self.screen.is_none() {
            self.leave = None;
            self.light(looking, cx);
        } else if self.leave.is_none() {
            self.leave = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RETURN_AFTER).await;
                let _ = this.update(cx, |w, cx| w.light(false, cx));
            }));
        }
    }

    /// 通常の表示（`looking`）か AOD へ移す。もう向かっていれば何もしない。
    fn light(&mut self, looking: bool, cx: &mut Context<Self>) {
        let to = if looking { 1.0 } else { 0.0 };
        if self.awake.target() == to {
            return;
        }
        let motion = if looking { WAKE } else { SLEEP };
        // 途中で引き返すときは向きを変えない（来た動きをそのまま戻る）。
        if !self.awake.at(drive::now()).1 {
            self.leaving = !looking;
        }
        self.awake.go(to, motion, drive::now(), drive::animated(cx));
        ui::notify(self.panel, cx);
    }

    /// 掴んで離したら、置き直した姿勢（左手首での値に直して）と大きさを設定に書き戻す（次の起動も同じ所・同じ大きさに付く）。
    /// フレームループが状態を書き戻すたびに呼ばれるので、離した瞬間のほかは何もしない（書き込むと自分がまた呼ばれる）。
    fn remember_placement(&mut self, cx: &mut Context<Self>) {
        let Some(state) = cx.global::<PanelControl>().panels.get(&self.panel) else {
            return;
        };
        let (grabbed, offset, size) = (state.status.grabbed, state.offset, state.size);
        let released = self.grabbed && !grabbed;
        self.grabbed = grabbed;
        if !released {
            return;
        }
        if let Some(offset) = offset {
            let offset = Some(mirror(offset, self.hand));
            preferences::set(Preference::WristOffset(offset), cx);
        }
        preferences::set(Preference::WristScale(size.x / SIZE_M.x), cx);
    }

    /// 設定の姿勢と大きさが既定に戻ったら（設定画面のリセット）、既定の位置と大きさで付け直す。
    fn follow_reset(&mut self, cx: &mut Context<Self>) {
        let moved = moved(cx);
        if !std::mem::replace(&mut self.moved, moved) || moved {
            return;
        }
        let attach = PanelCommand::Attach(Device::Controller(self.hand), watch_offset(self.hand));
        ui::command(self.panel, attach, cx);
        ui::command(self.panel, PanelCommand::FitHeight(SIZE_M.y), cx);
    }

    /// 利き手の設定が変わったら、反対の手首へ付け替える（変わっていなければ何もしない。書き込むと自分がまた呼ばれる）。
    fn follow_dominant_hand(&mut self, cx: &mut Context<Self>) {
        let hand = off_hand(cx);
        if hand == self.hand {
            return;
        }
        self.hand = hand;
        let attach = PanelCommand::Attach(
            Device::Controller(hand),
            offset(hand, &preferences::get(cx)),
        );
        ui::command(self.panel, attach, cx);
    }
}

/// 設定の姿勢か大きさが、既定と違うか。
fn moved(cx: &gpui::App) -> bool {
    let saved = preferences::get(cx);
    (saved.wrist_offset, saved.wrist_scale) != (None, 1.0)
}

/// 今の設定で wrist を付ける手（利き手の反対）。
fn off_hand(cx: &gpui::App) -> Hand {
    ui::settings(cx).dominant_hand.off_hand()
}

impl Render for Wrist {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (awake, moving) = self.awake.at(drive::now());
        // AOD へ戻る間は時刻を止める。途中で秒が進むと、縮んでいくリングや秒針が一瞬先へ動く。移り終えたら、今の時刻で再描画する。
        if !moving || self.awake.target() != 0.0 {
            self.drawn = i18n::now();
        }
        let now = self.drawn;
        if moving {
            drive::keep_drawing(window, cx);
        }
        let screens = plugins::screens(cx);
        // AOD になったら文字盤に戻す。出していた画面が並ばなくなったときも戻す。
        let asleep = awake == 0.0 && !moving;
        let place = (self.screen.as_ref()).and_then(|name| screens.iter().position(|s| s == name));
        if asleep || place.is_none() {
            self.screen = None;
        }
        let selected = if self.screen.is_some() {
            place.map_or(0, |i| i + 1)
        } else {
            0
        };
        let theme = face::theme(&Theme::current(cx));
        let design = preferences::get(cx).wrist_design;
        let awake = face::Awake {
            at: awake,
            leaving: self.leaving,
        };
        // AOD では並べない（次に見たとき、動きを付けずに文字盤から始まる）。
        let content = if asleep || screens.is_empty() {
            face::draw(design, &theme, now, face::BASE, awake, cx)
        } else {
            let count = screens.len() + 1;
            let wrist = cx.weak_entity();
            let slid = wrist.clone();
            let ids: Vec<_> = std::iter::once(None)
                .chain(screens.iter().cloned().map(Some))
                .collect();
            let panel = self.panel;
            let dots = self.page_dots(ids.clone(), selected, awake.at, window, cx);
            let pages = components::carousel(
                "wrist-screens",
                count,
                selected,
                side_by_side(),
                move |i, side, _, cx| match i.checked_sub(1) {
                    None => face::draw(design, &theme, now, side, awake, cx),
                    // 描けなければ（描くときのエラーでプラグインが止まった）、次の描画で一覧から外れる。
                    Some(i) => plugins::screen(&screens[i], panel, side, cx)
                        .unwrap_or_else(|_| gpui::Empty.into_any_element()),
                },
                move |i, _, cx| {
                    let _ = wrist.update(cx, |w, cx| w.pick(ids[i].clone(), cx));
                },
            )
            .on_slide(move |_, cx| {
                let _ = slid.update(cx, |w, cx| w.reveal_dots(cx));
            });
            // 文字盤のほかの画面は、AOD の文字盤を重ねながら消す。
            let cover = (selected != 0 && awake.at < 1.0).then(|| {
                let aod = face::draw(design, &theme, now, face::BASE, 0.0.into(), cx);
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba(scale::BLACK))
                    .opacity(1.0 - awake.at)
                    .opacity_group()
                    .child(aod)
            });
            div()
                .size_full()
                .child(pages)
                .children(cover)
                .child(dots)
                .into_any_element()
        };
        // 手首の時計の文字盤: 丸いカード1枚がパネル全体（背景は敷かない）。内容は選んだデザインと、登録された画面。
        components::card_panel(&theme)
            .rounded(px(radius::FULL))
            // 腕時計の文字盤は正円。全域のスーパーエリプスからは外す。
            .circular_corners()
            .child(round(content))
    }
}

/// 画面を文字盤の幅ずつ離して、横1列に並べる。
fn side_by_side() -> components::Shape {
    const D: f32 = face::BASE;
    components::Shape::new(D, D, 1.0, |d| components::Place {
        x: d * D,
        y: D / 2.0,
        side: D,
        alpha: 1.0,
        angle: 0.0,
    })
}

/// 内容を文字盤の円にクリッピングする（切り替えの途中の画面が、円の外に出ないように）。
fn round(content: AnyElement) -> Div {
    div()
        .relative()
        .size(px(face::BASE))
        .rounded(px(radius::FULL))
        .circular_corners()
        .overflow_hidden()
        .clip_rounded()
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use kernel::DominantHand;

    fn wrist(cx: &mut Context<Wrist>) -> Wrist {
        Wrist::new(0, cx)
    }

    /// 利き手を替えると、反対の手首へ自分で付け替える（設定が同じままなら何もしない）。
    #[gpui::test]
    fn follows_the_dominant_hand_to_the_other_wrist(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, cx| wrist(cx));
        cx.run_until_parked();
        let mut set = |hand| {
            cx.update(|_, cx| {
                cx.default_global::<PanelControl>().settings.dominant_hand = hand;
            });
            cx.run_until_parked();
            cx.update(|_, cx| {
                let ctl = cx.default_global::<PanelControl>();
                std::mem::take(&mut ctl.panels.entry(0).or_default().commands)
            })
        };
        let attach = |hand| PanelCommand::Attach(Device::Controller(hand), watch_offset(hand));
        assert_eq!(set(DominantHand::Left), [attach(Hand::Right)]);
        assert_eq!(set(DominantHand::Left), []);
        assert_eq!(set(DominantHand::Right), [attach(Hand::Left)]);
    }

    /// グラブして離した瞬間だけ、再配置した姿勢と大きさの倍率を設定に書き戻す。右手首では左手首での値（鏡写し）に直して保持する。
    #[gpui::test]
    fn remembers_the_placement_when_released(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, cx| wrist(cx));
        cx.run_until_parked();
        let placed = Pose::new(Vec3::new(0.05, 0.1, -0.02), Quat::from_rotation_z(0.4));
        let grab = |grabbed, cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                let state = cx.default_global::<PanelControl>().panels.entry(0);
                let state = state.or_default();
                state.status.grabbed = grabbed;
                state.offset = Some(placed);
                state.size = SIZE_M * 1.5;
            });
            cx.run_until_parked();
            cx.update(|_, cx| {
                std::mem::take(&mut cx.default_global::<preferences::State>().changes)
            })
        };
        let saved = |changes: Vec<Preference>| match changes[..] {
            [Preference::WristOffset(o), Preference::WristScale(s)] if (s - 1.5).abs() < 1e-5 => o,
            _ => panic!("{changes:?}"),
        };
        assert_eq!(grab(true, cx), [], "掴んでいる間は覚えない");
        assert_eq!(saved(grab(false, cx)), Some(placed));
        assert_eq!(grab(false, cx), [], "離した瞬間だけ");
        // 利き手を左にすると右手首に付く。
        cx.update(|_, cx| {
            cx.default_global::<PanelControl>().settings.dominant_hand = DominantHand::Left;
        });
        cx.run_until_parked();
        grab(true, cx);
        assert_eq!(saved(grab(false, cx)), Some(mirror(placed, Hand::Right)));
    }

    /// 設定の姿勢と大きさが既定に戻ると、既定の位置と大きさで付け直す。既定のままなら何もしない。
    #[gpui::test]
    fn a_reset_puts_the_watch_back(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, cx| wrist(cx));
        cx.run_until_parked();
        let mut set = |offset, scale| {
            cx.update(|_, cx| {
                let now = &mut cx.default_global::<preferences::State>().current;
                (now.wrist_offset, now.wrist_scale) = (offset, scale);
                let ctl = cx.default_global::<PanelControl>();
                ctl.panels.entry(0).or_default();
            });
            cx.run_until_parked();
            cx.update(|_, cx| {
                let ctl = cx.default_global::<PanelControl>();
                std::mem::take(&mut ctl.panels.entry(0).or_default().commands)
            })
        };
        let back = [
            PanelCommand::Attach(Device::Controller(Hand::Left), watch_offset(Hand::Left)),
            PanelCommand::FitHeight(SIZE_M.y),
        ];
        assert_eq!(set(None, 1.0), []);
        assert_eq!(set(Some(Pose::IDENTITY), 1.0), []);
        assert_eq!(set(None, 1.0), back);
        assert_eq!(set(None, 1.0), [], "一度だけ");
        assert_eq!(set(None, 1.5), []);
        assert_eq!(set(None, 1.0), back, "大きさだけ変えていたとき");
    }

    /// 保持した姿勢が無ければ既定の手首の時計の位置。あれば左手首ではそのまま、右手首では鏡写しでアタッチする。
    #[test]
    fn the_saved_offset_is_mirrored_onto_the_right_wrist() {
        let eq = |a: Pose, b: Pose| {
            assert!(a.position.abs_diff_eq(b.position, 1e-6), "{a:?} != {b:?}");
            assert!(
                a.orientation.abs_diff_eq(b.orientation, 1e-6),
                "{a:?} != {b:?}"
            );
        };
        let mut saved = Preferences::default();
        for hand in [Hand::Left, Hand::Right] {
            assert_eq!(offset(hand, &saved), watch_offset(hand));
        }
        // 既定の左右も鏡写しどうし（保持した値を左手首での値に同期しても、既定の位置は変わらない）。
        eq(
            mirror(watch_offset(Hand::Left), Hand::Right),
            watch_offset(Hand::Right),
        );
        let placed = Pose::new(Vec3::new(-0.05, 0.1, 0.02), Quat::from_rotation_z(0.4));
        saved.wrist_offset = Some(placed);
        assert_eq!(offset(Hand::Left, &saved), placed);
        let right = offset(Hand::Right, &saved);
        assert_eq!(right.position, Vec3::new(0.05, 0.1, 0.02));
        eq(mirror(right, Hand::Right), placed);
    }

    /// 腕時計を見る姿勢（腕を胸の前で横にし、手の甲を上の顔へ向ける）で、時計は手首の甲の側・腕寄りにあり、表が上を向き、
    /// 12時が向こう・3時が右で正立して読める。骨格だけの手のアタッチ先（`grip`）は握ったコントローラーの tip に当たるので、
    /// コントローラーの手首も同じく確認している。
    #[test]
    fn the_watch_reads_upright_on_the_back_of_the_wrist() {
        use kernel::vr::{FingerTracking, HandSkeleton, JOINT_COUNT, WRIST};
        for hand in [Hand::Left, Hand::Right] {
            // 指先は左手なら右（+X）、右手なら左（-X）。手のひらは下、親指は手前（+Z）。
            let dir = if hand == Hand::Left { 1.0 } else { -1.0 };
            let mut joints = [Pose::IDENTITY; JOINT_COUNT];
            // 中指・人差し指・小指の付け根。
            joints[12].position = Vec3::new(dir * 0.08, 0.0, 0.0);
            joints[7].position = Vec3::new(dir * 0.08, 0.0, 0.03);
            joints[22].position = Vec3::new(dir * 0.07, 0.0, -0.03);
            let skeleton = HandSkeleton {
                hand,
                joints,
                tracking: FingerTracking::Full,
            };
            let watch = skeleton.grip() * watch_offset(hand);
            let eq = |a: Vec3, b: Vec3| assert!(a.abs_diff_eq(b, 1e-5), "{hand:?}: {a} != {b}");
            let wrist = joints[WRIST].position;
            eq(watch.position, wrist + Vec3::new(-dir * 0.03, LIFT, 0.0));
            eq(watch.orientation * Vec3::Z, Vec3::Y);
            eq(watch.orientation * Vec3::Y, Vec3::NEG_Z);
            eq(watch.orientation * Vec3::X, Vec3::X);
        }
    }

    /// 設定のデザインで文字盤が替わる。
    #[gpui::test]
    fn the_face_follows_the_wrist_design(cx: &mut TestAppContext) {
        use preferences::WristFace;
        let (_, cx) = cx.add_window_view(|_, cx| wrist(cx));
        for &face in WristFace::ALL {
            for &design in face.designs() {
                cx.update(|window, cx| {
                    cx.default_global::<preferences::State>()
                        .current
                        .wrist_design = design.into();
                    window.refresh();
                });
                cx.run_until_parked();
                let dial = format!("dial-{}", design.id()).leak();
                assert!(cx.debug_bounds(dial).is_some(), "{design:?}");
            }
        }
    }

    /// プラグインの文字盤を選ぶと、プラグインが描く。プラグインが無ければ（無効にした、消したなど）、既定のデザインで代わりに描く。
    #[gpui::test]
    #[allow(clippy::disallowed_methods)]
    fn a_plugin_face_is_drawn_by_the_plugin_or_replaced_by_the_default(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, cx| wrist(cx));
        let choose = |name: &str, cx: &mut gpui::VisualTestContext| {
            let choice = preferences::WristChoice::plugin(name).unwrap();
            cx.update(|window, cx| {
                cx.default_global::<preferences::State>()
                    .current
                    .wrist_design = choice;
                window.refresh();
            });
            cx.run_until_parked();
        };
        choose("com.example.wrist-face/plain", cx);
        assert!(
            cx.debug_bounds("dial-net.chanfoo.nyaw.watch/numbers")
                .is_some(),
            "既定のデザインで代わりに描く"
        );
        assert!(cx.debug_bounds("plugin-face").is_none());

        let dir = std::env::temp_dir()
            .join(format!("nyaw-wrist-{}", std::process::id()))
            .join("face");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest =
            "id = \"com.example.wrist-face\"\nname = \"Face\"\nversion = \"1.0.0\"\napi = 1\n";
        std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
        let code = r#"nyaw.watch.face { id = "plain", name = "Plain", render = function(t)
            return nyaw.ui.text(string.format("%02d:%02d", t.hour, t.minute), { id = "plugin-face", size = 96 })
        end }"#;
        std::fs::write(dir.join("init.luau"), code).unwrap();
        cx.update(|_, cx| plugins::load_now(&dir, plugins::Source::Dev, cx));
        choose("com.example.wrist-face/plain", cx);
        assert!(cx.debug_bounds("plugin-face").is_some());
        assert!(
            cx.debug_bounds("dial-net.chanfoo.nyaw.watch/numbers")
                .is_none()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 見ている・グラブしている・指している間だけ通常の表示へ、ほかは AOD へ、動きを付けて移る。動いている間は毎フレーム再描画する。
    #[gpui::test]
    fn wakes_while_looked_at_and_fades_back_to_aod(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| wrist(cx));
        cx.update(|_, cx| cx.set_global(design::Motion::default()));
        drive::hold();
        let set = |looked: fn(&mut kernel::PanelStatus), cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                let status = &mut cx
                    .default_global::<PanelControl>()
                    .panels
                    .entry(0)
                    .or_default()
                    .status;
                *status = Default::default();
                looked(status);
            });
            cx.run_until_parked();
        };
        let awake =
            |cx: &mut gpui::VisualTestContext| view.read_with(cx, |w, _| w.awake.at(drive::now()));
        let half = |m: Motion| Duration::from_millis(m.duration_ms() / 2);
        assert_eq!(awake(cx), (0.0, false), "見ていない間は AOD");

        set(|s| s.gazed = true, cx);
        let asked = cx.update(|_, cx| cx.global::<design::Motion>().asked);
        drive::advance(half(WAKE));
        let (mid, moving) = awake(cx);
        assert!(moving && mid > 0.0 && mid < 1.0, "{mid}");
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(
            cx.update(|_, cx| cx.global::<design::Motion>().asked) > asked,
            "動いている間は描き直しを頼む"
        );
        drive::advance(half(WAKE) * 2);
        assert_eq!(awake(cx), (1.0, false));

        assert!(!view.read_with(cx, |w, _| w.leaving));

        set(|_| {}, cx);
        drive::advance(half(SLEEP));
        assert!(awake(cx).1, "目を離すとゆっくり AOD へ戻る");
        assert!(view.read_with(cx, |w, _| w.leaving));
        set(|s| s.gazed = true, cx);
        assert!(
            view.read_with(cx, |w, _| w.leaving),
            "途中で見直したら、来た動きを戻る"
        );
        set(|_| {}, cx);
        drive::advance(half(SLEEP));
        drive::advance(half(SLEEP) * 2);
        assert_eq!(awake(cx), (0.0, false));

        for looked in [
            |s: &mut kernel::PanelStatus| s.grabbed = true,
            |s: &mut kernel::PanelStatus| s.pointed = true,
        ] {
            set(looked, cx);
            drive::advance(half(WAKE) * 2);
            assert_eq!(awake(cx), (1.0, false), "掴んでも指しても通常の表示になる");
            set(|_| {}, cx);
            drive::advance(half(SLEEP) * 2);
        }
    }

    /// AOD へ戻る間は、最後に描いた時刻のまま描き、移り終えたら今の時刻に追い付く。
    #[gpui::test]
    fn the_time_stands_still_while_fading_to_aod(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| wrist(cx));
        cx.update(|_, cx| cx.set_global(design::Motion::default()));
        drive::hold();
        let past = i18n::now() - chrono::TimeDelta::seconds(90);
        view.update(cx, |w, _| {
            w.awake = Transition::rest(1.0);
            w.drawn = past;
            w.awake.go(0.0, SLEEP, drive::now(), true);
        });
        let mut drawn_after = |step| {
            drive::advance(step);
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            view.read_with(cx, |w, _| w.drawn)
        };
        let half = Duration::from_millis(SLEEP.duration_ms() / 2);
        assert_eq!(drawn_after(half), past, "戻る途中は時刻が進まない");
        assert!(drawn_after(half * 2) > past, "移り終えたら今の時刻");
    }

    /// AOD の間は分が変わったときだけ再描画する（通常の表示は毎秒）。
    #[gpui::test]
    fn aod_redraws_only_when_the_minute_changes(cx: &mut TestAppContext) {
        use chrono::TimeZone;
        let (view, cx) = cx.add_window_view(|_, cx| wrist(cx));
        let at = |h, m, s| {
            chrono::Local
                .with_ymd_and_hms(2026, 12, 9, h, m, s)
                .unwrap()
        };
        let mut tick = |t, awake: f32| {
            view.update(cx, |w, _| {
                w.awake = Transition::rest(awake);
                w.tick(t)
            })
        };
        assert!(tick(at(10, 9, 0), 0.0), "最初は描く");
        assert!(!tick(at(10, 9, 1), 0.0));
        assert!(!tick(at(10, 9, 59), 0.0));
        assert!(tick(at(10, 10, 0), 0.0), "分が変わった");
        assert!(tick(at(10, 10, 1), 1.0), "通常の表示は毎秒");
        assert!(tick(at(10, 10, 2), 0.5));
    }

    /// どの文字盤も（同梱プラグインのものも）、AOD から通常の表示までのどの段階でも描ける。
    #[gpui::test]
    fn every_design_draws_through_the_fade(cx: &mut TestAppContext) {
        use preferences::{WristChoice, WristFace};
        let (view, cx) = cx.add_window_view(|_, cx| wrist(cx));
        cx.update(|_, cx| plugins::load_extras(cx));
        let bundled = cx.update(|_, cx| plugins::faces(cx));
        assert_eq!(bundled.len(), 10);
        let bundled = bundled
            .iter()
            .map(|f| WristChoice::plugin(&f.name).unwrap());
        let builtin = WristFace::ALL.iter().flat_map(|f| f.designs());
        for design in builtin.map(|&d| d.into()).chain(bundled) {
            for awake in [0.0, 0.3, 0.6, 1.0] {
                view.update(cx, |w, _| w.awake = Transition::rest(awake));
                cx.update(|window, cx| {
                    cx.default_global::<preferences::State>()
                        .current
                        .wrist_design = design;
                    window.refresh();
                });
                cx.run_until_parked();
                let dial = format!("dial-{}", design.key()).leak();
                assert!(cx.debug_bounds(dial).is_some(), "{design:?} {awake}");
            }
        }
    }

    /// 登録された画面が左右のスワイプで切り替わり、端はつながって回る。目を離して猶予が過ぎたとき、フォーカスモードに
    /// 入ったとき、画面が並ばなくなったときは文字盤に戻る。
    #[gpui::test]
    fn swipes_between_registered_screens_and_returns_to_the_face(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton, point};

        const PLUGIN: &str = "com.example.screens";
        const CODE: &str = r#"
            for _, id in { "a", "b" } do
                nyaw.watch.screen({ id = id, render = function() return nyaw.ui.layers({}) end })
            end
        "#;
        cx.update(|cx| plugins::load_source(PLUGIN, CODE, cx));
        let (view, cx) = cx.add_window_view(|_, cx| wrist(cx));
        let gaze = |gazed, cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| {
                let panels = &mut cx.default_global::<PanelControl>().panels;
                panels.entry(0).or_default().status.gazed = gazed;
                window.refresh();
            });
            cx.run_until_parked();
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        };
        let screen = |cx: &mut gpui::VisualTestContext| {
            let name = view.read_with(cx, |w, _| w.screen.clone());
            name.map(|name| name.rsplit_once('/').expect("ID/name").1.to_string())
        };
        let swipe = |dx: f32, cx: &mut gpui::VisualTestContext| {
            let from = cx.debug_bounds("wrist-screens").unwrap().center();
            cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
            for part in [0.5, 1.0] {
                let to = from + point(px(dx * part), px(0.0));
                cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
            }
            let to = from + point(px(dx), px(0.0));
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        };
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("wrist-screens").is_none(),
            "AOD では並べない"
        );
        gaze(true, cx);
        for to in [Some("a"), Some("b"), None] {
            swipe(-150.0, cx);
            assert_eq!(screen(cx).as_deref(), to);
        }
        swipe(150.0, cx);
        assert_eq!(screen(cx).as_deref(), Some("b"), "逆向きにも端を越えて回る");

        // 点は、スワイプしてからしばらくだけ出る。指しただけでは出ない。
        let visible =
            |cx: &mut gpui::VisualTestContext| view.read_with(cx, |w, _| w.dots.visible());
        assert!(visible(cx));
        cx.executor().advance_clock(dots::HIDE_AFTER);
        cx.run_until_parked();
        assert!(!visible(cx), "操作が無ければ隠れる");
        let center = cx.debug_bounds("wrist-dots").unwrap().center();
        cx.simulate_mouse_move(center, None, Modifiers::none());
        assert!(!visible(cx), "指しただけでは出ない");
        swipe(30.0, cx);
        assert_eq!(
            screen(cx).as_deref(),
            Some("b"),
            "少し動かしただけでは切り替わらない"
        );
        assert!(visible(cx));

        // 点を押すとその画面へ、押したままなぞると指の下の画面へ切り替わる。
        let dot = |selected, i| center + dots::position(3, selected, i).map(px);
        let none = Modifiers::none();
        cx.simulate_mouse_move(dot(2, 0), None, none);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.simulate_mouse_down(dot(2, 0), MouseButton::Left, none);
        assert_eq!(screen(cx), None, "左端の点は文字盤");
        cx.run_until_parked();
        cx.simulate_mouse_move(dot(0, 1), MouseButton::Left, none);
        assert_eq!(screen(cx).as_deref(), Some("a"));
        cx.run_until_parked();
        cx.simulate_mouse_move(dot(1, 2), MouseButton::Left, none);
        cx.simulate_mouse_up(dot(1, 2), MouseButton::Left, none);
        assert_eq!(screen(cx).as_deref(), Some("b"));
        cx.simulate_mouse_move(dot(2, 0), None, none);
        assert_eq!(screen(cx).as_deref(), Some("b"), "離したら、なぞり終える");
        assert!(visible(cx));

        gaze(false, cx);
        assert_eq!(
            screen(cx).as_deref(),
            Some("b"),
            "目を離しても、しばらくは残す"
        );
        cx.executor().advance_clock(RETURN_AFTER / 2);
        gaze(true, cx);
        gaze(false, cx);
        cx.executor().advance_clock(RETURN_AFTER * 3 / 4);
        gaze(false, cx);
        assert_eq!(screen(cx).as_deref(), Some("b"), "見直したら数え直す");
        cx.executor().advance_clock(RETURN_AFTER / 4);
        gaze(false, cx);
        assert_eq!(screen(cx), None, "猶予が過ぎると文字盤に戻る");
        gaze(true, cx);
        assert_eq!(screen(cx), None);

        swipe(-150.0, cx);
        cx.update(|_, cx| cx.set_global(ui::FocusMode(true)));
        cx.run_until_parked();
        assert_eq!(screen(cx), None, "フォーカスモードに入ると文字盤に戻る");
        swipe(-150.0, cx);
        assert_eq!(screen(cx), None, "フォーカスモードの間は切り替わらない");
        cx.update(|_, cx| cx.set_global(ui::FocusMode(false)));
        cx.run_until_parked();
        assert_eq!(screen(cx), None, "オフにしても文字盤のまま");

        swipe(-150.0, cx);
        assert_eq!(screen(cx).as_deref(), Some("a"));
        // プラグインが画面を隠した（リロードすると、`visible = false` で登録する）。
        let hidden = CODE.replace("id = id,", "id = id, visible = false,");
        cx.update(|_, cx| plugins::load_source(PLUGIN, &hidden, cx));
        gaze(true, cx);
        assert_eq!(screen(cx), None, "並ばなくなったら文字盤に戻る");
        assert!(cx.debug_bounds("wrist-screens").is_none());
    }

    /// 文字盤の色は、画面のテーマによらず黒地に白で、アクセントだけがパーソナルカラーに従う。
    #[test]
    fn colors_ignore_the_theme_but_follow_the_accent() {
        for mode in [design::Mode::Dark, design::Mode::Light] {
            for (name, accent) in design::Accent::PRESETS {
                let of = Theme::with(mode, accent);
                let t = face::theme(&of);
                assert_eq!((t.card, t.neutral_text), (0x000000ff, 0xffffffff));
                assert_eq!(t.accent_solid, of.accent_solid, "{name}");
                assert!([0x000000ff, 0xffffffff].contains(&t.on_accent), "{name}");
            }
        }
    }
}
