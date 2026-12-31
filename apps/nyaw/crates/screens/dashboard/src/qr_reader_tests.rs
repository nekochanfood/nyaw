//! 同梱の QR コードリーダー（`plugins/extras/qr-reader`）を、ダッシュボードのバーから使う流れ。枠の写し取りは、フレームループの
//! 代わりに結果を積んで確認する。

use super::*;
use crate::test_util::commands;
use crate::test_util::*;
use kernel::vr::MirrorImage;
use kernel::{Capture, LazyFollow};

const KEY: &str = "net.chanfoo.nyaw.extras.qr-reader";
const BUTTON: &str = "dashboard-plugin-net.chanfoo.nyaw.extras.qr-reader";
const DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../plugins/extras/qr-reader"
);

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

/// [`QR_URL`] を描いた画像（1モジュール 4px、余白4モジュール）。
fn qr_image() -> MirrorImage {
    draw_code(&QR_URL)
}

fn draw_code(code: &[&str]) -> MirrorImage {
    let (modules, scale, quiet) = (code.len(), 4, 4);
    let side = (modules + quiet * 2) * scale;
    let mut rgba = vec![255u8; side * side * 4];
    for (y, row) in code.iter().enumerate() {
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

// 位置検出パターンは角を丸くし、データ部分は間隔の空いた淡いドットにする。
fn dotted_image() -> MirrorImage {
    dotted_image_in(180, 255)
}

// ドットの濃さ `ink` と背景の明るさ `paper` を選べる、角丸とドットの QR。
fn dotted_image_in(ink: u8, paper: u8) -> MirrorImage {
    let mut image = qr_image();
    let width = image.width as usize;
    for (i, pixel) in image.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if pixel[0] != 0 {
            continue;
        }
        let x = i % width - 16;
        let y = i / width - 16;
        let finder = [(0, 0), (72, 0), (0, 72)]
            .into_iter()
            .find(|&(left, top)| (left..left + 28).contains(&x) && (top..top + 28).contains(&y));
        let dark = if let Some((left, top)) = finder {
            let dx = (x - left).min(27 - (x - left));
            let dy = (y - top).min(27 - (y - top));
            dx + dy >= 3
        } else {
            (1..=2).contains(&(x % 4)) && (1..=2).contains(&(y % 4))
        };
        pixel[..3].fill(if dark { ink } else { paper });
    }
    image
}

fn multiple_codes() -> MirrorImage {
    let first = dotted_image();
    let second = draw_code(&[
        "#######..#.....##.#######",
        "#.....#.....#.....#.....#",
        "#.###.#.#####.#.#.#.###.#",
        "#.###.#.#.#.....#.#.###.#",
        "#.###.#.#.#.####..#.###.#",
        "#.....#.###.#####.#.....#",
        "#######.#.#.#.#.#.#######",
        "........###..#.#.........",
        "#.#####..#.#..##..#####..",
        ".##.#....#.#...##.####...",
        "..######..#.......#.#.###",
        "#...#....#.#..#.#####..##",
        ".###.###...#....#.##.####",
        "##.##...#...####.##...#..",
        "#.#..###..#..#####.#..###",
        "#..#...##.#.##.#.......#.",
        "#...####....#.#########.#",
        "........##.....##...#.##.",
        "#######....##..##.#.#####",
        "#.....#.##.#..#.#...#....",
        "#.###.#.##.#....#########",
        "#.###.#.###.######......#",
        "#.###.#.###..##.#.####..#",
        "#.....#..##.##....#.##..#",
        "#######.#...#.##.#####.##",
    ]);
    let mut image = first.clone();
    image.width *= 2;
    image.rgba.clear();
    let stride = first.width as usize * 4;
    for (a, b) in first
        .rgba
        .chunks_exact(stride)
        .zip(second.rgba.chunks_exact(stride))
    {
        image.rgba.extend_from_slice(a);
        image.rgba.extend_from_slice(b);
    }
    image
}

/// ダッシュボード（パネル1）の状態 `hidden` を書き戻す（フレームループの代わり。監視を呼ぶ）。
fn set_hidden(cx: &mut VisualTestContext, hidden: bool) {
    cx.update(|_, cx| {
        cx.update_global::<PanelControl, _>(|c, _| {
            c.panels.entry(1).or_default().status.hidden = hidden;
        });
    });
    cx.run_until_parked();
}

/// 写し取りの結果を積む（フレームループの代わり）。読み終えるのは待たない（読むのは別のスレッド）。
fn release(cx: &mut VisualTestContext, capture: Capture) {
    cx.update(|_, cx| cx.update_global::<PanelControl, _>(|c, _| c.captures.push(capture)));
    cx.run_until_parked();
}

/// 写し取りの結果を積み、読み終えて `shown` が出るまで待つ。
fn read(cx: &mut VisualTestContext, capture: Capture, shown: &'static str) {
    release(cx, capture);
    wait(cx, shown);
}

/// 別のスレッドの計算が終わり、`shown` を描くまで待つ。
fn wait(cx: &mut VisualTestContext, shown: &'static str) {
    for _ in 0..500 {
        settle(cx);
        if cx.debug_bounds(shown).is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let error = cx.update(|_, cx| plugins::list(cx)[0].error.clone());
    panic!("{shown} is not shown: {error:?}");
}

/// 計算の結果を取りに行く間隔だけ進め、再描画する。
fn settle(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.run_until_parked();
    redraw_bar(cx);
}

/// 計算が終わるだけの時間を待つ（結果を出さないことを確認するとき）。
fn pass(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        settle(cx);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn gesture(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| cx.try_global::<ui::FrameGesture>().is_some_and(|f| f.on))
}

/// 開いた HUD のビュー（フレームループの代わりに持ち、バーのウィンドウの下に並べて描く）。
#[derive(Default)]
struct Opened(Vec<(PanelId, gpui::AnyView)>);

impl gpui::Global for Opened {}

/// バーと、最後に開いた HUD を描く。
struct Both(gpui::Entity<Dashboard>);

impl Render for Both {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hud = cx
            .default_global::<Opened>()
            .0
            .last()
            .map(|(_, v)| v.clone());
        let bar = div().relative().h(px(120.0)).w_full().child(self.0.clone());
        let hud = hud.map(|v| div().relative().w(px(720.0)).h(px(300.0)).child(v));
        div().size_full().flex().flex_col().child(bar).children(hud)
    }
}

/// スポーン要求の `index` 番目を、パネル `id` で開く。
fn open_spawned_at(cx: &mut VisualTestContext, index: usize, id: PanelId) {
    cx.update(|window, cx| {
        let spec = cx.default_global::<PanelControl>().spawns.remove(index);
        let view = spec.build(id, window, cx);
        cx.default_global::<Opened>().0.push((id, view));
        // フレームループは、開いた後に状態を書き戻す（監視を呼ぶ）。
        cx.default_global::<PanelControl>()
            .panels
            .entry(id)
            .or_default();
        window.refresh();
    });
    cx.run_until_parked();
    redraw_bar(cx);
}

fn spawns(cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| cx.default_global::<PanelControl>().spawns.len())
}

fn closed(cx: &mut VisualTestContext, panel: PanelId) -> bool {
    commands(cx, panel).contains(&PanelCommand::Close)
}

/// 枠の中を写し取れるランタイムで、バーを開く。
fn bar(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let (_, cx) = cx.add_window_view(|_, cx| {
        let bar = cx.new(|cx| {
            cx.default_global::<PanelControl>().capture_available = true;
            plugins::load_now(std::path::Path::new(DIR), plugins::Source::Bundled, cx);
            Dashboard::new(1, summon, summon, cx)
        });
        Both(bar)
    });
    cx.run_until_parked();
    // フレームループが状態を書き戻すと、写し取れることが伝わる。
    set_hidden(cx, false);
    cx.executor().advance_clock(Duration::from_secs(1));
    redraw_bar(cx);
    assert_eq!(cx.update(|_, cx| plugins::list(cx)[0].error.clone()), None);
    cx
}

/// 読み取りを始めてガイドをパネル2で開き、ダッシュボードが隠れたところまで進める。
fn start(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let cx = bar(cx);
    click(cx, BUTTON);
    open_spawned_at(cx, 0, 2);
    set_hidden(cx, true);
    cx
}

/// ボタンを押すとダッシュボードを隠してガイドを出し、枠を出せるようにする。放して写し取ると、同じパネルで結果を
/// 出す（パネルを出し直さない）。結果は、ダッシュボードを開いて閉じると消える。
#[gpui::test]
fn the_button_reads_a_framed_qr_code_and_shows_the_result(cx: &mut TestAppContext) {
    let cx = bar(cx);
    click(cx, BUTTON);
    assert!(commands(cx, 1).contains(&PanelCommand::Hide(true)));
    // ガイドを開けるまでは、枠を出させない。
    assert!(!gesture(cx));
    open_spawned_at(cx, 0, 2);
    assert!(cx.debug_bounds("qr-guide").is_some());
    assert!(gesture(cx));
    // 隠す前の状態（まだ表示中）では、やめない。
    set_hidden(cx, false);
    assert!(gesture(cx));
    set_hidden(cx, true);
    read(cx, Capture::Image(qr_image()), "qr-text");
    assert!(!gesture(cx));
    assert!(!closed(cx, 2));
    assert_eq!(spawns(cx), 0);
    assert!(cx.debug_bounds("qr-open").is_some());
    // ダッシュボードを開いただけでは消さず、閉じると消す。
    set_hidden(cx, false);
    assert!(!closed(cx, 2));
    set_hidden(cx, true);
    assert!(closed(cx, 2));
}

/// 淡いドットや、白黒を反転したものも読む。
#[gpui::test]
fn unusual_codes_are_read(cx: &mut TestAppContext) {
    let mut inverted = dotted_image_in(166, 170);
    let mut light = qr_image();
    for pixel in inverted.rgba.as_chunks_mut::<4>().0 {
        let value = 255 - pixel[0];
        pixel[..3].fill(value);
    }
    for pixel in light.rgba.as_chunks_mut::<4>().0 {
        let value = if pixel[0] == 0 { 180 } else { 60 };
        pixel[..3].fill(value);
    }
    let cx = start(cx);
    for (i, image) in [dotted_image(), inverted, light].into_iter().enumerate() {
        read(cx, Capture::Image(image), "qr-open");
        click(cx, "qr-retry");
        open_spawned_at(cx, 0, 3 + i);
    }
}

/// 複数のコードは左から順に並べ、文字を上の段に幅いっぱいで出す。前後に送っても、ボタンの位置は動かない。
#[gpui::test]
fn multiple_results_have_a_text_row_and_stable_paging(cx: &mut TestAppContext) {
    let cx = start(cx);
    take_commands(cx, 2);
    read(cx, Capture::Image(multiple_codes()), "qr-next");
    let nav = components::NAV_BAR_HEIGHT + spacing::SM;
    let one = (components::NAV_BAR_HEIGHT + 2.0 * components::PANEL_MARGIN) as u32;
    assert!(commands(cx, 2).contains(&PanelCommand::Resize(720, one + nav as u32)));
    let text = cx.debug_bounds("qr-text").unwrap();
    let next = cx.debug_bounds("qr-next").unwrap();
    assert!(text.bottom() < next.top());
    assert!(cx.debug_bounds("qr-open").is_some(), "1つ目は URL");
    click(cx, "qr-next");
    redraw_bar(cx);
    assert!(cx.debug_bounds("qr-open").is_none(), "2つ目は文字");
    assert_eq!(cx.debug_bounds("qr-next"), Some(next));
    click(cx, "qr-next");
    redraw_bar(cx);
    assert!(cx.debug_bounds("qr-open").is_some(), "端はつながって回る");
}

/// 読めなければ理由だけを出し、コピーなどのボタンは出さない。再試行すると、新しいガイドを出す。
#[gpui::test]
fn failures_can_be_retried(cx: &mut TestAppContext) {
    let cx = start(cx);
    read(cx, Capture::Unavailable, "qr-text");
    assert!(cx.debug_bounds("qr-copy").is_none());
    click(cx, "qr-retry");
    assert!(closed(cx, 2));
    assert_eq!(spawns(cx), 1);
    open_spawned_at(cx, 0, 3);
    assert!(gesture(cx));
    let blank = MirrorImage {
        width: 64,
        height: 64,
        rgba: vec![255; 64 * 64 * 4],
    };
    read(cx, Capture::Image(blank), "qr-text");
    assert!(cx.debug_bounds("qr-copy").is_none());
    click(cx, "qr-close");
    assert!(closed(cx, 3));
}

/// 写し取りが始まったらガイドを消す。読み終える前にダッシュボードを開くと、やめる。閉じ直しても、結果は出さない。
#[gpui::test]
fn opening_the_dashboard_stops_reading(cx: &mut TestAppContext) {
    let cx = start(cx);
    cx.update(|_, cx| cx.update_global::<PanelControl, _>(|c, _| c.capture_pending = true));
    cx.run_until_parked();
    redraw_bar(cx);
    assert!(cx.debug_bounds("qr-guide").is_none(), "スピナーに替わる");
    cx.update(|_, cx| cx.update_global::<PanelControl, _>(|c, _| c.capture_pending = false));
    release(cx, Capture::Image(qr_image()));
    set_hidden(cx, false);
    assert!(!gesture(cx));
    assert!(closed(cx, 2));
    set_hidden(cx, true);
    pass(cx);
    assert!(cx.debug_bounds("qr-text").is_none());
    // やめた後の写し取りも使わない。
    release(cx, Capture::Image(qr_image()));
    pass(cx);
    assert!(cx.debug_bounds("qr-text").is_none());
    assert_eq!(spawns(cx), 0);
}

/// 隠れる前に続けて押しても、ガイドは最後の回の1枚だけを残す。
#[gpui::test]
fn pressing_twice_keeps_one_guide(cx: &mut TestAppContext) {
    let cx = bar(cx);
    click(cx, BUTTON);
    click(cx, BUTTON);
    open_spawned_at(cx, 0, 2);
    open_spawned_at(cx, 0, 3);
    set_hidden(cx, true);
    assert!(closed(cx, 2));
    assert!(!closed(cx, 3));
    assert!(gesture(cx));
}

/// 枠の中を写し取れないランタイムでは、ボタンを出さない。写し取れるようになったら出す。
#[gpui::test]
fn the_button_needs_a_runtime_that_can_capture(cx: &mut TestAppContext) {
    let cx = bar(cx);
    let set = |available, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            cx.update_global::<PanelControl, _>(|c, _| c.capture_available = available)
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        redraw_bar(cx);
    };
    let launcher = cx.debug_bounds("dashboard-launcher").unwrap();
    assert!(cx.debug_bounds(BUTTON).unwrap().left() > launcher.right());
    set(false, cx);
    assert!(cx.debug_bounds(BUTTON).is_none());
    set(true, cx);
    assert!(cx.debug_bounds(BUTTON).is_some());
    // 写し取れると分かった後に読み込んでも出す（起動したときは、いつもこの順になる）。
    cx.update(|_, cx| {
        plugins::load_now(std::path::Path::new(DIR), plugins::Source::Bundled, cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    redraw_bar(cx);
    assert!(cx.debug_bounds(BUTTON).is_some());
}

/// コンパクトで読み始めると、コンポーズモードを終えるよう要求する（イマーシブでバーを隠す操作に当たる）。
#[gpui::test]
fn compact_reading_asks_to_end_compose_mode(cx: &mut TestAppContext) {
    let cx = bar(cx);
    set_style(cx, preferences::DashboardStyle::Compact);
    let ends = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.try_global::<ComposeEnds>().map_or(0, |e| e.0))
    };
    let before = ends(cx);
    cx.update(|_, cx| drop(plugins::press(KEY, 1, cx)));
    assert_eq!(ends(cx), before + 1);
}

/// 枠の中心。
const CENTER: kernel::vr::Vec3 = kernel::vr::Vec3::new(0.1, 1.2, -0.5);

/// 枠の大きさを書き戻す（フレームループの代わり）。
fn set_framing(cx: &mut VisualTestContext, size: Option<Vec2>) {
    let area = size.map(|size| kernel::overlay::Area {
        pose: kernel::Pose::new(CENTER, Default::default()),
        size,
    });
    cx.update(|_, cx| {
        let frame = cx.default_global::<ui::FrameGesture>();
        frame.area = area;
        frame.center = area.map(|a| a.pose.position).or(frame.center);
        // フレームループは、同じフレームで `PanelControl` も書く（監視はこちらを見る）。
        cx.default_global::<PanelControl>();
    });
    cx.run_until_parked();
}

/// 枠を出すとパネルを掴む音、伸ばすと刻み音（大きいほど高い）を、ガイドから鳴らす。放して写し取ると、同じパネルから
/// シャッター音を鳴らし（閉じない）、読み終えると読めたときのメロディーを鳴らす。枠の音では、両手が音と同じ比率の高さで振動する。
#[gpui::test]
fn the_frame_and_the_result_make_sounds(cx: &mut TestAppContext) {
    let cx = start(cx);
    // ガイドは見るだけなので、レーザーを素通りさせる（ゲームへの入力を止めない）。
    let opened = take_commands(cx, 2);
    assert!(opened.contains(&PanelCommand::PassThrough(true)));
    assert!(!opened.contains(&PanelCommand::PassThrough(false)));
    // 振動を除いた操作と、両手に共通の振動の周波数（振動しなければ `None`）。
    let take = |cx: &mut VisualTestContext| {
        let (felt, rest): (Vec<_>, Vec<_>) = take_commands(cx, 2)
            .into_iter()
            .partition(|c| matches!(c, PanelCommand::Vibrate(..)));
        let frequency = match felt.as_slice() {
            [] => None,
            [
                PanelCommand::Vibrate(kernel::Hand::Left, left),
                PanelCommand::Vibrate(kernel::Hand::Right, right),
            ] => {
                assert_eq!(left, right);
                Some(left.frequency)
            }
            other => panic!("{other:?}"),
        };
        (rest, frequency)
    };
    set_framing(cx, Some(Vec2::new(0.1, 0.1)));
    let (sounds, felt) = take(cx);
    assert_eq!(
        sounds,
        [PanelCommand::Play(Sound::Wav(ui::HOLD_SOUND), false)]
    );
    assert!(felt.is_some());
    // 同じ段の中では鳴らさず、段が変わると鳴らす。広げるほど高い。
    set_framing(cx, Some(Vec2::new(0.12, 0.1)));
    assert_eq!(take(cx), (vec![], None));
    let pitch = |(commands, felt): (Vec<PanelCommand>, Option<f32>)| match commands.as_slice() {
        [
            PanelCommand::PlayAtPoint {
                pitch, position, ..
            },
        ] => {
            assert_eq!(*position, CENTER);
            (*pitch, felt.unwrap())
        }
        other => panic!("{other:?}"),
    };
    set_framing(cx, Some(Vec2::new(0.2, 0.2)));
    let low = pitch(take(cx));
    set_framing(cx, Some(Vec2::new(0.5, 0.4)));
    let high = pitch(take(cx));
    assert!(high.0 > low.0, "{low:?} {high:?}");
    assert!(
        (high.1 / low.1 - high.0 / low.0).abs() < 1e-3,
        "{low:?} {high:?}"
    );
    // 放して写し取ると、両手の間からシャッター音を鳴らす。指せるよう、頭の小さな動きには付いてこなくなる。
    cx.update(|_, cx| {
        cx.default_global::<ui::FrameGesture>().area = None;
        cx.default_global::<PanelControl>().capture_pending = true;
    });
    cx.run_until_parked();
    redraw_bar(cx);
    let (commands, felt) = take(cx);
    assert!(felt.is_some());
    let near = LazyFollow::new(0.9).at_height(-0.4).facing_head();
    assert!(commands.contains(&PanelCommand::LazyFollow(Some(near))));
    assert!(commands.contains(&PanelCommand::PassThrough(false)));
    let shutter = commands.iter().any(|c| {
        matches!(c, PanelCommand::PlayAtPoint { position, pitch, .. } if *position == CENTER && *pitch == 1.0)
    });
    assert!(shutter, "{commands:?}");
    cx.update(|_, cx| cx.update_global::<PanelControl, _>(|c, _| c.capture_pending = false));
    take_commands(cx, 2);
    read(cx, Capture::Image(qr_image()), "qr-text");
    let success: &[u8] = include_bytes!("../../../../plugins/extras/qr-reader/success.wav");
    let play = PanelCommand::Play(Sound::Shared(success.into()), false);
    assert!(take_commands(cx, 2).contains(&play));
}
