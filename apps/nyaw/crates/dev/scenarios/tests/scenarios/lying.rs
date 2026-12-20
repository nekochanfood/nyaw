//! 寝転がったままの操作の合否。姿勢ごとに、各パネルが目の前に出て、レーザーで操作できるかを確かめる。
//! 判定の基準は `VrKit::check_usable`。座った姿勢も同じ基準で判定し、基準そのものが厳しすぎないことを確かめる。
//!
//! 1 つの姿勢が 1 つのテストになる。パネルごとの合否の表は `--nocapture` で表示する。不合格があれば、すべて並べて失敗する。
//! `cargo test -p scenarios --test scenarios -- lying:: --nocapture`
//!
//! 頭や手に直接付くもの（HUD の通知、手首の時計）は、姿勢によらず同じ相対位置にあるため対象にしない。

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

use app_shell::AppShell as Wrist;
use gpui::TestAppContext;
use kernel::PanelId;
use testkit::{Driver, Pose, Quat, Vec3, VrKit};
use ui::PanelControl;

/// 操作（パネルを開く、指示の適用、状態の書き戻し）が済むまでのフレーム数。
const FRAMES: usize = 12;
/// 頭にゆるく追従するパネルが追いつくまでの回数。画面は描かず、カーネルだけを進める。
const FOLLOW_TICKS: usize = 1500;

fn sitting() -> Pose {
    Pose::new(Vec3::new(0.0, 1.2, 0.0), Quat::IDENTITY)
}

/// 座った向きから `rotation` だけ倒して寝た頭。頭は枕の高さで、座っていた所から少しずれる。
fn lying(rotation: Quat) -> Pose {
    Pose::new(Vec3::new(0.1, 0.3, 0.4), rotation)
}

struct Check<'a> {
    kit: VrKit<'a, Wrist>,
    posture: &'static str,
    failed: Vec<String>,
}

impl Check<'_> {
    fn settle(&mut self) {
        for _ in 0..FRAMES {
            self.kit.step();
        }
    }

    /// `selector` を表示しているパネル。
    fn find(&mut self, selector: &'static str) -> PanelId {
        (self.kit.find(selector)).unwrap_or_else(|| panic!("{selector:?} is not shown"))
    }

    /// `selector` をレーザーで押す。押せる所に無ければ、次の画面が開かずに後の `find` が失敗する。
    fn click(&mut self, selector: &'static str) {
        let panel = self.find(selector);
        self.kit.select_panel(panel).click(selector);
        self.settle();
    }

    /// `panel` の合否を記録する。
    fn judge(&mut self, name: &str, panel: PanelId) {
        let result = self.kit.check_usable(panel);
        let verdict = if result.is_ok() {
            "合格"
        } else {
            "不合格"
        };
        let reason = result.err().unwrap_or_default();
        let line = format!("{verdict}\t{}\t{name}\t{reason}", self.posture);
        println!("{line}");
        if !reason.is_empty() {
            self.failed.push(line);
        }
    }

    fn judge_showing(&mut self, name: &str, selector: &'static str) {
        let panel = self.find(selector);
        self.judge(name, panel);
    }

    fn dashboard(&mut self) -> PanelId {
        self.kit
            .panel(0)
            .read(|w| w.dashboard)
            .expect("dashboard opened")
    }

    fn show_dashboard(&mut self, show: bool) {
        let dashboard = self.dashboard();
        self.kit.app(|cx| match show {
            true => dashboard::show(dashboard, cx),
            false => dashboard::hide(dashboard, cx),
        });
        self.settle();
    }

    fn follow(&mut self) {
        for _ in 0..FOLLOW_TICKS {
            self.kit.kernel.tick();
        }
        self.settle();
    }
}

/// 座ってダッシュボードを使った後に `head` の姿勢になり、各パネルを開いて判定する。
fn every_panel_is_usable(cx: &mut TestAppContext, posture: &'static str, head: Pose) {
    let kit = scenarios::vr(cx, |_, cx| {
        Wrist::new(
            0,
            |f, o| testing::spec(f, o),
            |f, o| settings::spec(f, o),
            cx,
        )
    });
    let failed = Vec::new();
    let mut c = Check {
        kit,
        posture,
        failed,
    };
    // 手首の時計はこのキットでは手に付かず、最初のパネルとして正面 1m に残る。ほかのパネルを遮らないように隠す。
    c.kit.kernel.apply(0, kernel::PanelCommand::Hide(true));
    c.kit.move_head(sitting());
    c.settle();
    c.show_dashboard(true);
    c.show_dashboard(false);

    c.kit.move_head(head);
    c.show_dashboard(true);
    let bar = c.dashboard();
    c.judge("ダッシュボード", bar);
    c.click("dashboard-quick-settings");
    c.judge_showing("クイック設定", "quick-time");
    c.click("dashboard-launcher");
    c.judge_showing("ランチャー", "dashboard-search");
    c.click("dashboard-search");
    c.judge_showing("キーボード", "key-AC01");
    c.kit.app(ui::keyboard::dismiss_keyboard);
    c.settle();
    c.click("dashboard-menu");
    c.judge_showing("メニュー", "menu-settings");
    c.click("menu-settings");
    c.judge_showing("設定", "settings-content");
    c.click("dashboard-menu");
    c.click("menu-quit");
    c.judge_showing("終了の確認", "quit-cancel");
    c.click("quit-cancel");
    c.show_dashboard(false);

    // 座っている間に開いたウィザードが、寝転がると目の前へ来る。寝転がってから開いても目の前に出る。
    for (name, opened_at) in [
        ("セットアップ（座って開く）", sitting()),
        ("セットアップ", head),
    ] {
        c.kit.move_head(opened_at);
        let spec = setup::spec();
        c.kit
            .app(|cx| cx.default_global::<PanelControl>().spawns.push(spec));
        c.follow();
        c.kit.move_head(head);
        c.follow();
        let wizard = c.find("setup-next");
        c.judge(name, wizard);
        c.kit
            .kernel
            .apply(wizard, kernel::PanelCommand::Lockdown(false));
        c.kit.kernel.apply(wizard, kernel::PanelCommand::Close);
        c.settle();
    }

    // 案内のパネル。ダッシュボードを閉じている間は、単独で頭に追従する。
    c.kit.app(ui::tour::start);
    c.show_dashboard(true);
    c.judge_showing("案内", "tutorial-step-Intro");
    c.click("tutorial-next");
    c.click("tutorial-next");
    c.show_dashboard(false);
    c.follow();
    c.judge_showing("案内（ダッシュボードを閉じた間）", "tutorial-hint");

    assert!(
        c.failed.is_empty(),
        "{posture}: {} 件が不合格\n{}",
        c.failed.len(),
        c.failed.join("\n")
    );
}

macro_rules! postures {
    ($($name:ident: $label:literal, $head:expr;)*) => {$(
        #[gpui::test]
        fn $name(cx: &mut TestAppContext) {
            every_panel_is_usable(cx, $label, $head);
        }
    )*};
}

postures! {
    sitting_up: "座る", sitting();
    on_the_back: "仰向け", lying(Quat::from_rotation_x(FRAC_PI_2));
    on_the_back_turned_round: "仰向け（頭の向きが逆）",
        lying(Quat::from_rotation_y(2.6) * Quat::from_rotation_x(FRAC_PI_2));
    on_the_back_head_turned: "仰向けで首を横へ回す",
        lying(Quat::from_rotation_x(FRAC_PI_2) * Quat::from_rotation_y(FRAC_PI_4));
    propped_up_on_pillows: "高い枕にもたれる", lying(Quat::from_rotation_x(60f32.to_radians()));
    on_the_right_side: "右を下にした横向き", lying(Quat::from_rotation_z(-FRAC_PI_2));
    on_the_left_side: "左を下にした横向き", lying(Quat::from_rotation_z(FRAC_PI_2));
}
