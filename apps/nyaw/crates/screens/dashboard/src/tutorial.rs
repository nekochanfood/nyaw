//! チュートリアル: セットアップを終えて開いたダッシュボードで、基本の操作を順に案内する。パネルをまたいで焦点を置く仕組み
//! （焦点の外を暗くし、強調した要素だけを押せるようにする）は `ui::tour` にあり、ここは手順と、案内のパネル
//! （[`Coach`]）と、練習用のウィンドウ（[`Practice`]）を持つ。どの手順も「次へ」で進めるので、案内した操作を
//! しなくてもよい（操作すると自動で次へ進む）。後の手順に必要な状態（ドッキングした画面・練習用のウィンドウ）は、その手順に
//! 入るときに用意する。

use design::Icon;
use design::components::WIZARD_MARGIN;
use gpui::{ClickEvent, MouseButton, Pixels};
use guide::{Control, Controller, Model};
use kernel::Hand;

use super::*;

/// 手順。[`STEPS`]（コンパクトのスタイルでは [`COMPACT_STEPS`]）の順に進む。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 開始画面（始める・スキップ）。
    Intro,
    /// ダッシュボードのバー。
    Bar,
    /// 手首の周りのボタン（コンパクトのコンポーズモード）。
    Ring,
    /// ショートカットの二回押しで開閉する。
    Toggle,
    /// メニュー（設定・終了）。
    Menu,
    /// 時刻のボタンでクイック設定を開く。
    QuickSettings,
    /// はめた画面をつかんで外す。
    Grab,
    /// 外した画面をはめ直す。
    Dock,
    /// 画面のナビゲーションバー（閉じる・「…」）。
    NavBar,
    /// ランチャーを開く。
    Launcher,
    /// ランチャーで練習用のウィンドウを選ぶ。
    Pick,
    /// 映した画面を操作する（練習用のウィンドウ）。
    Operate,
    /// 映した画面をしまう。
    Minimize,
    /// しまった画面をバーのボタンで呼び戻す。
    Recall,
    /// 完了。
    Done,
}

pub const STEPS: [Step; 14] = [
    Step::Intro,
    Step::Bar,
    Step::Toggle,
    Step::Menu,
    Step::QuickSettings,
    Step::Grab,
    Step::Dock,
    Step::NavBar,
    Step::Launcher,
    Step::Pick,
    Step::Operate,
    Step::Minimize,
    Step::Recall,
    Step::Done,
];

/// コンパクトのスタイルの手順。バーとメニューの代わりに手首の周りのボタンを説明し、はめる・外す手順は無い。開閉は、
/// 画面が一緒に隠れて頭の前に戻るのを見せるため、画面を開いた後に置く。
pub const COMPACT_STEPS: [Step; 11] = [
    Step::Intro,
    Step::Ring,
    Step::QuickSettings,
    Step::Toggle,
    Step::NavBar,
    Step::Launcher,
    Step::Pick,
    Step::Operate,
    Step::Minimize,
    Step::Recall,
    Step::Done,
];

/// スタイルの手順（`compact` ならコンパクトの手順）。
pub fn steps(compact: bool) -> &'static [Step] {
    if compact { &COMPACT_STEPS } else { &STEPS }
}

impl Step {
    /// 手順 `steps` の中で次の手順（最後はそのまま）。
    pub fn next(self, steps: &[Step]) -> Step {
        let at = steps.iter().position(|&s| s == self).unwrap_or(0);
        steps[(at + 1).min(steps.len() - 1)]
    }

    /// 手順 `steps` の中で前の手順（最初はそのまま）。
    pub fn back(self, steps: &[Step]) -> Step {
        let at = steps.iter().position(|&s| s == self).unwrap_or(0);
        steps[at.saturating_sub(1)]
    }

    /// 案内のパネルを置く所。`free` はダッシュボードに画面がはまっていないか、`done` はこの手順の操作をしたか。
    /// 画面のバーの手順でユーザーが画面を閉じたら、空いたはまる所にはめる。手順に入った時点で画面が無くても
    /// はめない（入るときにクイック設定を開いてはめるので、はめた案内のパネルがそれに押し出されて閉じてしまう）。
    fn spot(self, free: bool, done: bool) -> Spot {
        match self {
            Step::Intro => Spot::Docked,
            Step::NavBar if free && done => Spot::Docked,
            Step::NavBar | Step::Minimize => Spot::Below,
            Step::Grab | Step::Dock | Step::Pick | Step::Operate => Spot::Beside,
            _ if free => Spot::Bar,
            _ => Spot::Beside,
        }
    }

    /// 操作をしたら次の手順へ進む手順か（操作の結果が次の手順の前提になる: 画面を外す・ランチャーを開く・練習用の
    /// ウィンドウを選ぶ・しまう）。画面を外す手順と戻す手順は一続きで、外したら戻す手順へ進み、戻せたら「よくできました」
    /// を出す。ほかの手順は、操作をしても「よくできました」を出すだけで、進むのは「次へ」。
    fn leads_on(self) -> bool {
        matches!(
            self,
            Step::Grab | Step::Launcher | Step::Pick | Step::Minimize
        )
    }

    /// 操作を案内する手順か（「やってみましょう」を出し、操作をするまで「次へ」に色を付けない）。
    fn has_action(self) -> bool {
        !matches!(
            self,
            Step::Intro | Step::Bar | Step::Ring | Step::Menu | Step::Done
        )
    }

    /// 手順 `steps` の中で、開始画面と完了を除いた何番目の手順か（1から）。
    fn number(self, steps: &[Step]) -> usize {
        steps.iter().position(|&s| s == self).unwrap_or(0)
    }

    fn icon(self) -> &'static Icon {
        match self {
            Step::Intro => &icons::GRADUATION_CAP,
            Step::Bar | Step::Toggle => &icons::SQUARES_FOUR,
            Step::Ring => &icons::WATCH,
            Step::Menu => &icons::LIST,
            Step::QuickSettings => &icons::BELL,
            Step::Grab | Step::Dock => &icons::HAND_GRABBING,
            Step::NavBar => &icons::DOTS_THREE,
            Step::Launcher | Step::Pick => &icons::DOTS_NINE,
            Step::Operate => &icons::CURSOR_CLICK,
            Step::Minimize | Step::Recall => &icons::APP_WINDOW,
            Step::Done => &icons::FLAG_CHECKERED,
        }
    }

    /// 案内のパネルに、利き手のコントローラーの画像で示す操作。
    fn controls(self) -> &'static [Control] {
        match self {
            Step::Intro => &[
                Control::Select,
                Control::Grab,
                Control::Scroll,
                Control::Menu,
            ],
            Step::QuickSettings
            | Step::NavBar
            | Step::Launcher
            | Step::Pick
            | Step::Minimize
            | Step::Recall => &[Control::Select],
            Step::Grab | Step::Dock => &[Control::Grab],
            Step::Operate => &[
                Control::Select,
                Control::Scroll,
                Control::RightClick,
                Control::MiddleClick,
            ],
            Step::Bar | Step::Ring | Step::Toggle | Step::Menu | Step::Done => &[],
        }
    }
}

/// コンパクトのスタイルで文言を替える項目（`tutorial.compact.*` に置く。ほかは `tutorial.*` を共通で使う）。
const COMPACT_TEXTS: [&str; 14] = [
    "intro_body",
    "ring_title",
    "ring_body",
    "toggle_title",
    "toggle_body",
    "toggle_body_any",
    "quick_body",
    "nav_body",
    "launcher_body",
    "pick_body",
    "minimize_body",
    "recall_body",
    "reopen",
    "reopen_any",
];

/// 文言の項目 `name` の i18n のキー（`compact` ならコンパクトの文言があればそれ）。
fn text_key(name: &str, compact: bool) -> String {
    if compact && COMPACT_TEXTS.contains(&name) {
        format!("tutorial.compact.{name}")
    } else {
        format!("tutorial.{name}")
    }
}

/// 手順の見出しと説明。`shortcut` はショートカットのボタンの名前、`clicks` は右クリック・中クリックで親指を触れておく
/// ボタンの名前（無い機種は `None`）。`compact` ならコンパクトのスタイルの文言にする。
fn texts(
    step: Step,
    shortcut: Option<&str>,
    clicks: Option<(&str, &str)>,
    compact: bool,
    cx: &App,
) -> (SharedString, SharedString) {
    let t = |name: &str| i18n::t(cx, &text_key(name, compact));
    match step {
        Step::Intro => (i18n::t(cx, "tutorial.intro_title"), t("intro_body")),
        Step::Ring => (t("ring_title"), t("ring_body")),
        Step::Bar => (
            i18n::t(cx, "tutorial.bar_title"),
            i18n::t(cx, "tutorial.bar_body"),
        ),
        Step::Toggle => (
            t("toggle_title"),
            match shortcut {
                Some(button) => i18n::tf(
                    cx,
                    &text_key("toggle_body", compact),
                    &[("button", &button)],
                ),
                None => t("toggle_body_any"),
            },
        ),
        Step::Menu => (
            i18n::t(cx, "tutorial.menu_title"),
            i18n::t(cx, "tutorial.menu_body"),
        ),
        Step::QuickSettings => (i18n::t(cx, "tutorial.quick_title"), t("quick_body")),
        Step::Grab => (
            i18n::t(cx, "tutorial.grab_title"),
            i18n::t(cx, "tutorial.grab_body"),
        ),
        Step::Dock => (
            i18n::t(cx, "tutorial.dock_title"),
            i18n::t(cx, "tutorial.dock_body"),
        ),
        Step::NavBar => (i18n::t(cx, "tutorial.nav_title"), t("nav_body")),
        Step::Launcher => (i18n::t(cx, "tutorial.launcher_title"), t("launcher_body")),
        Step::Pick => (i18n::t(cx, "tutorial.pick_title"), t("pick_body")),
        Step::Operate => (
            i18n::t(cx, "tutorial.operate_title"),
            match clicks {
                Some((right, middle)) => i18n::tf(
                    cx,
                    "tutorial.operate_body",
                    &[("right", &right), ("middle", &middle)],
                ),
                None => i18n::t(cx, "tutorial.operate_body_left"),
            },
        ),
        Step::Minimize => (i18n::t(cx, "tutorial.minimize_title"), t("minimize_body")),
        Step::Recall => (i18n::t(cx, "tutorial.recall_title"), t("recall_body")),
        Step::Done => (
            i18n::t(cx, "tutorial.done_title"),
            i18n::t(cx, "tutorial.done_body"),
        ),
    }
}

/// 案内のパネルの大きさ（m）と解像度（px）。正方形で、どの手順でも変えない。1px = 0.8mm に詰め、頭から 1.3m 前後で、
/// 1.5m 先のウィザード（1px = 1mm）と文字が同じくらいの大きさに見えるようにする。画面の右に置いても、右端が頭から
/// 50° 足らずに収まる。
pub const COACH_M: Vec2 = Vec2::new(0.512, 0.512);
pub const COACH_PX: (u32, u32) = (640, 640);
/// 案内のパネルを画面の右に置くとき、はめた画面の右端から空ける角度（rad。頭から見て）。
const COACH_GAP: f32 = 2.0 * std::f32::consts::PI / 180.0;
/// 画面の下のバーを説明するとき、画面の右に置く案内のパネルを下げる量（m）。
const COACH_DROP: f32 = 0.2;
/// 案内のパネルの内容の幅と、コントローラーの画像を出す枠の高さ（px）。枠は下の帯の上に固定し、説明の長さで動かさない。
const CONTENT_PX: f32 = COACH_PX.0 as f32 - 2.0 * (components::PANEL_MARGIN + WIZARD_MARGIN);
const VISUAL_PX: f32 = 260.0;
/// コントローラーの画像の一辺（px。説明の列が左右に半分ずつ付く）と、寄って映す枠の縁を背景へフェードさせる幅。
const GUIDE_PX: f32 = 240.0;
const ZOOM_EDGE_PX: f32 = 56.0;
/// 見出しの横のアイコンと、進み具合の今の番号の大きさ（px）。
const TITLE_ICON_PX: f32 = 40.0;
const PROGRESS_PX: f32 = 44.0;
/// 手順を移ったとき、進み具合の番号を滑らせる時間（秒）。
const PROGRESS_SLIDE_MS: u64 = 300;
/// 開き方だけを出すときの、寄って映すコントローラーの枠の高さ（px）。
const HINT_ZOOM_PX: f32 = 440.0;

/// 案内のパネルを置く所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// ダッシュボードにはめる（開始画面）。
    Docked,
    /// バーの上に浮かべる（画面がはまっていないとき、バーのボタンを説明する。はめた所と同じ位置）。
    Bar,
    /// はめた画面の右。
    Beside,
    /// はめた画面の右の、下寄り（画面の下のバーを説明する）。
    Below,
}

/// 頭から見た案内のパネルの姿勢（ダッシュボードの距離・高さの設定が `distance`・`height` のとき。頭は水平に前を向く）。
/// どの配置でも頭からの距離をドッキング位置と同じにして頭のほうへ向け、見かけの大きさを変えない。
pub fn coach_pose(spot: Spot, distance: f32, height: f32) -> Pose {
    let margin = |size: Vec2, res: (u32, u32)| components::PANEL_MARGIN * size.y / res.1 as f32;
    // バーの上端（[`pose`] と同じ計算）と、案内のパネルの面の高さの半分。
    let face = SIZE_M.y / 2.0 - margin(SIZE_M, RES_PX);
    let top = HEIGHT_ORIGIN + height - (face + ui::NAV_BAR_HEIGHT_M + kernel::overlay::SLOT_GAP);
    let half = COACH_M.y / 2.0 - margin(COACH_M, COACH_PX);
    // はめた所: ナビゲーションバーを持たないので、バーの上端から隙間だけ上に下端が来る。
    let docked = Vec3::new(0.0, top + kernel::overlay::SLOT_GAP + half, -distance);
    let r = docked.length();
    // 画面の右: 頭から見て、はめた画面の右端から `COACH_GAP` 空けて左端が来る向き。
    let beside = |y: f32| {
        let flat = (r * r - y * y).max(0.0).sqrt();
        let yaw = (SIZE_M.x / 2.0).atan2(distance) + COACH_GAP + (COACH_M.x / 2.0).atan2(flat);
        Pose::new(
            Vec3::new(flat * yaw.sin(), y, -flat * yaw.cos()),
            Quat::from_rotation_y(-yaw),
        )
    };
    match spot {
        // バーの上は、はめた所と同じ位置（外れて浮かぶだけ）。
        Spot::Docked | Spot::Bar => Pose::new(docked, Quat::IDENTITY),
        Spot::Beside => beside(HEIGHT_ORIGIN + height),
        Spot::Below => beside(HEIGHT_ORIGIN + height - COACH_DROP),
    }
}

/// 案内のパネルの、バーから見た姿勢（[`coach_pose`]）。
fn coach_offset(spot: Spot, distance: f32, height: f32) -> Pose {
    pose(distance, height).inverse() * coach_pose(spot, distance, height)
}

/// 進めている案内。
pub(crate) struct Tutorial {
    pub(crate) step: Step,
    /// コンパクトのスタイルで始めた（手順は [`COMPACT_STEPS`]。途中でスタイルを替えても変えない）。
    compact: bool,
    /// 手順に入った時刻（コントローラーが現れる動きの起点。`design::drive::now` の時計）。
    entered: Instant,
    /// 案内のパネルと、練習用のウィンドウ（開いたら）。
    pub(crate) coach: Option<PanelId>,
    pub(crate) practice: Option<PanelId>,
    /// 前に見たとき、手順の操作が済んでいたか（済んでいない状態から済んだ状態に変わったら `done`）。
    was: bool,
    /// この手順で、案内した操作をした（案内のパネルに「できました」を出す。次へは進まない）。
    pub(crate) done: bool,
    /// 開閉の手順で、ダッシュボードが隠れたのを見た。
    hid: bool,
    /// 開閉の手順でダッシュボードが隠れている間、案内のパネルを外して頭にゆるく付いてこさせ、開き方だけを出している。
    pub(crate) hint: bool,
    /// 前の手順（進み具合の番号を滑らせる向きを決める）。
    from: Option<Step>,
    /// 案内のパネルを置いた所（[`Dashboard::place_coach`]）。
    spot: Option<Spot>,
}

impl Dashboard {
    /// 進めている案内の手順（案内していなければ `None`）。
    pub(crate) fn tutorial_step(&self) -> Option<Step> {
        self.tutorial.as_ref().map(|t| t.step)
    }

    /// 進めている案内の手順の並び（案内していなければ、今のスタイルの並び）。
    fn tutorial_steps(&self, cx: &App) -> &'static [Step] {
        steps(self.tutorial.as_ref().map_or(compact(cx), |t| t.compact))
    }

    /// 案内する所が見えていない（イマーシブならバーが隠れている、コンパクトならコンポーズモードでない）。
    fn away(&self, cx: &App) -> bool {
        if self.tutorial.as_ref().map_or(compact(cx), |t| t.compact) {
            !cx.try_global::<PanelControl>().is_some_and(|c| c.summoned)
        } else {
            self.hidden(cx)
        }
    }

    /// 手順の操作をした: 案内のパネルに「できました」を出す（その手順の間は出したまま）。
    fn mark_done(&mut self, cx: &mut Context<Self>) {
        let Some(t) = &mut self.tutorial else {
            return;
        };
        t.done = true;
        if let Some(coach) = t.coach {
            ui::redraw(coach, cx);
        }
    }

    /// 案内の要求（`ui::tour::start`）に応え、案内を進める。要求されたときに隠れていれば、表示してから始める。
    /// フレームループが状態を書き戻すたびに呼ばれるので、変わっていなければ何もしない。
    pub(crate) fn follow_tutorial(&mut self, cx: &mut Context<Self>) {
        let asked = cx.try_global::<ui::tour::Tour>().map_or(0, |t| t.asked);
        if asked != self.tour_asked {
            self.tour_asked = asked;
            self.tour_waiting = self.tutorial.is_none();
        }
        let hidden = self.away(cx);
        if self.tour_waiting && !hidden && !ui::settings(cx).lockdown {
            self.tour_waiting = false;
            self.start_tutorial(cx);
        }
        let Some(step) = self.tutorial_step() else {
            return;
        };
        if step == Step::Toggle && hidden {
            self.tutorial.as_mut().expect("running").hid = true;
        }
        if step == Step::Toggle {
            self.follow_hint(hidden, cx);
        }
        // 案内した操作をしたら、案内のパネルに「よくできました」を出す（次へは進めない）。ただし操作がそのまま次の手順に
        // つながる手順（画面を外す・ランチャーを開く・練習用のウィンドウを選ぶ・しまう）は、操作をしたら次へ進む。
        let now = self.step_done(step, cx);
        let t = self.tutorial.as_mut().expect("running");
        let did = now && !t.was && !t.done;
        t.was = now;
        if did && step.leads_on() {
            self.tutorial_go(step.next(self.tutorial_steps(cx)), cx);
        } else if did {
            self.mark_done(cx);
        }
        self.place_coach(cx);
        let focus = self.tour_focus(cx);
        ui::tour::set(Some(focus), cx);
    }

    /// 開閉の手順で、ダッシュボードが隠れたら案内のパネルを外して出し直し、セットアップウィザードと同じく頭にゆるく
    /// 付いてこさせて、開き方だけを出す。ダッシュボードが出たら、付いてこさせるのをやめて元の配置へ滑らかに戻す。
    /// 案内のパネルはバーより後に開くので、隠すのと出し直すのが同じフレームに入り、消えかけて見えることはない。
    fn follow_hint(&mut self, hidden: bool, cx: &mut Context<Self>) {
        let Some(t) = &mut self.tutorial else {
            return;
        };
        let Some(coach) = t.coach.filter(|_| t.hint != hidden) else {
            return;
        };
        t.hint = hidden;
        let compact = t.compact;
        let spot = t.spot.unwrap_or(Spot::Bar);
        let s = preferences::get(cx);
        let (distance, height) = (s.dashboard_distance, s.dashboard_height);
        let commands = if hidden {
            // 現在の配置と同じ距離・高さで付いてこさせる（頭が正面を向いていれば動かない）。コンパクトでは、
            // コンポーズモードと一緒に隠れないよう、呼び出しに従わせるのをやめる。
            let at = coach_pose(spot, distance, height).position;
            let follow = kernel::LazyFollow::new(Vec2::new(at.x, at.z).length()).at_height(at.y);
            vec![
                PanelCommand::Parent(None),
                PanelCommand::FollowSummon(false),
                PanelCommand::Hide(false),
                PanelCommand::LazyFollow(Some(follow)),
            ]
        } else if compact {
            // 付いてこさせるのをやめ、現在の頭の前の配置へ滑らかに戻して、また呼び出しに従わせる。
            vec![
                PanelCommand::LazyFollow(None),
                PanelCommand::MoveTo(coach_pose(spot, distance, height)),
                PanelCommand::FollowSummon(true),
            ]
        } else {
            let float = kernel::Parent {
                panel: self.panel,
                carry: true,
                docked: true,
                ..Default::default()
            };
            vec![
                PanelCommand::LazyFollow(None),
                PanelCommand::Parent(Some(float)),
                PanelCommand::Offset(coach_offset(spot, distance, height)),
            ]
        };
        ui::commands(coach, commands, cx);
        ui::redraw(coach, cx);
    }

    /// 案内のパネルを、現在の手順で説明する対象の近くへ動かす（配置が変わったときだけ）。開始画面ではダッシュボードに
    /// ドッキングし、始めると外れて浮かぶ。浮かんでいる間もバーの子なので、ダッシュボードと一緒に動き、一緒に隠れる。
    fn place_coach(&mut self, cx: &mut Context<Self>) {
        let Some(t) = &self.tutorial else {
            return;
        };
        let Some(coach) = t.coach else {
            return;
        };
        // コンパクトでは、画面が立つ所に画面か練習用のウィンドウが出ていなければ空いている。
        let free = if t.compact {
            self.lesson_screen(cx).is_none() && !self.practice_shown(cx)
        } else {
            ui::docked(cx).is_none_or(|d| d == coach)
        };
        let (was, spot) = (t.spot, t.step.spot(free, t.done));
        if was == Some(spot) || t.hint {
            return;
        }
        let compact = t.compact;
        if let Some(t) = &mut self.tutorial {
            t.spot = Some(spot);
        }
        let s = preferences::get(cx);
        if compact {
            // ドッキングスロットもバーも無いので、どの配置も現在の頭から見た姿勢で置く（バーの上とドッキング位置は、画面が立つ所）。
            let at = coach_pose(spot, s.dashboard_distance, s.dashboard_height);
            ui::command(coach, PanelCommand::MoveTo(at), cx);
            return;
        }
        if spot == Spot::Docked {
            if free {
                ui::dock(coach, cx);
            }
            return;
        }
        if was == Some(Spot::Docked) {
            // ドッキング位置から外し、バーの子（ドッキングしない）にする。外した位置から次の配置へ滑らかに動く。
            ui::undock(coach, cx);
            let float = kernel::Parent {
                panel: self.panel,
                carry: true,
                docked: true,
                ..Default::default()
            };
            ui::command(coach, PanelCommand::Parent(Some(float)), cx);
        }
        let offset = coach_offset(spot, s.dashboard_distance, s.dashboard_height);
        ui::command(coach, PanelCommand::Offset(offset), cx);
    }

    /// 案内を始める: はめている画面を外し、開いているポップオーバーを閉じて、案内のパネル（開始画面）をはめて開く。
    /// コンパクトでは、表示中のミラーリングをしまい、ほかの画面を閉じて、案内のパネルを画面が立つ所に開く。
    fn start_tutorial(&mut self, cx: &mut Context<Self>) {
        let compact = compact(cx);
        if compact {
            let shown: Vec<PanelId> = (self.streams.iter())
                .filter_map(|s| s.panel())
                .filter(|&id| self.stream_shown(id, cx))
                .collect();
            for id in shown {
                self.stash(id, cx);
            }
            self.close_pages_but(None, cx);
        }
        if let Some(id) = ui::docked(cx) {
            if self.streams.iter().any(|s| s.panel() == Some(id)) {
                self.stash(id, cx);
            } else {
                close(id, cx);
                self.pages.retain(|&(_, p)| p != id);
            }
        }
        for menu in [self.open_menu(cx), open_popover(self.overflow_menu, cx)]
            .into_iter()
            .flatten()
        {
            close(menu, cx);
        }
        self.tutorial = Some(Tutorial {
            step: Step::Intro,
            compact,
            entered: design::drive::now(),
            coach: None,
            practice: None,
            was: false,
            done: false,
            hid: false,
            hint: false,
            from: None,
            spot: None,
        });
        let dashboard = cx.weak_entity();
        let s = preferences::get(cx);
        let at = if compact {
            coach_pose(Spot::Docked, s.dashboard_distance, s.dashboard_height)
        } else {
            SCREEN_POSE
        };
        let spec = PanelSpec::spawn(self.panel, move |id, _, cx: &mut Context<Coach>| {
            // 開始画面はダッシュボードにはめて開く（画面のボタンと同じく、はまる所に合わせて正面に置いてから）。
            // コンパクトでは、はめずにコンポーズモードと一緒に隠れ、次に開いたときに頭の前に出る。
            if compact {
                ui::command(id, PanelCommand::FollowSummon(true), cx);
            } else {
                ui::dock(id, cx);
            }
            let weak = dashboard.clone();
            let _ = dashboard.update(cx, |d, _| {
                if let Some(t) = &mut d.tutorial {
                    (t.coach, t.spot) = (Some(id), Some(Spot::Docked));
                }
            });
            Coach {
                panel: id,
                dashboard: weak,
            }
        })
        .in_view(at)
        .sized(COACH_M, COACH_PX)
        // 案内の文字は、ダッシュボードの距離や配置によらず粗くしない。
        .full_detail()
        // 案内のパネルは閉じたり動かしたりする対象ではない（終えるときは「終了」ボタン）。
        .without_nav_bar()
        .without_resize()
        .locked();
        cx.default_global::<PanelControl>().spawns.push(spec);
        ui::notify(self.panel, cx);
    }

    /// 手順 `step` へ進む。その手順に要る状態（はめた画面・練習用のウィンドウ）が無ければ用意する。
    pub(crate) fn tutorial_go(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(t) = &mut self.tutorial else {
            return;
        };
        t.from = Some(t.step);
        t.step = step;
        t.entered = design::drive::now();
        t.hid = false;
        let coach = t.coach;
        // 先に案内のパネルを動かす（はめた所から外してから、手順に要る画面をはめる）。
        self.place_coach(cx);
        self.prepare(step, cx);
        // 入った時点で済んでいる操作は、した扱いにしない（済んでいない状態から変わったときだけ）。
        let was = self.step_done(step, cx);
        if let Some(t) = &mut self.tutorial {
            (t.was, t.done) = (was, false);
        }
        let focus = self.tour_focus(cx);
        ui::tour::set(Some(focus), cx);
        if let Some(coach) = coach {
            ui::redraw(coach, cx);
        }
        ui::notify(self.panel, cx);
    }

    /// 手順 `step` に入るときの状態に整える。進んでも戻っても同じ状態から始まるので、戻ればその手順の操作を
    /// 再試行できる（後の手順で開いた画面や練習用のウィンドウは閉じる）。
    fn prepare(&mut self, step: Step, cx: &mut Context<Self>) {
        // 練習用のウィンドウ: 操作としまう手順では出し、呼び戻す手順と完了ではしまい、それより前では閉じる。
        match step {
            Step::Operate | Step::Minimize if !self.practice_shown(cx) => self.open_practice(cx),
            Step::Operate | Step::Minimize => {}
            Step::Recall | Step::Done => {
                if let Some(p) = self.practice().filter(|_| self.practice_shown(cx)) {
                    self.minimize(p, cx);
                }
            }
            _ => self.close_practice(cx),
        }
        // ダッシュボードのボタンで開く画面: 画面の手順ではクイック設定、選ぶ手順ではランチャーを開き、画面を開く
        // 前の手順では閉じる。
        let compact = self.tutorial.as_ref().is_some_and(|t| t.compact);
        match step {
            // コンパクトの開閉の手順は、画面が一緒に隠れて戻るのを見せるので、クイック設定を開いておく。
            Step::Toggle if compact => {
                if self.lesson_screen(cx).is_none() {
                    self.toggle(Page::QuickSettings, cx);
                }
            }
            // つかむ手順は、はめた状態から（外していれば、はめ直す）。
            Step::Grab if self.current(cx) != Some(Page::QuickSettings) => {
                self.close_pages_but(Some(Page::QuickSettings), cx);
                self.toggle(Page::QuickSettings, cx);
            }
            Step::Dock | Step::NavBar if self.lesson_screen(cx).is_none() => {
                self.toggle(Page::QuickSettings, cx);
            }
            Step::Grab | Step::Dock | Step::NavBar => {}
            Step::Pick => {
                self.close_pages_but(Some(Page::Launcher), cx);
                if !self.showing(Page::Launcher, cx) {
                    self.toggle(Page::Launcher, cx);
                }
            }
            Step::Intro
            | Step::Bar
            | Step::Ring
            | Step::Toggle
            | Step::Menu
            | Step::QuickSettings
            | Step::Launcher => self.close_pages_but(None, cx),
            // 練習用のウィンドウを開くと、はまっていた画面と入れ替わる。コンパクトでは入れ替わらないので閉じる。
            Step::Operate | Step::Minimize | Step::Recall | Step::Done if compact => {
                self.close_pages_but(None, cx)
            }
            Step::Operate | Step::Minimize | Step::Recall | Step::Done => {}
        }
    }

    /// ダッシュボードのボタンで開いた画面を、`keep` の種類のほかは閉じる。
    fn close_pages_but(&mut self, keep: Option<Page>, cx: &mut Context<Self>) {
        let gone: Vec<PanelId> = self
            .pages
            .iter()
            .filter(|(page, id)| Some(page) != keep.as_ref() && !closed(*id, cx))
            .map(|&(_, id)| id)
            .collect();
        for id in gone {
            close(id, cx);
        }
        self.pages.retain(|(page, _)| Some(page) == keep.as_ref());
    }

    /// `page` の画面を見せている（イマーシブなら、はめている。コンパクトなら、開いている）。
    fn showing(&self, page: Page, cx: &App) -> bool {
        if compact(cx) {
            self.page_panel(page, cx).is_some()
        } else {
            self.current(cx) == Some(page)
        }
    }

    /// 練習用のウィンドウを閉じる（バーのボタンも消える）。
    fn close_practice(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.tutorial.as_mut().and_then(|t| t.practice.take()) else {
            return;
        };
        close(id, cx);
    }

    /// 案内を終える（スキップ・終了・完了）。練習用のウィンドウと案内のパネルを閉じる。
    pub(crate) fn end_tutorial(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.tutorial.take() else {
            return;
        };
        for id in t.practice.into_iter().chain(t.coach) {
            close(id, cx);
        }
        ui::tour::set(None, cx);
        ui::notify(self.panel, cx);
    }

    /// 案内で扱う画面（ダッシュボードのボタンで開いた画面のうち、はめているもの、無ければ最後に開いたもの）。
    fn lesson_screen(&self, cx: &App) -> Option<PanelId> {
        let open = |id: &PanelId| !closed(*id, cx);
        let docked = ui::docked(cx).filter(|d| self.pages.iter().any(|(_, p)| p == d));
        docked.or_else(|| self.pages.iter().rev().map(|&(_, p)| p).find(open))
    }

    /// 開いた練習用のウィンドウ（閉じたものも返す。閉じたかは呼び出し側が見る）。
    fn practice(&self) -> Option<PanelId> {
        self.tutorial.as_ref().and_then(|t| t.practice)
    }

    /// 練習用のウィンドウがダッシュボードにはまって見えている。
    /// コンパクトでは、はめないので、しまわずに開いていれば見えている。
    fn practice_shown(&self, cx: &App) -> bool {
        let placed = |p| compact(cx) || ui::docked(cx) == Some(p);
        self.practice()
            .is_some_and(|p| placed(p) && !closed(p, cx) && !self.stashed(p))
    }

    /// ミラーリング `id` をしまってある（バーのボタンだけが残っている）。
    fn stashed(&self, id: PanelId) -> bool {
        self.streams
            .iter()
            .any(|s| s.panel() == Some(id) && s.stashed)
    }

    /// 手順 `step` の操作が済んでいるか（済んでいない状態から済んだら「できました」を出す）。
    fn step_done(&self, step: Step, cx: &App) -> bool {
        match step {
            Step::Toggle => self.tutorial.as_ref().is_some_and(|t| t.hid) && !self.away(cx),
            Step::QuickSettings => self.showing(Page::QuickSettings, cx),
            Step::Grab => self
                .lesson_screen(cx)
                .is_some_and(|s| ui::docked(cx) != Some(s)),
            Step::Dock => self
                .lesson_screen(cx)
                .is_some_and(|s| ui::docked(cx) == Some(s)),
            Step::NavBar => self.lesson_screen(cx).is_none(),
            Step::Launcher => self.showing(Page::Launcher, cx),
            Step::Pick | Step::Recall => self.practice_shown(cx),
            Step::Minimize => self.practice().is_some_and(|p| self.stashed(p)),
            // 練習用のウィンドウの課題は、終えたときにマークを付ける（[`Self::practice_done`]）。
            Step::Intro | Step::Bar | Step::Ring | Step::Menu | Step::Operate | Step::Done => false,
        }
    }

    /// 今の手順の焦点: 案内のパネルはいつも触れる。手順ごとに、説明する要素のあるパネルを明るくする。
    fn tour_focus(&self, cx: &App) -> ui::tour::Focus {
        let Some(t) = &self.tutorial else {
            return Default::default();
        };
        // ボタンが並ぶパネル（コンパクトではコンポーズモードのパネル）。
        let bar = if t.compact {
            self.compose.unwrap_or(self.panel)
        } else {
            self.panel
        };
        let nav = |owner: PanelId| cx.global::<PanelControl>().nav_bars.get(&owner).copied();
        let ids = |ids: &[&str]| {
            ids.iter()
                .map(|&s| SharedString::from(s))
                .collect::<Vec<_>>()
        };
        let mut f = ui::tour::Focus {
            free: t.coach.into_iter().collect(),
            ..Default::default()
        };
        let screen = self.lesson_screen(cx);
        let practice = self.practice().filter(|&p| !closed(p, cx));
        match t.step {
            Step::Intro | Step::Done => {}
            Step::Bar => (f.lit, f.marks) = (vec![bar], ids(&["dashboard-bar"])),
            Step::Ring => f.lit = vec![bar],
            Step::Toggle => (f.lit, f.toggle) = ([bar].into_iter().chain(screen).collect(), true),
            Step::Menu => (f.lit, f.marks) = (vec![bar], ids(&["dashboard-menu"])),
            Step::QuickSettings => {
                (f.lit, f.spots) = (vec![bar], ids(&["dashboard-quick-settings"]))
            }
            Step::Grab | Step::Dock => f.lit = [bar].into_iter().chain(screen).collect(),
            Step::NavBar => {
                f.lit = screen.into_iter().chain(screen.and_then(nav)).collect();
                f.spots = ids(&["nav-close"]);
            }
            Step::Launcher => (f.lit, f.spots) = (vec![bar], ids(&["dashboard-launcher"])),
            Step::Pick => {
                let launcher = self.page_panel(Page::Launcher, cx);
                (f.lit, f.spots) = (launcher.into_iter().collect(), ids(&["dashboard-practice"]));
            }
            Step::Operate => f.free.extend(practice),
            Step::Minimize => {
                f.lit = practice.into_iter().chain(practice.and_then(nav)).collect();
                f.spots = ids(&["nav-minimize-source"]);
            }
            Step::Recall => {
                f.lit = vec![bar];
                f.spots = practice.map(stream_key).into_iter().collect();
            }
        }
        f
    }

    /// 練習用のウィンドウを開く（開いていれば、はめて見せる）。ランチャーのタイルと、手順に入るときに使う。
    pub(crate) fn open_practice(&mut self, cx: &mut Context<Self>) {
        if self.tutorial.is_none() {
            return;
        }
        if let Some(p) = self.practice().filter(|&p| !closed(p, cx)) {
            self.show_stream(p, cx);
            return;
        }
        let (dashboard, stash) = (cx.weak_entity(), cx.weak_entity());
        let spec = PanelSpec::spawn(self.panel, move |id, _, cx: &mut Context<Practice>| {
            dock_opened(&dashboard, id, cx);
            let weak = dashboard.clone();
            let _ = dashboard.update(cx, |d, cx| d.practice_opened(id, cx));
            Practice {
                dashboard: weak,
                clicked: [false; 3],
                scrolled: false,
            }
        })
        // 映した画面と同じく、ドッキングスロットに合わせて正面に置く（コンパクトでは画面が立つ所）。
        .in_view(if compact(cx) {
            screen_placed(cx)
        } else {
            SCREEN_POSE
        })
        .sized(SIZE_M, RES_PX)
        .titled("tutorial.practice_title")
        .dockable()
        .with_os_keyboard()
        .with_mouse_buttons()
        .source_minimizable(move |id, cx| {
            let _ = stash.update(cx, |d, cx| d.minimize(id, cx));
        });
        cx.default_global::<PanelControl>().spawns.push(spec);
    }

    /// 練習用のウィンドウが開いた: 映したウィンドウと同じく、バーにボタンを足す。
    fn practice_opened(&mut self, id: PanelId, cx: &mut Context<Self>) {
        let Some(t) = &mut self.tutorial else {
            close(id, cx);
            return;
        };
        t.practice = Some(id);
        let name = i18n::t(cx, "tutorial.practice_title");
        self.add_stream(id, SourceKind::Window, name, None, false, cx);
    }

    /// 練習用のウィンドウの課題（どのクリックとスクロールも試した）を終えた。操作の手順なら「できました」を出す。
    fn practice_done(&mut self, cx: &mut Context<Self>) {
        if self.tutorial_step() == Some(Step::Operate) {
            self.mark_done(cx);
        }
    }
}

/// パネル `id` が閉じている。
fn closed(id: PanelId, cx: &App) -> bool {
    cx.try_global::<PanelControl>()
        .and_then(|c| c.panels.get(&id))
        .is_some_and(|p| p.status.closed)
}

/// `hand` で使っているコントローラー（無ければ Quest Touch Plus）。
fn controller(hand: Hand, cx: &App) -> Controller {
    cx.try_global::<PanelControl>()
        .and_then(|c| c.controllers.iter().find(|c| c.hand == hand))
        .and_then(|c| c.controller)
        .unwrap_or(Controller::of(Model::QuestPlus))
}

/// 案内のパネル: 区切りと進み具合、見出しと説明、コントローラーの画像、下に「終了」と「次へ」。
pub(crate) struct Coach {
    panel: PanelId,
    dashboard: WeakEntity<Dashboard>,
}

/// 進み具合の番号を置くコンテナの幅（2桁分）。
fn progress_digits(window: &Window) -> Pixels {
    design::font::width("00", PROGRESS_PX, FontWeight::BOLD, window)
}

/// 進み具合（番号のコンテナと全体の数）の幅。見出しの行の右をこれだけ空ける。`steps` は手順の並び。
fn progress_width(steps: &[Step], window: &Window) -> Pixels {
    let total = format!("/{}", steps.len() - 2);
    progress_digits(window)
        + px(spacing::XS)
        + design::font::width(total, font_size::MD, FontWeight::NORMAL, window)
}

/// ショートカットのボタン（左手。画像に写る部品）と、その名前。
fn shortcut(cx: &App) -> (Controller, Vec<&'static str>, Option<SharedString>) {
    let left = controller(Hand::Left, cx);
    let parts: Vec<&'static str> = left
        .parts(Control::Shortcut, Hand::Left)
        .into_iter()
        .filter(|p| {
            guide::parts(left.model, Hand::Left, p)
                .iter()
                .any(|q| q.visible)
        })
        .collect();
    let name = parts.first().map(|p| guide::part_name(cx, p));
    (left, parts, name)
}

/// 手順 `step` のページの内容（アイコン・見出し・説明・コントローラーの画像）。ページを移ると、ウィザードと同じく
/// 横に滑って入れ替わる（[`components::navigation`]）。下の帯と進み具合はページの外に置き、滑らせない。
/// `entered` は現在の手順に入った時刻（寄って映すコントローラーが現れる動きの起点。抜けていくページは `None`）。
/// `compact` ならコンパクトのスタイルの文言と手順の並びにする。
fn page(
    step: Step,
    entered: Option<Instant>,
    compact: bool,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::current(cx);
    let (left, parts, name) = shortcut(cx);
    let hand = ui::settings(cx).dominant_hand.hand();
    let own = controller(hand, cx);
    let click = |control| {
        own.parts(control, hand)
            .first()
            .map(|p| guide::part_name(cx, p))
    };
    let clicks = click(Control::RightClick).zip(click(Control::MiddleClick));
    let (title, body) = texts(
        step,
        name.as_deref(),
        clicks.as_ref().map(|(r, m)| (r.as_ref(), m.as_ref())),
        compact,
        cx,
    );
    let frame = div()
        .size_full()
        .px(px(WIZARD_MARGIN))
        .pt(px(WIZARD_MARGIN));
    // 完了は、ウィザードの完了画面と同じく、アイコン・見出し・説明を中央に。
    if step == Step::Done {
        return frame
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(
                components::heading(
                    &theme,
                    "tutorial",
                    components::wizard_icon(&theme, step.icon()),
                    title,
                    Some(body),
                )
                .items_center()
                .text_center(),
            )
            .into_any_element();
    }
    let visual = if step == Step::Toggle {
        Some(
            guide::zoom(left.model, Hand::Left)
                .size(px(CONTENT_PX), px(VISUAL_PX))
                .parts(parts)
                .edges(px(ZOOM_EDGE_PX))
                .enter(entered)
                .into_any_element(),
        )
    } else {
        let callouts: Vec<_> = guide::bindings(cx, own, hand)
            .into_iter()
            .filter(|(c, _)| step.controls().contains(c))
            .map(|(_, c)| c)
            .collect();
        (!callouts.is_empty()).then(|| {
            guide::controller(own.model, hand)
                .size(px(GUIDE_PX))
                .callouts(callouts)
                .into_any_element()
        })
    };
    let frame = frame.flex().flex_col().gap(px(spacing::MD));
    match visual {
        // コントローラーの画像がある手順: アイコンと見出しを横に並べ（右は進み具合の分だけ空ける）、説明はその下に
        // 左端から整列する。コントローラーの枠は下の帯の上に高さを固定し、説明の長さで位置を動かさない。
        Some(visual) => frame
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(spacing::LG))
                    .child(
                        // 行の高さを進み具合の番号にそろえ、説明が番号のすぐ下に詰まらないようにする。右は進み具合の
                        // 幅（と間）だけ空ける。見出しは1行にし、それでも入らなければ末尾を省く。
                        div()
                            .min_h(px(PROGRESS_PX))
                            .flex()
                            .items_center()
                            .gap(px(spacing::MD))
                            .pr(progress_width(steps(compact), window) + px(spacing::LG))
                            .child(
                                design::icon(step.icon())
                                    .size(px(TITLE_ICON_PX))
                                    .color(rgba(theme.accent_solid)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(font_size::LG))
                                    .font_weight(FontWeight::BOLD)
                                    .child(title),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(font_size::MD))
                            .text_color(rgba(theme.neutral_text_low))
                            .child(body),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(VISUAL_PX))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(visual),
            )
            .into_any_element(),
        // 画像が無く下が空く手順: ウィザードと同じく、アイコン・見出し・説明を縦に並べて上下の中央に置く。
        None => frame
            .justify_center()
            .child(components::heading(
                &theme,
                "tutorial",
                components::wizard_icon(&theme, step.icon()),
                title,
                Some(body),
            ))
            .into_any_element(),
    }
}

impl Render for Coach {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let state = self.dashboard.upgrade().and_then(|d| {
            let t = d.read(cx).tutorial.as_ref()?;
            Some((t.step, t.entered, t.done, t.hint, t.from, t.compact))
        });
        let Some((step, entered, done, hint, from, compact)) = state else {
            return div();
        };
        let list = steps(compact);
        // ダッシュボードを閉じている間は、ボタンを置かず開き方だけを出す（左手のコントローラーを寄って映す）。
        if hint {
            let (left, parts, name) = shortcut(cx);
            let text = match name.as_ref() {
                Some(button) => i18n::tf(cx, &text_key("reopen", compact), &[("button", button)]),
                None => i18n::t(cx, &text_key("reopen_any", compact)),
            };
            return components::wizard_panel(&theme)
                .debug_selector(|| "tutorial-hint".into())
                .child(
                    div()
                        .size_full()
                        .p(px(WIZARD_MARGIN))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_center()
                                .text_size(px(font_size::LG))
                                .font_weight(FontWeight::BOLD)
                                .child(text),
                        )
                        .child(
                            guide::zoom(left.model, Hand::Left)
                                .size(px(CONTENT_PX), px(HINT_ZOOM_PX))
                                .parts(parts)
                                .edges(px(ZOOM_EDGE_PX)),
                        ),
                );
        }
        let act = |f: fn(&mut Dashboard, &mut Context<Dashboard>)| {
            let d = self.dashboard.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = d.update(cx, f);
            }
        };
        let go = |back: bool| -> fn(&mut Dashboard, &mut Context<Dashboard>) {
            if back {
                |d, cx| {
                    if let Some(step) = d.tutorial_step() {
                        d.tutorial_go(step.back(d.tutorial_steps(cx)), cx)
                    }
                }
            } else {
                |d, cx| {
                    if let Some(step) = d.tutorial_step() {
                        d.tutorial_go(step.next(d.tutorial_steps(cx)), cx)
                    }
                }
            }
        };
        let end = |d: &mut Dashboard, cx: &mut Context<Dashboard>| d.end_tutorial(cx);
        let back = components::wizard_back(&theme, "tutorial-back", i18n::t(cx, "tutorial.back"))
            .on_click(act(go(true)));
        // 手順を移ったら、前の番号が外へ、今の番号が反対側から滑り込む（進むと下から上へ、戻ると上から下へ）。
        let slide = from
            .filter(|f| ![Step::Intro, Step::Done].contains(f) && *f != step)
            .map(|f| {
                let elapsed = design::drive::now().saturating_duration_since(entered);
                let k = design::animation::progress(elapsed, PROGRESS_SLIDE_MS).min(1.0);
                let up = f.number(list) < step.number(list);
                (f, design::animation::Motion::Enter.ease(k), up)
            })
            .filter(|&(_, k, _)| k < 1.0);
        if slide.is_some() {
            design::drive::keep_drawing(window, cx);
        }
        // 番号は右寄せで折り返さず、2桁分の幅のコンテナの中で滑らせる（桁が変わってもコンテナの幅は変わらない）。
        let digits = progress_digits(window);
        let number = |n: usize, offset: f32, opacity: f32| {
            div()
                .absolute()
                .right_0()
                .top(px(offset))
                .opacity(opacity)
                .whitespace_nowrap()
                .text_size(px(PROGRESS_PX))
                .line_height(px(PROGRESS_PX))
                .font_weight(FontWeight::BOLD)
                .child(n.to_string())
        };
        // 右上の進み具合: 今の番号を大きく、全体の数を小さく下端にそろえる（開始画面と完了には無い）。
        let progress = (![Step::Intro, Step::Done].contains(&step)).then(|| {
            let sign = |up: bool| if up { 1.0 } else { -1.0 };
            let current = match slide {
                Some((_, k, up)) => {
                    number(step.number(list), sign(up) * (1.0 - k) * PROGRESS_PX, k)
                }
                None => number(step.number(list), 0.0, 1.0),
            };
            let leaving = slide
                .map(|(f, k, up)| number(f.number(list), -sign(up) * k * PROGRESS_PX, 1.0 - k));
            div()
                .debug_selector(|| "tutorial-progress".into())
                .absolute()
                .top(px(WIZARD_MARGIN))
                .right(px(WIZARD_MARGIN))
                .flex()
                .items_end()
                .gap(px(spacing::XS))
                .child(
                    div()
                        .relative()
                        .flex_none()
                        .overflow_hidden()
                        .w(digits)
                        .h(px(PROGRESS_PX))
                        .child(current)
                        .children(leaving),
                )
                .child(
                    div()
                        .text_size(px(font_size::MD))
                        .text_color(rgba(theme.neutral_text_low))
                        .child(format!("/{}", list.len() - 2)),
                )
        });
        // 操作を案内する手順では、「次へ」の左に「やってみましょう」を出し、操作をしたら「できました」に替える
        // （次へは進めない）。「次へ」は、操作をするまで色を付けない（押せば進める）。
        let tried = step.has_action().then(|| {
            let (id, glyph, text, color) = if done {
                (
                    "tutorial-done",
                    &icons::CHECK_CIRCLE,
                    i18n::t(cx, "tutorial.did"),
                    theme.accent_text,
                )
            } else {
                (
                    "tutorial-try",
                    &icons::HAND_TAP,
                    i18n::t(cx, "tutorial.try"),
                    theme.neutral_text_low,
                )
            };
            div()
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .gap(px(spacing::XS))
                .text_color(rgba(color))
                .font_weight(FontWeight::BOLD)
                .child(design::icon(glyph).size(px(font_size::LG)))
                .child(text)
        });
        let next = if done || !step.has_action() {
            components::wizard_next(&theme, "tutorial-next", i18n::t(cx, "tutorial.next"))
        } else {
            components::wizard_next_muted(&theme, "tutorial-next", i18n::t(cx, "tutorial.next"))
        };
        // 下の帯: 開始画面は左に「スキップ」、完了は左に「戻る」と右に「完了」。ほかは左に終了（開いたドア。
        // 確認してから終える）と「戻る」、右に「次へ」。
        let (start, forward) = match step {
            Step::Intro => (
                vec![
                    components::button(
                        &theme,
                        "tutorial-skip",
                        i18n::t(cx, "tutorial.skip"),
                        Variant::OnBackground,
                    )
                    .on_click(act(end)),
                ],
                components::wizard_next(&theme, "tutorial-next", i18n::t(cx, "tutorial.start"))
                    .on_click(act(go(false))),
            ),
            Step::Done => (
                vec![back],
                components::wizard_next(&theme, "tutorial-finish", i18n::t(cx, "tutorial.finish"))
                    .on_click(act(end)),
            ),
            _ => {
                let coach = self.panel;
                let dashboard = self.dashboard.clone();
                let quit = components::icon_button(
                    &theme,
                    "tutorial-quit",
                    &icons::DOOR_OPEN,
                    i18n::t(cx, "tutorial.quit"),
                    Variant::OnBackground,
                )
                .on_click(move |_, window, cx| {
                    let spec = quit_dialog(coach, dashboard.clone(), window, cx);
                    cx.default_global::<PanelControl>().spawns.push(spec);
                });
                (vec![quit, back], next.on_click(act(go(false))))
            }
        };
        // ページの内容だけをウィザードと同じく横に滑らせる（手順の番号までを積み、進むと積み、戻ると下ろす）。
        let at = list.iter().position(|&s| s == step).unwrap_or(0);
        let stack: Vec<usize> = (0..=at).collect();
        let pages = components::navigation(
            &theme,
            "tutorial-nav",
            &stack,
            move |&i, window, cx| {
                let shown = (list[i] == step).then_some(entered);
                page(list[i], shown, compact, window, cx)
            },
            |_, _| {},
        )
        .without_swipe_back();
        components::wizard_panel(&theme)
            .debug_selector(move || format!("tutorial-step-{step:?}"))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().child(pages))
                    .child(
                        div()
                            .w_full()
                            .px(px(WIZARD_MARGIN))
                            .pt(px(spacing::MD))
                            .pb(px(WIZARD_MARGIN))
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(div().flex().gap(px(spacing::SM)).children(start))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(spacing::LG))
                                    .children(tried)
                                    .child(forward),
                            ),
                    )
                    .children(progress),
            )
    }
}

/// チュートリアルを途中で終えるか確認するダイアログ（案内のパネル `coach` の子）の起動仕様。
fn quit_dialog(
    coach: PanelId,
    dashboard: WeakEntity<Dashboard>,
    window: &Window,
    cx: &App,
) -> PanelSpec {
    let width = components::DIALOG_WIDTH;
    let height = components::dialog_height(
        window,
        &i18n::t(cx, "tutorial.quit_title"),
        &i18n::t(cx, "tutorial.quit_body"),
    );
    PanelSpec::child(coach, true, move |panel, _, _| QuitTutorial {
        panel,
        dashboard,
    })
    .sized(
        Vec2::new(width as f32 / 1000.0, height as f32 / 1000.0),
        (width, height),
    )
    .without_nav_bar()
}

/// チュートリアルを途中で終えるか確認するダイアログ。`tutorial-quit-confirm` で終え、`tutorial-quit-cancel` なら
/// ダイアログだけ閉じて案内を続ける。
pub(crate) struct QuitTutorial {
    panel: PanelId,
    dashboard: WeakEntity<Dashboard>,
}

impl Render for QuitTutorial {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let (panel, dashboard) = (self.panel, self.dashboard.clone());
        components::dialog(
            &theme,
            "tutorial-quit-dialog",
            &icons::DOOR_OPEN,
            i18n::t(cx, "tutorial.quit_title"),
            i18n::t(cx, "tutorial.quit_body"),
            [
                components::button(
                    &theme,
                    "tutorial-quit-cancel",
                    i18n::t(cx, "common.cancel"),
                    Variant::Default,
                )
                .secondary(&theme)
                .on_click(move |_, _, cx| ui::command(panel, PanelCommand::Close, cx)),
                components::button(
                    &theme,
                    "tutorial-quit-confirm",
                    i18n::t(cx, "tutorial.quit_confirm"),
                    Variant::Danger,
                )
                .on_click(move |_, _, cx| {
                    ui::command(panel, PanelCommand::Close, cx);
                    let _ = dashboard.update(cx, |d, cx| d.end_tutorial(cx));
                }),
            ],
        )
        // ドアの形が塗りでは潰れて判別しにくいため、線描画にする。
        .weight(design::Weight::Regular)
    }
}

/// 練習用のウィンドウ: 映したアプリの代わりに、マウスの操作を試す。左・右・中クリックの的と、スクロールするリスト。
pub(crate) struct Practice {
    dashboard: WeakEntity<Dashboard>,
    /// 左・右・中クリックで的を押したか。
    pub(crate) clicked: [bool; 3],
    /// リストをスクロールしたか。
    pub(crate) scrolled: bool,
}

/// 練習用のウィンドウのクリックの的: (ボタン, ID, アイコン, 名前のキー（`guide.control`）)。
const TARGETS: [(MouseButton, &str, &Icon, Control); 3] = [
    (
        MouseButton::Left,
        "practice-left",
        &icons::MOUSE_LEFT_CLICK,
        Control::Select,
    ),
    (
        MouseButton::Right,
        "practice-right",
        &icons::MOUSE_RIGHT_CLICK,
        Control::RightClick,
    ),
    (
        MouseButton::Middle,
        "practice-middle",
        &icons::MOUSE_MIDDLE_CLICK,
        Control::MiddleClick,
    ),
];
/// クリックの的の高さと、スクロールするリストの行数・行の高さ（px）。
const TARGET_PX: f32 = 150.0;
const PRACTICE_ROWS: usize = 12;
const PRACTICE_ROW_PX: f32 = 48.0;

impl Practice {
    /// 試せる操作をすべて試したら、案内に通知する。右・中クリックは、利き手のコントローラーにある場合だけ数える。
    fn check(&self, cx: &mut Context<Self>) {
        let hand = ui::settings(cx).dominant_hand.hand();
        let own = controller(hand, cx);
        let all = TARGETS
            .iter()
            .zip(self.clicked)
            .all(|((_, _, _, c), done)| {
                done || (*c != Control::Select && own.parts(*c, hand).is_empty())
            });
        if all && self.scrolled {
            let _ = self.dashboard.update(cx, |d, cx| d.practice_done(cx));
        }
    }
}

impl Render for Practice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let hand = ui::settings(cx).dominant_hand.hand();
        let own = controller(hand, cx);
        let accent = rgba(theme.accent_solid);
        let targets = TARGETS
            .iter()
            .enumerate()
            .map(|(i, &(button, id, glyph, control))| {
                let done = self.clicked[i];
                // 右・中クリックは、親指を触れておくボタンのある機種だけ（無ければそう書く）。
                let unavailable = control != Control::Select && own.parts(control, hand).is_empty();
                let label = match control {
                    Control::Select => i18n::t(cx, "tutorial.practice_left"),
                    other => guide::control_name(cx, other),
                };
                let note = if done {
                    i18n::t(cx, "tutorial.did")
                } else if unavailable {
                    i18n::t(cx, "tutorial.practice_unavailable")
                } else {
                    i18n::t(cx, "tutorial.practice_try")
                };
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .flex_1()
                    .h(px(TARGET_PX))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(spacing::SM))
                    .rounded(px(design::radius::LG))
                    .bg(rgba(theme.control))
                    .border_2()
                    .border_color(if done {
                        accent
                    } else {
                        rgba(theme.neutral_border_subtle)
                    })
                    .when(unavailable && !done, |d| d.opacity(0.5))
                    .child(
                        design::icon(if done { &icons::CHECK_CIRCLE } else { glyph })
                            .size(px(TITLE_ICON_PX))
                            .color(if done {
                                accent
                            } else {
                                rgba(theme.neutral_text)
                            }),
                    )
                    .child(div().font_weight(FontWeight::BOLD).child(label))
                    .child(
                        div()
                            .text_size(px(font_size::SM))
                            .text_color(rgba(theme.neutral_text_low))
                            .child(note),
                    )
                    .on_mouse_down(
                        button,
                        cx.listener(move |this, _, _, cx| {
                            if !this.clicked[i] {
                                this.clicked[i] = true;
                                this.check(cx);
                                cx.notify();
                            }
                        }),
                    )
            });
        let rows = (1..=PRACTICE_ROWS).map(|n| {
            div()
                .flex_none()
                .h(px(PRACTICE_ROW_PX))
                .px(px(spacing::LG))
                .flex()
                .items_center()
                .border_b_1()
                .border_color(rgba(theme.neutral_border_subtle))
                .child(i18n::tf(
                    cx,
                    "tutorial.practice_row",
                    &[("n", &n.to_string())],
                ))
        });
        components::card_panel(&theme)
            .p(px(spacing::XL))
            .flex()
            .flex_col()
            .gap(px(spacing::MD))
            .child(
                div()
                    .text_size(px(font_size::LG))
                    .font_weight(FontWeight::BOLD)
                    .child(i18n::t(cx, "tutorial.practice_title")),
            )
            .child(
                div()
                    .text_color(rgba(theme.neutral_text_low))
                    .child(i18n::t(cx, "tutorial.practice_hint")),
            )
            .child(div().flex().gap(px(spacing::MD)).children(targets))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(spacing::SM))
                    .font_weight(FontWeight::BOLD)
                    .when(self.scrolled, |d| d.text_color(accent))
                    .child(
                        design::icon(if self.scrolled {
                            &icons::CHECK_CIRCLE
                        } else {
                            &icons::MOUSE_SCROLL
                        })
                        .size(px(font_size::LG)),
                    )
                    .child(i18n::t(cx, "tutorial.practice_scroll")),
            )
            .child(
                div()
                    .id("practice-list")
                    .debug_selector(|| "practice-list".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .rounded(px(design::radius::LG))
                    .bg(rgba(theme.control))
                    .flex()
                    .flex_col()
                    .children(rows)
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        if !this.scrolled {
                            this.scrolled = true;
                            this.check(cx);
                            cx.notify();
                        }
                    })),
            )
    }
}

#[cfg(test)]
mod tests;
