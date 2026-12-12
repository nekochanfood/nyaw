use super::*;
use crate::test_util::*;
// `ui::commands`（親モジュール由来）ではなくテストユーティリティ側。
use crate::test_util::commands;

/// 「https://nyaw.example/a」の QR コード（符号化のクレートを足さないよう、模様をそのまま書いた）。
#[rustfmt::skip]
const QR_URL: [&str; 25] = [
    "#######.#....#.##.#######",
    "#.....#.#..####.#.#.....#",
    "#.###.#.##..#..#..#.###.#",
    "#.###.#.###.###.#.#.###.#",
    "#.###.#..##.#.###.#.###.#",
    "#.....#.###..#..#.#.....#",
    "#######.#.#.#.#.#.#######",
    "..........##...##........",
    "##..###...#.#......#.####",
    "####.#.......#####..##.#.",
    ".#...######...#####.###..",
    "##.#...#.#..#.###..##.##.",
    "#.##.##.#..#..######.####",
    "##.#.#..###.#.###...#..#.",
    "..#.#.#...######.#.####..",
    "...#...###.#..##...##.##.",
    "####.###.#..#...#######..",
    "........#....##.#...#....",
    "#######...#.....#.#.#....",
    "#.....#.##..#.#.#...#####",
    "#.###.#.####.##.#########",
    "#.###.#.....#.#.####..###",
    "#.###.#...#####...#..#.#.",
    "#.....#.##.#.#.#...#####.",
    "#######.###.##...#....###",
];

/// [`QR_URL`] を描いた絵（1 モジュール 4px、余白 4 モジュール）。
fn qr_image() -> MirrorImage {
    let (modules, scale, quiet) = (QR_URL.len(), 4, 4);
    let side = (modules + quiet * 2) * scale;
    let mut rgba = vec![255u8; side * side * 4];
    for (y, row) in QR_URL.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            if c != '#' {
                continue;
            }
            for dy in 0..scale {
                for dx in 0..scale {
                    let i = (((y + quiet) * scale + dy) * side + (x + quiet) * scale + dx) * 4;
                    rgba[i..i + 3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
    }
    MirrorImage {
        width: side as u32,
        height: side as u32,
        rgba,
    }
}

#[test]
fn reads_a_qr_code_and_tells_a_missing_one() {
    assert_eq!(decode(&qr_image()), Ok("https://nyaw.example/a".into()));
    let blank = MirrorImage {
        width: 64,
        height: 64,
        rgba: vec![255; 64 * 64 * 4],
    };
    assert_eq!(decode(&blank), Err(Failure::NotFound));
    assert_eq!(outcome(Capture::Unavailable), Err(Failure::Unreadable));
}

#[test]
fn only_web_addresses_open_in_the_browser() {
    assert!(is_url("https://example.com/a"));
    assert!(is_url("HTTP://example.com"));
    assert!(!is_url("https://"));
    assert!(!is_url("file:///etc/passwd"));
    assert!(!is_url("WIFI:S:home;T:WPA;P:pass;;"));
}

/// ダッシュボード（パネル 1）の状態 `hidden` を書き戻す（フレームループの代わり。監視を呼ぶ）。
fn set_hidden(cx: &mut VisualTestContext, hidden: bool) {
    cx.update(|_, cx| {
        cx.update_global::<PanelControl, _>(|c, _| {
            c.panels.entry(1).or_default().status.hidden = hidden;
        });
    });
    cx.run_until_parked();
}

/// 写し取りの結果を積む（フレームループの代わり）。
fn capture(cx: &mut VisualTestContext, capture: Capture) {
    cx.update(|_, cx| cx.update_global::<PanelControl, _>(|c, _| c.captures.push(capture)));
    cx.run_until_parked();
}

fn gesture(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| cx.global::<PanelControl>().frame_gesture)
}

/// ボタンを押すとダッシュボードを隠してガイドを出し、枠を出せるようにする。放して写し取ると、ガイドを閉じて結果の
/// パネルを出す。結果のパネルは、ダッシュボードを開いて閉じると消える。
#[gpui::test]
fn the_button_reads_a_framed_qr_code_and_shows_the_result(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().capture_available = true;
        Dashboard::new(1, summon, summon, cx)
    });
    redraw_bar(cx);
    click(cx, "dashboard-qr");
    cx.run_until_parked();
    assert!(commands(cx, 1).contains(&PanelCommand::Hide(true)));
    // ガイドを開けるまでは、枠を出させない。
    assert!(!gesture(cx));
    open_spawned(cx, 2);
    // 隠す前の状態（まだ表示中）では、やめない。
    assert!(gesture(cx));
    set_hidden(cx, true);
    capture(cx, Capture::Image(qr_image()));
    assert!(!gesture(cx));
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    open_spawned(cx, 3);
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), Some((3, false)));
    // ダッシュボードを開いただけでは消さず、閉じると消す。
    set_hidden(cx, false);
    assert!(!commands(cx, 3).contains(&PanelCommand::Close));
    set_hidden(cx, true);
    assert!(commands(cx, 3).contains(&PanelCommand::Close));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
}

/// 読み取り中にダッシュボードを開くと、やめる（枠を出さず、ガイドを閉じる）。
#[gpui::test]
fn opening_the_dashboard_stops_reading(cx: &mut TestAppContext) {
    let (_bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().capture_available = true;
        Dashboard::new(1, summon, summon, cx)
    });
    redraw_bar(cx);
    click(cx, "dashboard-qr");
    cx.run_until_parked();
    open_spawned(cx, 2);
    set_hidden(cx, true);
    set_hidden(cx, false);
    assert!(!gesture(cx));
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    // その後の写し取りは使わない（結果のパネルを出さない）。
    capture(cx, Capture::Image(qr_image()));
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
}

/// 枠の中を写し取れないランタイムでは、ボタンを出さない。
#[gpui::test]
fn the_button_needs_a_runtime_that_can_capture(cx: &mut TestAppContext) {
    let (_bar, cx) = cx.add_window_view(|_, cx| Dashboard::new(1, summon, summon, cx));
    redraw_bar(cx);
    assert!(cx.debug_bounds("dashboard-qr").is_none());
}

/// 読んでいる間に次の読み取りを始めたら、前の結果は出さない。
#[gpui::test]
fn a_late_result_of_an_earlier_round_is_dropped(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().capture_available = true;
        Dashboard::new(1, summon, summon, cx)
    });
    redraw_bar(cx);
    click(cx, "dashboard-qr");
    cx.run_until_parked();
    open_spawned(cx, 2);
    set_hidden(cx, true);
    // 写し取りを渡して（読むのは別のスレッド）、読み終える前に次の読み取りを始める。
    cx.update(|_, cx| {
        cx.update_global::<PanelControl, _>(|c, _| c.captures.push(Capture::Image(qr_image())));
    });
    bar.update(cx, |d, cx| d.start_qr(cx));
    cx.run_until_parked();
    // 出すのは次のガイドだけで、前の結果は出さない。
    assert_eq!(
        cx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        1
    );
    open_spawned(cx, 3);
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
}

/// スポーン要求の `index` 番目を、パネル `id` で開く。
fn open_spawned_at(cx: &mut VisualTestContext, index: usize, id: PanelId) {
    cx.update(|window, cx| {
        let spec = cx.default_global::<PanelControl>().spawns.remove(index);
        let _ = spec.build(id, window, cx);
    });
}

/// 結果のパネルを開く前に次の読み取りを始めたら、開いた前の回の結果は閉じる。
#[gpui::test]
fn a_result_panel_opened_after_the_next_round_is_closed(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().capture_available = true;
        Dashboard::new(1, summon, summon, cx)
    });
    redraw_bar(cx);
    click(cx, "dashboard-qr");
    cx.run_until_parked();
    open_spawned(cx, 2);
    set_hidden(cx, true);
    capture(cx, Capture::Image(qr_image()));
    // 結果のパネルを開く前に、次の読み取りを始める。
    bar.update(cx, |d, cx| d.start_qr(cx));
    open_spawned_at(cx, 0, 3);
    open_spawned_at(cx, 0, 4);
    set_hidden(cx, true);
    assert!(commands(cx, 3).contains(&PanelCommand::Close));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
    // 次の回のガイドは残す。
    assert!(!commands(cx, 4).contains(&PanelCommand::Close));
}

/// 隠れる前に続けて押しても、ガイドは最後の回の 1 枚だけを残す。
#[gpui::test]
fn pressing_twice_keeps_one_guide(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().capture_available = true;
        Dashboard::new(1, summon, summon, cx)
    });
    redraw_bar(cx);
    bar.update(cx, |d, cx| d.start_qr(cx));
    bar.update(cx, |d, cx| d.start_qr(cx));
    open_spawned_at(cx, 0, 2);
    open_spawned_at(cx, 0, 3);
    set_hidden(cx, true);
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    assert!(!commands(cx, 3).contains(&PanelCommand::Close));
    assert!(gesture(cx));
}

/// 写し取りがダッシュボードの状態より先に届き、読み終える前にダッシュボードが開いていたら、結果を出さない。
#[gpui::test]
fn a_capture_released_while_reopening_the_dashboard_is_dropped(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().capture_available = true;
        Dashboard::new(1, summon, summon, cx)
    });
    redraw_bar(cx);
    click(cx, "dashboard-qr");
    cx.run_until_parked();
    open_spawned(cx, 2);
    set_hidden(cx, true);
    // 隠れたままの状態で写し取りが届き（読むのは別のスレッド）、続けてダッシュボードが開く。
    cx.update(|_, cx| {
        cx.update_global::<PanelControl, _>(|c, _| c.captures.push(Capture::Image(qr_image())));
    });
    set_hidden(cx, false);
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
}

/// 読んでいる間にダッシュボードを開き、読み終える前に閉じ直しても、その回の結果は出さない。
#[gpui::test]
fn reopening_the_dashboard_while_decoding_drops_the_result(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().capture_available = true;
        Dashboard::new(1, summon, summon, cx)
    });
    redraw_bar(cx);
    click(cx, "dashboard-qr");
    cx.run_until_parked();
    open_spawned(cx, 2);
    set_hidden(cx, true);
    // 写し取りを渡し、読み終える前にダッシュボードを開いて閉じる。
    let update = |cx: &mut VisualTestContext, f: &dyn Fn(&mut PanelControl)| {
        cx.update(|_, cx| cx.update_global::<PanelControl, _>(|c, _| f(c)));
    };
    update(cx, &|c| c.captures.push(Capture::Image(qr_image())));
    update(cx, &|c| {
        c.panels.entry(1).or_default().status.hidden = false
    });
    update(cx, &|c| c.panels.entry(1).or_default().status.hidden = true);
    cx.run_until_parked();
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
}

/// 枠の大きさを書き戻す（フレームループの代わり）。
fn set_framing(cx: &mut VisualTestContext, size: Option<Vec2>) {
    cx.update(|_, cx| cx.update_global::<PanelControl, _>(|c, _| c.framing = size));
    cx.run_until_parked();
}

/// 枠を出すとパネルを掴む音、伸ばすと刻み音（大きいほど高い）を、ガイドから鳴らす。放して写し取ると、閉じるガイドから
/// 放す音を鳴らし、結果のパネルから読めたときのメロディーを鳴らす。
#[gpui::test]
fn the_frame_and_the_result_make_sounds(cx: &mut TestAppContext) {
    let (_bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().capture_available = true;
        Dashboard::new(1, summon, summon, cx)
    });
    redraw_bar(cx);
    click(cx, "dashboard-qr");
    cx.run_until_parked();
    open_spawned(cx, 2);
    set_hidden(cx, true);
    take_commands(cx, 2);
    set_framing(cx, Some(Vec2::new(0.1, 0.1)));
    assert_eq!(
        take_commands(cx, 2),
        [PanelCommand::Play(Sound::Wav(ui::HOLD_SOUND), false)]
    );
    // 同じ段の中では鳴らさず、段が変わると鳴らす。広げるほど高い。
    set_framing(cx, Some(Vec2::new(0.101, 0.1)));
    assert!(take_commands(cx, 2).is_empty());
    let pitch = |commands: Vec<PanelCommand>| match commands.as_slice() {
        [PanelCommand::PlayAt { pitch, .. }] => *pitch,
        other => panic!("{other:?}"),
    };
    set_framing(cx, Some(Vec2::new(0.2, 0.2)));
    let low = pitch(take_commands(cx, 2));
    set_framing(cx, Some(Vec2::new(0.5, 0.4)));
    let high = pitch(take_commands(cx, 2));
    assert!(high > low, "{low} {high}");
    // 放して写し取ると、閉じるガイドから放す音を鳴らす。
    cx.update(|_, cx| {
        cx.update_global::<PanelControl, _>(|c, _| {
            c.framing = None;
            c.captures.push(Capture::Image(qr_image()));
        });
    });
    cx.run_until_parked();
    assert_eq!(
        take_commands(cx, 2),
        [
            PanelCommand::CloseSound(Sound::Wav(ui::RELEASE_SOUND)),
            PanelCommand::Close
        ]
    );
    open_spawned(cx, 3);
    assert!(commands(cx, 3).contains(&PanelCommand::Play(Sound::Wav(SUCCESS_SOUND), false)));
}
