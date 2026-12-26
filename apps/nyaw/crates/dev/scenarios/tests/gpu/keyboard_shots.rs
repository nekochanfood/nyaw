//! レビュー用のキーボードの記録。本番の描画ループで、OS の配列（`XKB_DEFAULT_LAYOUT`・`XKB_DEFAULT_VARIANT`）の
//! キーボードを3種類の大きさで描いた画像と、6角形の Enter なら右端をいちばん伸ばした画像、Shift を押して主字と
//! 補助の字が入れ替わるアニメーション（押す・固定・離す）の連番画像（60fps）を `target/tmp` に書き出す。`KEYBOARD_SHOTS_THEME`
//! （`light` か `dark`）を指定すると、そのテーマで撮り、名前の後ろにテーマを付ける。
//!
//! Wayland ではコンポジターの配列が優先されるため、撮りたい配列は先にコンポジター側で選んでおく。そのときの
//! `XKB_DEFAULT_LAYOUT`・`XKB_DEFAULT_VARIANT` は配列を選ぶ指定ではなく、アプリが受け取った配列が意図した配列と
//! 一致するかを照合する指定になる（違えば失敗する）。
//!
//! `cargo test -p scenarios --test gpu -- --ignored keyboard_shots`
use crate::{
    common,
    keyboard::{on_app, on_app_within, save, wait},
};

use common::SharedMock;
use kernel::{
    Kernel, VrBackend,
    subsystems::keyboard::{KeyboardType, Latch},
};
use std::{
    process::ExitCode,
    sync::{
        Arc, Mutex,
        mpsc::{Sender, channel},
    },
    time::{Duration, Instant},
};
use ui::{PanelControl, PanelSpec};

/// キーボードのパネルのオーバーレイの番号（ルート・キーボードのテスト画面・キーボード）。
const KEYBOARD: usize = 2;
/// キーの外側の余白（パネルの余白とカードの余白。px）。
const INSET: f32 = design::components::PANEL_MARGIN + design::spacing::LG;
const UNIT: f32 = 64.;

/// 種類と右端の伸びでのパネルの解像度。
fn resolution(kind: KeyboardType, stretch: f32) -> (u32, u32) {
    (
        ((kind.width() + stretch) * UNIT + 2. * INSET).ceil() as u32,
        (kind.height() * UNIT + 2. * INSET).ceil() as u32,
    )
}

/// キーを描画した画像か。左上の Esc の中ほど（キーの色）が、カードの上の余白（キーボードの背景色）と違う。
pub(crate) fn keys_drawn(texture: &kernel::vr::mock::MockTexture) -> bool {
    let key = texture.pixel((INSET + 0.5 * UNIT) as u32, (INSET + 0.5 * UNIT) as u32);
    let deck = texture.pixel(
        texture.width / 2,
        (design::components::PANEL_MARGIN + design::spacing::LG / 2.) as u32,
    );
    key.iter().zip(deck).any(|(a, b)| a.abs_diff(b) > 8)
}

/// `prepare` を済ませてからキーボードを再描画させ、その画像が届くのを待つ。再描画を要求する呼び出しの中で、それまでに
/// 描画を開始した画像の数を読むため、要求前に描画した古い画像で済ませることはない。画像が変わらず転送を省略した描画も、届いたと分かる。
fn redraw(
    remote: &Sender<ui::Remote>,
    what: &str,
    prepare: impl FnOnce(&mut gpui::App) + Send + 'static,
) {
    redraw_then(remote, what, draw_deadline(), prepare, |_| ());
}

/// 再描画を要求してから、その画像が届くまでの期限。
fn draw_deadline() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

/// [`redraw`] と同じく再描画させ、画像が届いたと分かった UI の呼び出しの中で `take` を呼び、その返り値を返す。`take` の
/// 返り値にも、再描画と同じ期限 `deadline` を当てる。
fn redraw_then<T: Send + 'static>(
    remote: &Sender<ui::Remote>,
    what: &str,
    deadline: Instant,
    prepare: impl FnOnce(&mut gpui::App) + Send + 'static,
    take: impl Fn(&mut gpui::App) -> T + Clone + Send + 'static,
) -> T {
    // 期限は再描画を要求する前から計測し、要求呼び出しの応答も、届いたと分かった問い合わせの応答も残り時間しか待たない
    // （期限を過ぎて届いたフレームは使わない）。
    let drawn = on_app_within(remote, deadline, move |cx| {
        prepare(cx);
        let state = cx
            .default_global::<PanelControl>()
            .panels
            .entry(KEYBOARD)
            .or_default();
        state.redraw = true;
        let drawn = state.drawn;
        cx.refresh_windows();
        drawn
    })
    .unwrap_or_else(|| panic!("{what}: the redraw request was not answered in time"));
    loop {
        let take = take.clone();
        let answer = on_app_within(remote, deadline, move |cx| {
            let received = cx
                .default_global::<PanelControl>()
                .panels
                .get(&KEYBOARD)
                .map_or(0, |state| state.received);
            (received > drawn).then(|| take(cx))
        });
        assert!(
            answer.is_some() && Instant::now() < deadline,
            "{what}: the keyboard was not drawn in time"
        );
        if let Some(Some(taken)) = answer {
            return taken;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// [`redraw`] と同じく再描画させ、その描画の画像が届くのを待って、キーボードのテクスチャーを写して返す。要求前と写すときの
/// 両方で、キーボードが `layout` を世代 `generation` のまま表示していることを確認する。写すときの確認とコピーは、描画
/// ループと同じ UI スレッドの1回の呼び出しで行うため、確認してから写すまでに別の配列の画像が転送されることはない。
/// 途中で別の配列に替わって戻っても世代は戻らないため、別の配列の画像をこの配列の名前で残さない。
fn redraw_in(
    remote: &Sender<ui::Remote>,
    observer: &Arc<Mutex<kernel::vr::mock::MockBackend>>,
    (layout, generation): &((String, String), (u64, u64)),
    what: &str,
    deadline: Instant,
    prepare: impl FnOnce(&mut gpui::App) + Send + 'static,
) -> kernel::vr::mock::MockTexture {
    let want = (Some(layout.clone()), Some(*generation));
    let shown = on_app_within(remote, deadline, |cx| {
        (shown_layout(cx), ui::keyboard::shown_generation(cx))
    });
    assert!(
        shown.is_some() && Instant::now() < deadline,
        "{what}: the keyboard did not answer in time (before drawing)"
    );
    assert_eq!(
        shown.unwrap(),
        want,
        "{what}: the keyboard changed its layout (before drawing)"
    );
    let observer = observer.clone();
    let (shown, texture) = redraw_then(remote, what, deadline, prepare, move |cx| {
        let shown = (shown_layout(cx), ui::keyboard::shown_generation(cx));
        let m = observer.lock().unwrap();
        (shown, m.overlays[KEYBOARD].texture.clone())
    });
    assert_eq!(
        shown, want,
        "{what}: the keyboard changed its layout (after drawing)"
    );
    texture.expect("the keyboard has a texture")
}

/// 表示中の（読み込みの済んだ）キーボードの配列（配列名とバリアント）。
fn shown_layout(cx: &mut gpui::App) -> Option<(String, String)> {
    ui::keyboard::shown_keyboard(cx, |k| (k.layout.name.clone(), k.layout.variant.clone()))
}

/// キーボードが `want` の配列を表示するまで、`within` の間だけ待つ。問い合わせの応答も残り時間しか待たず、応答が届いた
/// 時刻でも期限を確認する（期限を過ぎて届いた一致は使わない）。間に合わなければ、最後に見えた配列を返す。
fn wait_for_layout(
    remote: &Sender<ui::Remote>,
    want: &(String, String),
    within: Duration,
) -> Result<(), Option<(String, String)>> {
    let deadline = Instant::now() + within;
    let mut shown = None;
    loop {
        let answer = on_app_within(remote, deadline, shown_layout);
        if Instant::now() >= deadline {
            return Err(answer.flatten().or(shown));
        }
        if let Some(answer) = answer {
            if answer.as_ref() == Some(want) {
                return Ok(());
            }
            shown = answer;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// キーボードが従う OS の配列（Wayland ではコンポジターの配列）を受け取り、キーボードがそれを読み込み終えるのを待って、
/// その配列を返す。キーボードは US 配列で始まるため、OS の配列を受け取る前の US 配列を読み込み終えた配列と取り違えない
/// よう、受け取るまで（最大3秒）待つ。OS の配列が分からなければ `None`（キーボードは US 配列のまま、打てない）。
/// `XKB_DEFAULT_LAYOUT` で要求した配列と違えば、名前と内容が食い違わないよう失敗にする。
fn os_layout(remote: &Sender<ui::Remote>) -> Option<(String, String)> {
    // OS の配列を受け取るまでは、問い合わせの応答も3秒の残りしか待たず、応答が届いた時刻でも期限を確認する。
    let deadline = Instant::now() + Duration::from_secs(3);
    let layout = loop {
        let system = on_app_within(remote, deadline, |cx| {
            ui::keyboard::system_keyboard(cx).layout
        })
        .filter(|_| Instant::now() < deadline);
        match system {
            Some(Some(layout)) => break Some(layout),
            _ if Instant::now() >= deadline => break None,
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    // 受け取った配列（受け取れなければ US 配列）を読み込み終えるのは、別に待つ。
    let want = layout.clone().unwrap_or_else(us);
    if let Err(shown) = wait_for_layout(remote, &want, Duration::from_secs(10)) {
        panic!("the keyboard never loaded the OS layout {layout:?} (shows {shown:?})");
    }
    // 検出側と同じく、複数の配列（`us,jp`）は先頭の配列と同じ位置のバリアントを使い、空の指定は指定なしとする。
    if let Ok(names) = std::env::var("XKB_DEFAULT_LAYOUT")
        && let Some(name) = names
            .split(',')
            .next()
            .map(str::trim)
            .filter(|n| !n.is_empty())
    {
        let variants = std::env::var("XKB_DEFAULT_VARIANT").unwrap_or_default();
        let variant = variants.split(',').next().unwrap_or("").trim();
        assert_eq!(
            Some((name.to_owned(), variant.to_owned())),
            layout,
            "the desktop uses another layout than XKB_DEFAULT_LAYOUT / XKB_DEFAULT_VARIANT asked for"
        );
    }
    layout
}

/// `target/tmp` にある、タグ `tag` のアニメーションフレーム（`keyboard-swap-{tag}-start.bmp` と `keyboard-swap-{tag}-0000.bmp` の
/// 連番）を消す。別のタグ（`us` に対する `us-dark` など）のフレームは残す。
fn forget_swap_frames(tag: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/tmp");
    let prefix = format!("keyboard-swap-{tag}-");
    // 一覧を読めなければ、古いフレームが残ったまま撮らないよう失敗にする（出力先がまだ無いだけなら消すものも無い）。
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => panic!("cannot list {}: {error}", dir.display()),
    };
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| panic!("cannot list {}: {error}", dir.display()));
        let name = entry.file_name();
        let Some(rest) = name.to_str().and_then(|n| n.strip_prefix(&prefix)) else {
            continue;
        };
        let frame = rest.strip_suffix(".bmp").is_some_and(|n| {
            n == "start" || (n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()))
        });
        if frame {
            std::fs::remove_file(entry.path()).unwrap();
        }
    }
}

/// `target/tmp` の、タグ `tag` の撮影ロックを掛ける（別のプロセスが掛けていれば外れるまで待つ）。返したファイルを閉じる
/// （ドロップする）か、プロセスが終わると外れる。
fn lock_tag(tag: &str) -> std::fs::File {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/tmp");
    std::fs::create_dir_all(&dir)
        .unwrap_or_else(|error| panic!("cannot create {}: {error}", dir.display()));
    let path = dir.join(format!("keyboard-shots-{tag}.lock"));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()));
    if file.try_lock().is_err() {
        println!("keyboard_shots: waiting for another run shooting {tag}");
        file.lock()
            .unwrap_or_else(|error| panic!("cannot lock {}: {error}", path.display()));
    }
    file
}

/// OS の配列が分からないときにキーボードが見せる US 配列。
fn us() -> (String, String) {
    ("us".into(), String::new())
}

/// 画像の名前に使う、配列（とバリアント）とテーマのタグ。英数字と `-`・`_` 以外（`/` や `..` など）は `_` にし、
/// `target/tmp` の外に書かない。
fn file_tag((name, variant): &(String, String), theme: Option<preferences::ThemeChoice>) -> String {
    let mut tag = name.clone();
    if !variant.is_empty() {
        tag = format!("{tag}-{variant}");
    }
    match theme {
        Some(preferences::ThemeChoice::Light) => tag.push_str("-light"),
        Some(preferences::ThemeChoice::Dark) => tag.push_str("-dark"),
        _ => {}
    }
    tag.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn set(remote: &Sender<ui::Remote>, kind: KeyboardType, stretch: f32) {
    on_app(remote, move |cx| {
        let current = &mut cx.default_global::<preferences::State>().current;
        current.keyboard = kind;
        current.enter_stretch = stretch;
        cx.default_global::<PanelControl>()
            .panels
            .entry(KEYBOARD)
            .or_default()
            .redraw = true;
        cx.refresh_windows();
    });
}

pub fn main() -> ExitCode {
    if !common::should_run("keyboard_shots") {
        return ExitCode::SUCCESS;
    }
    let theme = std::env::var("KEYBOARD_SHOTS_THEME")
        .ok()
        .map(|t| match t.as_str() {
            "light" => preferences::ThemeChoice::Light,
            "dark" => preferences::ThemeChoice::Dark,
            other => panic!("KEYBOARD_SHOTS_THEME must be light or dark, not {other}"),
        });
    let mock = SharedMock::default();
    let observer = mock.0.clone();
    let mut config = kernel::Config::default();
    config.kernel.pointer_mode = Some(kernel::PointerMode::Mouse);
    config.overlay.pointer_smoothing = Some(0.);
    let kernel = Kernel::with_backend(Box::new(mock.clone()) as Box<dyn VrBackend>, config);
    let panels = vec![
        PanelSpec::root(
            kernel::Pose::new(common::PANEL_POS, Default::default()),
            |id, _, _| testing::Testing::new(id),
        )
        .sized(testing::TESTING_SIZE, testing::TESTING_PX)
        .without_nav_bar(),
    ];
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let out = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            std::thread::sleep(Duration::from_secs(1));
            on_app(&remote, move |cx| {
                if let Some(theme) = theme {
                    preferences::set(preferences::Preference::Theme(theme), cx);
                }
                cx.default_global::<PanelControl>()
                    .spawns
                    .push(testing::KeyboardTest::spec(0).without_nav_bar());
            });
            wait("test panel", || {
                observer
                    .lock()
                    .unwrap()
                    .overlays
                    .get(1)
                    .is_some_and(|p| p.texture.is_some())
            });
            on_app(&remote, |cx| {
                ui::keyboard::show_keyboard(1, ui::keyboard::KeyboardMode::Persistent, cx)
            });
            // テーマを切り替えたなら、色が移り終わるのを待つ。問い合わせの応答も10秒の期限の残りしか待たず、期限を
            // 過ぎて届いた「移り終わった」は使わない。
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let fading = on_app_within(&remote, deadline, |cx| design::Theme::fading(cx));
                assert!(
                    fading.is_some() && Instant::now() < deadline,
                    "keyboard scenario timed out: theme"
                );
                if fading == Some(false) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let os = os_layout(&remote);
            let layout = os.clone().unwrap_or_else(us);
            // 写す間に配列をリロードしていないことを、読み込みの世代で確認する。
            let shown = (
                layout.clone(),
                on_app(&remote, |cx| ui::keyboard::shown_generation(cx))
                    .expect("the keyboard is shown"),
            );
            let tag = file_tag(&layout, theme);
            // 同じタグで撮る別のプロセスとは、静止画から連番の書き終わりまで順に撮る（同じ名前のファイルを消し合い、
            // 書き合わないように）。タグごとのロックは、プロセスが終われば外れる。
            let _shooting = lock_tag(&tag);
            let size = || {
                observer
                    .lock()
                    .unwrap()
                    .overlays
                    .get(KEYBOARD)
                    .and_then(|p| p.texture.as_ref())
                    .map(|t| (t.width, t.height))
            };
            let shoot = |kind: KeyboardType, stretch: f32, name: &str| -> bool {
                set(&remote, kind, stretch);
                let want = resolution(kind, stretch);
                let deadline = Instant::now() + Duration::from_secs(3);
                // 期限を過ぎてから初めて合った大きさは使わない。
                loop {
                    let now = size();
                    if Instant::now() > deadline {
                        return false;
                    }
                    if now == Some(want) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                // 大きさは配列を読み込む前から決まるため、OS の配列を読み込み終えた（リロードしていない）ことを
                // 確認し、その後に描画した画像が届くのを待つ。
                if let Err(shown) = wait_for_layout(&remote, &layout, Duration::from_secs(10)) {
                    panic!("{name}: the keyboard does not show {layout:?} (shows {shown:?})");
                }
                redraw(&remote, name, |_| {});
                // 左上の Esc の中ほどがキーの色になり、キーボードの背景（カードの上の余白）の色と違えば描画できている。
                // 色やサイズのアニメーションが済むよう、描画した画像が0.6秒変わらなくなるまで待って写す。この待ちの期限は、
                // サイズ待ちとは別に、再描画した画像が届いてから数える。
                let settle = Instant::now() + Duration::from_secs(5);
                let mut last: Option<(Vec<u8>, Instant)> = None;
                loop {
                    let still = {
                        let m = observer.lock().unwrap();
                        let texture = m.overlays[KEYBOARD].texture.as_ref().unwrap();
                        if (texture.width, texture.height) == want && keys_drawn(texture) {
                            match &last {
                                Some((rgba, since)) if *rgba == texture.rgba => {
                                    since.elapsed() >= Duration::from_millis(600)
                                }
                                _ => {
                                    last = Some((texture.rgba.clone(), Instant::now()));
                                    false
                                }
                            }
                        } else {
                            last = None;
                            false
                        }
                    };
                    if still {
                        // OS の配列が遅れて届くと、撮る間に配列が替わりうる。その配列のまま再描画した画像も同じなら、
                        // 確認した配列の画像（替わっていれば失敗にし、別の配列の画像をこの配列の名前で残さない）。再描画の
                        // 期限にも、この待ちの期限を当てる。
                        let texture = redraw_in(&remote, &observer, &shown, name, settle, |_| {});
                        if last.as_ref().is_some_and(|(rgba, _)| *rgba == texture.rgba) {
                            save(&texture, name);
                            return true;
                        }
                        last = None;
                    }
                    assert!(
                        Instant::now() < settle,
                        "{name}: the keys were never drawn"
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            for (kind, label) in [
                (KeyboardType::Compact, "compact"),
                (KeyboardType::Tenkeyless, "tenkeyless"),
                (KeyboardType::Full, "full"),
            ] {
                assert!(
                    shoot(kind, 0., &format!("keyboard-{tag}-{label}.bmp")),
                    "{label}: the panel never became {:?} (now {:?})",
                    resolution(kind, 0.),
                    size()
                );
            }
            // 6角形の Enter の配列だけが、右端を伸ばすと広がる。
            let max = preferences::ENTER_STRETCH_MAX;
            let stepped = on_app(&remote, |cx| {
                ui::keyboard::shown_keyboard(cx, |k| k.stepped_enter())
            })
            .expect("the keyboard is loaded");
            if stepped {
                assert!(
                    shoot(
                        KeyboardType::Tenkeyless,
                        max,
                        &format!("keyboard-{tag}-tenkeyless-stretched.bmp"),
                    ),
                    "stretched: the panel never became {:?} (now {:?})",
                    resolution(KeyboardType::Tenkeyless, max),
                    size()
                );
            }
            println!("keyboard_shots: {tag} stretched: {stepped}");
            // 前回このタグで撮ったアニメーションのフレームを消す（撮らない実行や、フレーム数が減った実行に古いフレームを混ぜない）。
            forget_swap_frames(&tag);
            // OS の配列が分からなければ、キーボードはキーを受け付けない（押した字が OS の配列とずれるため）。
            // Shift を押しても変わらないため、アニメーションは撮らない。待つ期限を過ぎてから OS が表示中と同じ配列を通知した
            // （US 配列のままリロードしない）なら打てるため、ここでリロードする。
            let late = os.is_none()
                && on_app(&remote, |cx| ui::keyboard::system_keyboard(cx).layout)
                    .is_some_and(|late| late == layout);
            if late {
                // キーボードは 100ms ごとに OS の配列を読むので、それを読んで打てるようになるまで待つ。
                std::thread::sleep(Duration::from_millis(300));
            }
            if os.is_none() && !late {
                println!("keyboard_shots: {tag} the OS layout is unknown, so the keyboard does not type; no Shift recording");
                return;
            }

            // アニメーション: コンパクトで左の Shift を3回押す（次の1打だけ → 固定 → 解除）。
            assert!(shoot(
                KeyboardType::Compact,
                0.,
                &format!("keyboard-swap-{tag}-start.bmp")
            ));
            let (w, h) = resolution(KeyboardType::Compact, 0.);
            let (pose, width_m) = {
                let m = observer.lock().unwrap();
                (m.overlays[KEYBOARD].pose, m.overlays[KEYBOARD].width_m)
            };
            // 左の Shift（AB 段の左端）の中。
            let (x, y) = (INSET + 0.6 * UNIT, INSET + 4.5 * UNIT);
            let key = pose.transform_point(kernel::vr::Vec3::new(
                (x / w as f32 - 0.5) * width_m,
                (0.5 - y / h as f32) * h as f32 / w as f32 * width_m,
                0.,
            ));
            let mut hand = common::Vr::new(mock);
            hand.aim.orientation = kernel::vr::Quat::from_rotation_arc(
                kernel::vr::Vec3::NEG_Z,
                (key - hand.aim.position).normalize(),
            );
            hand.send();
            // ホバーの色の変化が終わるまで待つ。
            std::thread::sleep(Duration::from_millis(700));
            // 描画の速さ（ソフトウェアの GPU では遅い）に左右されない動画にするため、アニメーションの時計を止め、
            // 1フレーム（1/60秒）ずつ進めては、その時刻の描画を待って写す。
            on_app(&remote, |_| design::drive::hold());
            let mut frames: Vec<Vec<u8>> = Vec::new();
            // 時計を1フレーム進めて再描画させ、その描画の画像が届くのを待って写す（届かなければフレーム番号で失敗にする）。
            // 各フレームが撮っている配列の画像であることも確認する（録る間に配列が替わって戻っても、混ざらない）。
            let step = |frames: &mut Vec<Vec<u8>>| {
                let what = format!("frame {}", frames.len());
                let texture = redraw_in(&remote, &observer, &shown, &what, draw_deadline(), |_| {
                    design::drive::advance(Duration::from_micros(16_667));
                });
                frames.push(texture.rgba);
            };
            // 押す・離すは実時間で読まれる（止めた時計は進まない）。押したら Shift がその状態（`want`）に変わるのを待って
            // から離す（読まれる前に離すと、押したことが届かない）。
            let click = |hand: &mut common::Vr, want: Latch| {
                hand.set("trigger/value", 1.);
                // 問い合わせの応答も残り時間しか待たず、応答が届いた時刻でも期限を確認する。
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    let latch = on_app_within(&remote, deadline, |cx| {
                        ui::keyboard::shown_keyboard(cx, |k| k.latch(k.code("LFSH").unwrap()))
                    });
                    assert!(
                        latch.is_some() && Instant::now() < deadline,
                        "Shift never became {want:?} (now {latch:?})"
                    );
                    if latch.flatten() == Some(want) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                // 離したことは、続く `step` の描画で読まれる（フレームは入力を読んでから描画する）。`step` はその描画の画像が
                // 届くのを待つので、次に押すまでに離したことが届いている。
                hand.set("trigger/value", 0.);
            };
            // 0.4 秒待ってから Shift（入れ替わる）、0.8 秒後にもう一度（固定。点が点く）、0.8 秒後にもう一度（解除。戻る）。
            for _ in 0..24 {
                step(&mut frames);
            }
            for want in [Latch::Once, Latch::Locked, Latch::Off] {
                click(&mut hand, want);
                for _ in 0..48 {
                    step(&mut frames);
                }
            }
            println!("keyboard_shots: {} frames", frames.len());
            for (i, rgba) in frames.into_iter().enumerate() {
                let texture = kernel::vr::mock::MockTexture {
                    width: w,
                    height: h,
                    rgba,
                };
                save(&texture, &format!("keyboard-swap-{tag}-{i:04}.bmp"));
            }
        }))
        .is_ok();
        *out.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    ui::run_with(
        kernel,
        panels,
        None,
        ui::Hooks {
            remote: Some(rx),
            ..Default::default()
        },
    );
    common::exit_code("keyboard_shots", &result)
}
