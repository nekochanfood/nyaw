//! 見た目の確認用: コンポーズモードを開いて閉じる間のボタンのアニメーション（時計回りに1つずつ出て、一斉に戻る）を、実 GPU で
//! 一定間隔に描画し、`target/tmp/look-compose-motion-<通し番号>.bmp` に書き出す。名前を指定したときだけ実行する。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::Mode;
use gpui::AppContext;
use ui::{PanelControl, capture, open_panel_window};

/// 開いてから閉じるまでと、閉じてから撮る長さ、撮る間隔（ms）。
const OPEN_MS: u64 = 1200;
const CLOSE_MS: u64 = 1200;
const EVERY_MS: u64 = 40;

pub fn main() {
    if !crate::common::should_run("look_compose_motion") {
        return;
    }
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        design::font::install(cx);
        design::corner::install();
        cx.set_global(design::Scheme::of(Mode::Dark));
        cx.set_global(design::Motion::driven());
        cx.default_global::<preferences::State>()
            .current
            .dashboard_style = preferences::DashboardStyle::Compact;
        {
            let ctl = cx.default_global::<PanelControl>();
            ctl.capture_available = true;
            ctl.summoned = true;
        }
        let summon: dashboard::Summon = |from, opened| {
            ui::PanelSpec::spawn(from, |id, _, cx| {
                opened(id, cx);
                testing::Testing::new(id)
            })
        };
        let bar = dashboard::spec(|_, _| {}, summon, summon, false);
        open_panel_window(cx, (1024, 118), move |window, cx| {
            bar.build(1, window, cx)
                .downcast::<dashboard::Dashboard>()
                .expect("dashboard view")
        })
        .expect("cannot open the dashboard");
        let spec = dashboard::compose_spec(0, |_, _| {}, cx).expect("the dashboard is open");
        let res = (dashboard::COMPOSE_PX, dashboard::COMPOSE_PX);
        let window = open_panel_window(cx, res, move |window, cx| {
            spec.build(2, window, cx)
                .downcast::<dashboard::Compose>()
                .expect("compose view")
        })
        .expect("cannot open the compose panel");
        cx.spawn(async move |cx| {
            for (phase, ms) in [("open", OPEN_MS), ("close", CLOSE_MS)] {
                if phase == "close" {
                    cx.update(|cx| cx.default_global::<PanelControl>().summoned = false);
                }
                for i in 0..ms / EVERY_MS {
                    cx.background_executor()
                        .timer(Duration::from_millis(EVERY_MS))
                        .await;
                    let frame = cx
                        .update_window(window.into(), |_, window, cx| {
                            window.refresh();
                            capture(window, cx)
                        })
                        .expect("window is closed");
                    if let Some(f) = frame.ok().filter(|f| f.width == res.0) {
                        out.borrow_mut().push((format!("{phase}-{i:02}"), f));
                    }
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    for (name, frame) in shots.take() {
        crate::look::save(
            &frame,
            &format!("target/tmp/look-compose-motion-{name}.bmp"),
        );
    }
}
