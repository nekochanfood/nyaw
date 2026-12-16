//! 画面の操作を、各ランタイムのキットで検証する。

use gpui::TestAppContext;
use starter::Counter;
use testkit::{Driver, VrKit, on_every_runtime};

fn count_up<D: Driver<Counter>>(kit: &mut D) {
    kit.click("count-up").click("count-up");
    assert_eq!(kit.read(|c| c.count), 2);
}

on_every_runtime!(count_up, |_, _| Counter::default(), starter::install);

#[gpui::test]
fn the_quit_button_asks_the_frame_loop_to_quit(cx: &mut TestAppContext) {
    cx.update(starter::install);
    let mut kit = VrKit::new(cx, |_, _| Counter::default());
    assert!(!kit.panel_control(|c| c.quit));
    kit.click("quit");
    assert!(kit.panel_control(|c| c.quit));
}
