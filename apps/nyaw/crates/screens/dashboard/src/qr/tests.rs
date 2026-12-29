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

#[test]
fn recovers_dotted_cells_without_duplicating_results() {
    let image = dotted_image();
    let gray: Vec<_> = image.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
    let mut hits = Vec::new();
    rounded::recover(
        &gray,
        image.width as usize,
        image.height as usize,
        &mut hits,
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].1, "https://nyaw.example/a");
    assert_eq!(decode(&image), Ok(vec!["https://nyaw.example/a".into()]));
}

/// 白黒を反転した、淡いドットの QR（閾値170でないと形が戻らない濃さ）も読む。
#[test]
fn recovers_faint_dots_in_inverted_polarity() {
    let mut image = dotted_image_in(166, 170);
    for pixel in image.rgba.as_chunks_mut::<4>().0 {
        let value = 255 - pixel[0];
        pixel[..3].fill(value);
    }
    let gray: Vec<_> = image.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
    let mut hits = Vec::new();
    rounded::recover(
        &gray,
        image.width as usize,
        image.height as usize,
        &mut hits,
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].1, "https://nyaw.example/a");
}

#[test]
fn reads_light_modules_on_a_dark_background() {
    let mut image = qr_image();
    for pixel in image.rgba.as_chunks_mut::<4>().0 {
        let value = if pixel[0] == 0 { 180 } else { 60 };
        pixel[..3].fill(value);
    }
    assert_eq!(decode(&image), Ok(vec!["https://nyaw.example/a".into()]));
}

#[test]
fn corrects_perspective_using_alignment_and_timing_patterns() {
    // 既知の QR を斜めに投影し、セルの中心から離れた点は白くする。
    let size = QR_URL.len();
    let span = (size - 7) as f32;
    let text = rounded::decode_grid(size, Vec2::ZERO, Vec2::X, Vec2::Y, |p| {
        let q = p / Vec2::new(1.075, 1.05);
        let cell = q * span / (1.0 - q.dot(Vec2::new(0.075, 0.05))) + Vec2::splat(3.);
        let nearest = cell.round();
        cell.distance(nearest) < 0.4
            && QR_URL
                .get(nearest.y as usize)
                .and_then(|row| row.as_bytes().get(nearest.x as usize))
                == Some(&b'#')
    });
    assert_eq!(text.as_deref(), Some("https://nyaw.example/a"));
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

#[test]
fn reads_multiple_codes_and_switches_actions() {
    let outcome = decode(&multiple_codes());
    assert_eq!(
        outcome,
        Ok(vec!["https://nyaw.example/a".into(), "second".into()])
    );
    let mut shown = Shown {
        outcome,
        selected: 0,
        copied: true,
        image: None,
        debug: None,
        opening: None,
    };
    assert!(is_url(shown.current().unwrap()));
    shown.step(true);
    assert_eq!(shown.current().unwrap(), "second");
    assert!(!shown.copied);
    assert!(!is_url(shown.current().unwrap()));
    shown.step(true);
    assert_eq!(shown.selected, 0);
    shown.step(false);
    assert_eq!(shown.selected, 1);
}

#[test]
fn reads_a_qr_code_and_tells_a_missing_one() {
    assert_eq!(
        decode(&qr_image()),
        Ok(vec!["https://nyaw.example/a".into()])
    );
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

/// ダッシュボード（パネル1）の状態 `hidden` を書き戻す（フレームループの代わり。監視を呼ぶ）。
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
    cx.update(|_, cx| cx.global::<ui::FrameGesture>().on)
}

/// 開いたパネルのビュー（フレームループの代わりに持ち続ける。持たないと、パネルの内容を変えられない）。
#[derive(Default)]
struct Opened(Vec<gpui::AnyView>);

impl gpui::Global for Opened {}

/// スポーン要求の `index` 番目を、パネル `id` で開く。
fn open_spawned_at(cx: &mut VisualTestContext, index: usize, id: PanelId) {
    cx.update(|window, cx| {
        let spec = cx.default_global::<PanelControl>().spawns.remove(index);
        let view = spec.build(id, window, cx);
        cx.default_global::<Opened>().0.push(view);
    });
}

/// 最新のスポーン要求を、パネル `id` で開く。
fn open_spawned(cx: &mut VisualTestContext, id: PanelId) {
    let last = cx.update(|_, cx| cx.global::<PanelControl>().spawns.len() - 1);
    open_spawned_at(cx, last, id);
}

/// 現在の回のパネルの段（ガイド0、スピナー1、結果2）。パネルが無ければ `None`。
fn stage(cx: &mut VisualTestContext, bar: &gpui::Entity<Dashboard>) -> Option<u8> {
    cx.update(|_, cx| {
        let (_, view) = bar.read(cx).qr.view.clone()?;
        let view = view.upgrade()?;
        Some(match view.read(cx).stage {
            Stage::Guide => 0,
            Stage::Reading => 1,
            Stage::Result(_) => 2,
        })
    })
}

/// 読み取りを始めてガイドをパネル2で開き、ダッシュボードが隠れたところまで進める。
fn start(cx: &mut TestAppContext) -> (gpui::Entity<Dashboard>, &mut VisualTestContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().capture_available = true;
        Dashboard::new(1, summon, summon, cx)
    });
    redraw_bar(cx);
    click(cx, "dashboard-qr");
    cx.run_until_parked();
    open_spawned(cx, 2);
    set_hidden(cx, true);
    (bar, cx)
}

/// 写し取りを積むだけで、読み終えるのは待たない（読むのは別のスレッド）。
fn release(cx: &mut VisualTestContext, capture: Capture) {
    cx.update(|_, cx| cx.update_global::<PanelControl, _>(|c, _| c.captures.push(capture)));
}

/// ボタンを押すとダッシュボードを隠してガイドを出し、枠を出せるようにする。放して写し取ると、同じパネルで結果を
/// 出す（パネルを出し直さない）。結果は、ダッシュボードを開いて閉じると消える。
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
    assert_eq!(stage(cx, &bar), Some(0));
    // 隠す前の状態（まだ表示中）では、やめない。
    assert!(gesture(cx));
    set_hidden(cx, true);
    capture(cx, Capture::Image(qr_image()));
    assert!(!gesture(cx));
    assert!(!commands(cx, 2).contains(&PanelCommand::Close));
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), Some((2, false)));
    assert_eq!(stage(cx, &bar), Some(2));
    // ダッシュボードを開いただけでは消さず、閉じると消す。
    set_hidden(cx, false);
    assert!(!commands(cx, 2).contains(&PanelCommand::Close));
    set_hidden(cx, true);
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
}

#[gpui::test]
fn multiple_results_have_a_separate_text_row(cx: &mut TestAppContext) {
    let (_bar, cx) = start(cx);
    capture(cx, Capture::Image(multiple_codes()));
    assert!(commands(cx, 2).contains(&PanelCommand::Resize(PANEL_PX.0, MULTI_HEIGHT)));
}

#[gpui::test]
fn multiple_results_keep_full_text_width_and_stable_paging(cx: &mut TestAppContext) {
    let (bar, _) = start(cx);
    let (_, cx) = cx.add_window_view(|_, _| {
        let mut panel = QrPanel::new(3, bar.downgrade());
        panel.stage = Stage::Result(Shown {
            outcome: Ok(vec![
                format!("https://nyaw.example/{}", "path/".repeat(20)),
                "plain text".into(),
            ]),
            selected: 0,
            copied: false,
            image: None,
            debug: None,
            opening: None,
        });
        panel
    });
    cx.run_until_parked();
    let text = cx.debug_bounds("qr-text").unwrap();
    let next = cx.debug_bounds("qr-next").unwrap();
    assert!(text.size.width > px(RESULT_W * 0.9), "{text:?}");
    assert!(text.bottom() < next.top());
    assert!(cx.debug_bounds("qr-open").is_some());
    click(cx, "qr-next");
    cx.run_until_parked();
    assert!(cx.debug_bounds("qr-open").is_none());
    assert_eq!(cx.debug_bounds("qr-next"), Some(next));
    assert_eq!(
        cx.debug_bounds("qr-text").unwrap().size.width,
        text.size.width
    );
}

#[gpui::test]
fn retry_opens_a_new_guide_once(cx: &mut TestAppContext) {
    let (bar, cx) = start(cx);
    capture(cx, Capture::Unavailable);
    let view = cx.update(|_, cx| bar.read(cx).qr.view.as_ref().unwrap().1.upgrade().unwrap());
    for _ in 0..2 {
        cx.update(|_, cx| view.update(cx, |panel, cx| panel.retry(cx)));
    }
    cx.run_until_parked();
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.round), 2);
    open_spawned(cx, 3);
    assert!(gesture(cx));
    assert_eq!(stage(cx, &bar), Some(0));
}

#[gpui::test]
fn spinner_precedes_readback_and_can_be_cancelled(cx: &mut TestAppContext) {
    let (bar, cx) = start(cx);
    cx.update(|_, cx| cx.update_global::<PanelControl, _>(|c, _| c.capture_pending = true));
    cx.run_until_parked();
    assert_eq!(stage(cx, &bar), Some(1));
    assert!(!cx.update(|_, cx| bar.read(cx).qr.decoding));
    set_hidden(cx, false);
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.reading), None);
    capture(cx, Capture::Image(qr_image()));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
}

/// 読んでいる間は同じパネルをスピナーだけにし、読み終えたら結果へ変える。
#[gpui::test]
fn a_spinner_shows_while_decoding(cx: &mut TestAppContext) {
    let (bar, cx) = start(cx);
    release(cx, Capture::Image(qr_image()));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.reading), Some(2));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
    assert_eq!(stage(cx, &bar), Some(1));
    // 読み終えると、同じパネルを結果へ変える。
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.reading), None);
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), Some((2, false)));
    assert_eq!(stage(cx, &bar), Some(2));
    assert!(!commands(cx, 2).contains(&PanelCommand::Close));
}

/// ガイドは、1行の HUD に共通の見かけの大きさ（[`components::HUD_PX_PER_RAD`]）で見える。
#[test]
fn the_guide_looks_as_large_as_the_other_huds() {
    let px_per_rad = PX_PER_M * DISTANCE.hypot(HEIGHT);
    let ratio = px_per_rad / components::HUD_PX_PER_RAD;
    assert!((ratio - 1.0).abs() < 0.01, "{px_per_rad}");
}

/// ガイドの面は文言の幅に合わせ、アイコンの左と文言の右の余白をそろえる。
#[gpui::test]
fn the_guide_has_equal_side_margins(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| QrPanel::new(2, WeakEntity::new_invalid()));
    cx.simulate_resize(gpui::size(px(PANEL_PX.0 as f32), px(PANEL_PX.1 as f32)));
    let [card, mark, text] =
        ["qr-guide-card", "qr-guide-mark", "qr-guide"].map(|s| cx.debug_bounds(s).unwrap());
    let left = mark.left() + px(components::HUD_GAP) - card.left();
    let right = card.right() - text.right();
    assert!((left - right).abs() <= px(1.0), "{left} {right}");
    // 描いた幅を、次の段へ変わり始める幅として保持する。
    let width = view.read_with(cx, |v, _| v.width().0);
    assert!((px(width) - card.size.width).abs() < px(0.1), "{width}");
}

/// 段が変わると、前の内容をフェードアウトしてから新しい内容を出し、その間に面の幅を前の段の幅から新しい段の幅へ
/// 伸び縮みさせる。
#[gpui::test]
fn the_panel_resizes_between_stages(cx: &mut TestAppContext) {
    let (bar, cx) = start(cx);
    cx.update(|_, cx| cx.set_global(design::Motion::default()));
    drive::hold();
    let view = cx.update(|_, cx| bar.read(cx).qr.view.clone().unwrap().1.upgrade().unwrap());
    // このテストではガイドを描かないので、描いて測った幅の代わりを入れる。
    let guide_w = 592.0;
    cx.update(|_, cx| view.read(cx).guide_width.set(guide_w));
    release(cx, Capture::Image(qr_image()));
    // 変わり始め: 幅はガイドのまま、前の内容（ガイド）を残す。
    let (width, t, moving) = cx.update(|_, cx| view.read(cx).width());
    assert!(
        moving && t < 0.01 && (width - guide_w).abs() < 1.0,
        "{width} {t}"
    );
    assert!(cx.update(|_, cx| matches!(view.read(cx).previous, Some(Stage::Guide))));
    // 途中はガイドとスピナーの間の幅。
    let half = Motion::Move.duration_ms() / 2;
    drive::advance(std::time::Duration::from_millis(half));
    let (width, _, moving) = cx.update(|_, cx| view.read(cx).width());
    assert!(moving && READING_W < width && width < guide_w, "{width}");
    // 終わるとスピナーの幅。
    drive::advance(std::time::Duration::from_millis(half + 50));
    let (width, _, moving) = cx.update(|_, cx| view.read(cx).width());
    assert!(!moving && (width - READING_W).abs() < 0.01, "{width}");
}

/// 結果の内容（読めたか、切り抜いた画像があるか、画像のパネル）。
type DebugState = (Result<Vec<String>, Failure>, bool, Option<PanelId>);

/// 読めなかった結果を出し、そのビューを返す。
fn debug_result(cx: &mut TestAppContext) -> (gpui::Entity<QrPanel>, &mut VisualTestContext) {
    let (bar, cx) = start(cx);
    // 読めなかったときも見られる。
    let blank = MirrorImage {
        width: 64,
        height: 64,
        rgba: vec![255; 64 * 64 * 4],
    };
    capture(cx, Capture::Image(blank));
    let view = cx.update(|_, cx| bar.read(cx).qr.view.clone().unwrap().1.upgrade().unwrap());
    (view, cx)
}

fn debug_state(cx: &mut VisualTestContext, view: &gpui::Entity<QrPanel>) -> DebugState {
    cx.update(|_, cx| match &view.read(cx).stage {
        Stage::Result(s) => (s.outcome.clone(), s.image.is_some(), s.debug),
        _ => panic!("not a result"),
    })
}

fn spawn_count(cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| cx.global::<PanelControl>().spawns.len())
}

/// デバッグビルドでは、結果から切り抜いた画像を見られる（結果のパネルに付けたパネル。もう一度押すと閉じる）。リリース
/// ビルドでは画像を残さず、ボタンを押しても何も開かない。
#[gpui::test]
fn the_debug_button_shows_the_cropped_image(cx: &mut TestAppContext) {
    let (view, cx) = debug_result(cx);
    assert_eq!(
        debug_state(cx, &view),
        (Err(Failure::NotFound), cfg!(debug_assertions), None)
    );
    if !cfg!(debug_assertions) {
        view.update(cx, |v, cx| v.toggle_debug(cx));
        assert_eq!(spawn_count(cx), 0);
        return;
    }
    view.update(cx, |v, cx| v.toggle_debug(cx));
    assert_eq!(spawn_count(cx), 1);
    open_spawned(cx, 3);
    assert_eq!(debug_state(cx, &view).2, Some(3));
    view.update(cx, |v, cx| v.toggle_debug(cx));
    assert!(commands(cx, 3).contains(&PanelCommand::Close));
    assert_eq!(debug_state(cx, &view).2, None);
}

/// 開く前に二度押しても（同じ tick に両手で押したなど）、切り抜いた画像のパネルは1枚だけ要求する。要求が開けずに破棄
/// されたら、次に押せば再要求する。
#[cfg(debug_assertions)]
#[gpui::test]
fn the_debug_button_opens_one_image_until_it_opens(cx: &mut TestAppContext) {
    let (view, cx) = debug_result(cx);
    view.update(cx, |v, cx| v.toggle_debug(cx));
    view.update(cx, |v, cx| v.toggle_debug(cx));
    assert_eq!(spawn_count(cx), 1);
    // フレームループが開けずに捨てた（開いているパネルの数の上限など）。
    cx.update(|_, cx| cx.global_mut::<PanelControl>().spawns.clear());
    view.update(cx, |v, cx| v.toggle_debug(cx));
    assert_eq!(spawn_count(cx), 1);
    open_spawned(cx, 3);
    assert_eq!(debug_state(cx, &view).2, Some(3));
    // 開いた後に押すと閉じる（再要求しない）。
    view.update(cx, |v, cx| v.toggle_debug(cx));
    assert_eq!(spawn_count(cx), 0);
    assert!(commands(cx, 3).contains(&PanelCommand::Close));
}

/// 読み取り中にダッシュボードを開くと、やめる（枠を出さず、ガイドを閉じる）。
#[gpui::test]
fn opening_the_dashboard_stops_reading(cx: &mut TestAppContext) {
    let (bar, cx) = start(cx);
    set_hidden(cx, false);
    assert!(!gesture(cx));
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    // その後の写し取りは使わない（結果を出さない）。
    capture(cx, Capture::Image(qr_image()));
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
}

/// 枠の中を写し取れないランタイムでは、ボタンを出さない。
#[gpui::test]
fn the_button_needs_a_runtime_that_can_capture(cx: &mut TestAppContext) {
    let (_bar, cx) = cx.add_window_view(|_, cx| Dashboard::new(1, summon, summon, cx));
    redraw_bar(cx);
    assert!(cx.debug_bounds("dashboard-qr").is_none());
}

/// 読んでいる間に次の読み取りを始めたら、読んでいたパネルを閉じ、前の結果は出さない。
#[gpui::test]
fn a_late_result_of_an_earlier_round_is_dropped(cx: &mut TestAppContext) {
    let (bar, cx) = start(cx);
    release(cx, Capture::Image(qr_image()));
    bar.update(cx, |d, cx| d.start_qr(cx));
    cx.run_until_parked();
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    // 出すのは次のガイドだけ。
    assert_eq!(
        cx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        1
    );
    open_spawned(cx, 3);
    cx.run_until_parked();
    assert!(!commands(cx, 3).contains(&PanelCommand::Close));
    assert_eq!(stage(cx, &bar), Some(0));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
}

/// 結果を出している間に次の読み取りを始めたら、結果を閉じて新しいガイドを出す。
#[gpui::test]
fn the_next_round_closes_the_result(cx: &mut TestAppContext) {
    let (bar, cx) = start(cx);
    capture(cx, Capture::Image(qr_image()));
    bar.update(cx, |d, cx| d.start_qr(cx));
    cx.run_until_parked();
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
    open_spawned(cx, 3);
    assert_eq!(stage(cx, &bar), Some(0));
    assert!(gesture(cx));
}

/// 隠れる前に続けて押しても、ガイドは最後の回の1枚だけを残す。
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

/// 写し取りがダッシュボードの状態より先に届き、読み終える前にダッシュボードが開いていたら、読んでいたパネルを閉じ、
/// 結果を出さない。
#[gpui::test]
fn a_capture_released_while_reopening_the_dashboard_is_dropped(cx: &mut TestAppContext) {
    let (bar, cx) = start(cx);
    // 隠れたままの状態で写し取りが届き（読むのは別のスレッド）、続けてダッシュボードが開く。
    release(cx, Capture::Image(qr_image()));
    set_hidden(cx, false);
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
}

/// 読んでいる間にダッシュボードを開き、読み終える前に閉じ直しても、その回の結果は出さない。
#[gpui::test]
fn reopening_the_dashboard_while_decoding_drops_the_result(cx: &mut TestAppContext) {
    let (bar, cx) = start(cx);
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
    assert!(commands(cx, 2).contains(&PanelCommand::Close));
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
    assert_eq!(cx.update(|_, cx| bar.read(cx).qr.result), None);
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
        // フレームループは、同じフレームで `PanelControl` も書く（画面はこちらを監視する）。
        cx.default_global::<PanelControl>();
    });
    cx.run_until_parked();
}

/// 枠を出すとパネルを掴む音、伸ばすと刻み音（大きいほど高い）を、ガイドから鳴らす。放して写し取ると、同じパネルから
/// シャッター音を鳴らし（閉じない）、読み終えると読めたときのメロディーを鳴らす。枠の音では、両手が音と同じ比率の高さで振動する。
#[gpui::test]
fn the_frame_and_the_result_make_sounds(cx: &mut TestAppContext) {
    let (_bar, cx) = start(cx);
    take_commands(cx, 2);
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
    // 放して写し取ると、両手の間からシャッター音を鳴らす。
    cx.update(|_, cx| {
        cx.default_global::<ui::FrameGesture>().area = None;
        cx.default_global::<PanelControl>().capture_pending = true;
    });
    let (commands, felt) = take(cx);
    assert!(felt.is_some());
    assert_eq!(
        commands,
        [
            PanelCommand::LazyFollow(Some(
                LazyFollow::new(DISTANCE).at_height(HEIGHT).facing_head()
            )),
            PanelCommand::PlayAtPoint {
                sound: Sound::Wav(SHUTTER_SOUND),
                position: CENTER,
                pitch: 1.0,
                volume: 1.0
            }
        ]
    );
    cx.update(|_, cx| {
        cx.update_global::<PanelControl, _>(|c, _| {
            c.capture_pending = false;
            c.captures.push(Capture::Image(qr_image()));
        });
    });
    cx.run_until_parked();
    assert_eq!(
        take_commands(cx, 2),
        [PanelCommand::Play(Sound::Wav(SUCCESS_SOUND), false)]
    );
}
