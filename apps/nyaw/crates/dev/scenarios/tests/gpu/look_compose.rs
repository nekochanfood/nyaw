//! 見た目の確認用: コンパクトのコンポーズモード（手首の文字盤の周りのボタン）を、テーマを切り替えながら実 GPU で描画し、
//! `target/tmp/look-compose-<テーマ>.bmp` に書き出す。最後にミラーリングを弧に入りきらないほど開き、「…」のボタンが出たものを
//! `look-compose-overflow.bmp` に書き出す（透明の上に描画するため、ボタンだけが表示される。中央の空いた円が
//! 文字盤の位置）。文字盤の面に出す一覧は、メニュー（`menu`）、開く途中（`opening`）、「…」の一覧の先頭と途中と末尾
//! （`list-top`・`list-middle`・`list-end`）を書き出す。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::Mode;
use gpui::AppContext;
use ui::{PanelControl, capture, open_panel_window};

pub fn main() {
    if !crate::common::should_run("look_compose") {
        return;
    }
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        design::font::install(cx);
        design::corner::install();
        // コンパクトのコンポーズモードの間（閉じていると、ボタンは描かない）。下の弧に QR コードリーダーも並ぶよう、
        // 写し取れることにする。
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
        // ボタンの状態と操作はダッシュボードの本体が持つので、先に開く。
        let bar = dashboard::spec(|_, _| {}, summon, summon, false);
        let bar = open_panel_window(cx, (1024, 118), move |window, cx| {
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
            for (name, mode) in [("dark", Mode::Dark), ("light", Mode::Light)] {
                cx.update(|cx| cx.set_global(design::Scheme::of(mode)));
                let mut last = None;
                for _ in 0..6 {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let frame = cx
                        .update_window(window.into(), |_, window, cx| capture(window, cx))
                        .expect("window is closed");
                    last = frame.ok().filter(|f| f.width == res.0);
                }
                out.borrow_mut().push((name, last.expect("captured")));
            }
            // 弧（9個まで）に入りきらないミラーリング。
            let _ = bar.update(cx, |d, _, cx| {
                for i in 0..12 {
                    d.add_sample_stream(100 + i, &format!("Monitor {i}"), cx);
                }
            });
            let mut last = None;
            for _ in 0..6 {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                // フレームループが状態を書き戻したときと同じく、ボタンの並びを見直させる。
                cx.update(|cx| {
                    cx.default_global::<PanelControl>();
                });
                let frame = cx
                    .update_window(window.into(), |_, window, cx| capture(window, cx))
                    .expect("window is closed");
                last = frame.ok().filter(|f| f.width == res.0);
            }
            out.borrow_mut().push(("overflow", last.expect("captured")));
            // 文字盤の面の一覧。(名前, 開閉する一覧, スクロール量, 撮るまでの時間)
            let steps = [
                ("opening", Some(None), 0.0, 150),
                ("menu", None, 0.0, 500),
                ("list-top", Some(Some(true)), 0.0, 500),
                ("list-middle", None, 90.0, 300),
                ("list-end", None, 2000.0, 300),
                ("list-back", None, -90.0, 300),
                ("closing", Some(Some(true)), 0.0, 150),
            ];
            for (name, list, scroll, wait) in steps {
                let frame = cx
                    .update_window(window.into(), |_, _, cx| {
                        cx.set_global(design::Motion::default());
                    })
                    .and_then(|()| {
                        window.update(cx, |view, _, cx| {
                            if let Some(more) = list {
                                view.show_list(more, cx);
                            }
                            cx.notify();
                        })
                    });
                frame.expect("window is closed");
                cx.background_executor()
                    .timer(Duration::from_millis(wait))
                    .await;
                let mut last = None;
                for _ in 0..3 {
                    let frame = cx
                        .update_window(window.into(), |_, window, cx| {
                            if last.is_none() && scroll != 0.0 {
                                window.draw(cx).clear(cx);
                                let center = gpui::px(res.0 as f32 / 2.0);
                                let wheel = gpui::ScrollWheelEvent {
                                    position: gpui::point(center, center),
                                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                                        gpui::px(0.0),
                                        gpui::px(-scroll),
                                    )),
                                    ..Default::default()
                                };
                                window.dispatch_event(gpui::PlatformInput::ScrollWheel(wheel), cx);
                            }
                            window.refresh();
                            capture(window, cx)
                        })
                        .expect("window is closed");
                    last = frame.ok().filter(|f| f.width == res.0).or(last);
                }
                out.borrow_mut().push((name, last.expect("captured")));
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let shots = shots.take();
    assert_eq!(shots.len(), 10);
    for (name, frame) in shots {
        crate::look::save(&frame, &format!("target/tmp/look-compose-{name}.bmp"));
        let drawn = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] == 255)
            .count();
        assert!(drawn > 1000, "{name}: only {drawn} opaque px");
        println!("look_compose: {name} ok ({drawn} opaque px)");
    }
}
