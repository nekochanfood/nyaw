use super::*;
use crate::test_util::*;
use gpui::AnyView;
use std::path::Path;

/// ページをウィンドウに出すためのコンテナ。
struct Host(AnyView);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.clone()
    }
}

/// 同梱の再生中の画面のプラグイン（`apps/nyaw/plugins/extras/now-playing`）。`nyaw.media` から、ダッシュボードが入れた
/// [`MediaWindows`] でアプリのウィンドウを探して開く。
const NOW_PLAYING: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../plugins/extras/now-playing"
);

/// 再生中の画面のページを、ウィンドウの一覧 `windows` で開く（パネル2）。
fn open(
    cx: &mut TestAppContext,
    media: media::NowPlaying,
    windows: Vec<Source>,
) -> &mut VisualTestContext {
    let (_, cx) = cx.add_window_view(move |window, cx| {
        cx.default_global::<PanelControl>().media = Some(Arc::new(media));
        plugins::load_now(Path::new(NOW_PLAYING), plugins::Source::Bundled, cx);
        plugins::set_media_apps(
            MediaWindows::new(WeakEntity::new_invalid(), 1).with_sources(windows),
            cx,
        );
        let spec = plugins::page_spec(
            1,
            "net.chanfoo.nyaw.extras.now-playing".into(),
            NOW_PLAYING.into(),
            "Now playing".into(),
            |_, _| {},
        );
        Host(spec.build(2, window, cx))
    });
    cx.run_until_parked();
    cx
}

/// 再生中の画面: 曲名と再生位置を出し、操作のボタンとシークバーはカーネルへの要求を出す。プレイヤーが受け付けない操作
/// （前へ）は送らない。
#[gpui::test]
fn now_playing_shows_the_song_and_sends_commands(cx: &mut TestAppContext) {
    let cx = open(cx, (*playing()).clone(), Vec::new());
    let error = cx.update(|_, cx| plugins::list(cx)[0].error.clone());
    assert_eq!(error, None);
    assert!(cx.debug_bounds("now-playing-title").is_some());
    assert!(cx.debug_bounds("now-playing-position").is_some());
    click(cx, "now-playing-play-pause");
    click(cx, "now-playing-next");
    click(cx, "now-playing-previous");
    assert_eq!(
        take_requests(cx),
        [
            Request::Media(playing().session.clone(), media::Command::PlayPause),
            Request::Media(playing().session.clone(), media::Command::Next),
        ]
    );
    // シークバーの右端の近くを押すと、曲の終わりの近くへシークする。
    let bar = cx.debug_bounds("now-playing-seek").unwrap();
    cx.simulate_click(
        gpui::point(bar.right() - px(1.0), bar.center().y),
        Modifiers::none(),
    );
    cx.run_until_parked();
    let last = take_requests(cx).pop();
    assert!(
        matches!(last, Some(Request::Media(_, media::Command::Seek(d))) if d > Duration::from_secs(190)),
        "{last:?}"
    );
    // セッションが1つなら、メディアの切り替えは出さない。
    assert!(cx.debug_bounds("now-playing-next-media").is_none());
}

/// シークバーは、動かしている間は位置を見せるだけで、離したときに1回だけシークする。つかんだだけならシークしない。
#[gpui::test]
fn the_seek_bar_can_be_dragged(cx: &mut TestAppContext) {
    use gpui::MouseButton::Left;
    let cx = open(cx, (*playing()).clone(), Vec::new());
    let bar = cx.debug_bounds("now-playing-seek").unwrap();
    let at = |t: f32| gpui::point(bar.left() + bar.size.width * t, bar.center().y);
    assert!(cx.debug_bounds("now-playing-seek-handle").is_none());
    cx.simulate_mouse_move(at(0.9), None, Modifiers::none());
    cx.run_until_parked();
    redraw_bar(cx);
    let handle = cx.debug_bounds("now-playing-seek-handle").unwrap().center();
    cx.simulate_mouse_down(handle, Left, Modifiers::none());
    cx.simulate_mouse_up(handle, Left, Modifiers::none());
    assert_eq!(take_requests(cx), []);
    cx.simulate_mouse_down(handle, Left, Modifiers::none());
    for t in [0.6, 0.7, 0.5] {
        cx.simulate_mouse_move(at(t), Left, Modifiers::none());
        cx.run_until_parked();
    }
    assert_eq!(take_requests(cx), [], "離すまで送らない");
    // 動かしている間に再生位置の報告が飛んでも、選んでいる位置に留まる。
    let mut jumped = (*playing()).clone();
    jumped.position += Duration::from_secs(5);
    let started = handle.x + bar.size.width * (5.0 / 200.0);
    cx.update(|_, cx| cx.default_global::<PanelControl>().media = Some(jumped.into()));
    cx.run_until_parked();
    cx.simulate_mouse_up(at(0.5), Left, Modifiers::none());
    cx.run_until_parked();
    redraw_bar(cx);
    let half = playing().duration.unwrap() / 2;
    let sent = take_requests(cx);
    assert!(
        matches!(sent[..], [Request::Media(_, media::Command::Seek(to))] if to.abs_diff(half) < Duration::from_secs(1)),
        "{sent:?}"
    );
    // 再生位置に反映されるまでは、離した位置に留まる。反映されなければ、今の再生位置に戻る。
    let shown = |cx: &mut VisualTestContext| {
        redraw_bar(cx);
        cx.debug_bounds("now-playing-seek-handle")
            .unwrap()
            .center()
            .x
    };
    assert!((shown(cx) - at(0.5).x).abs() < px(2.0));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!((shown(cx) - started).abs() < px(2.0));
}

/// 手首の時計の画面は、メディアがある間だけ並び、ボタンはカーネルへの要求を出す。プレイヤーが受け付けない操作（前へ）は
/// 送らない。
#[gpui::test]
fn the_wrist_screen_is_listed_while_media_exists(cx: &mut TestAppContext) {
    const SCREEN: &str = "net.chanfoo.nyaw.extras.now-playing/now-playing";
    struct Dial;
    impl Render for Dial {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            plugins::screen(SCREEN, 3, plugins::FACE_SIZE, cx).unwrap()
        }
    }
    cx.update(|cx| {
        cx.default_global::<PanelControl>();
        plugins::load_now(Path::new(NOW_PLAYING), plugins::Source::Bundled, cx);
        assert!(plugins::screens(cx).is_empty(), "メディアが無い");
    });
    cx.run_until_parked();
    cx.update(|cx| cx.default_global::<PanelControl>().media = Some(playing()));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| plugins::screens(cx)), [SCREEN]);
    let (_, cx) = cx.add_window_view(|_, _| Dial);
    cx.run_until_parked();
    assert!(cx.debug_bounds("wrist-title").is_some());
    for id in ["wrist-previous", "wrist-play-pause", "wrist-next"] {
        click(cx, id);
    }
    let send = |command| Request::Media(playing().session.clone(), command);
    assert_eq!(
        take_requests(cx),
        [send(media::Command::PlayPause), send(media::Command::Next)]
    );
    cx.update(|_, cx| cx.default_global::<PanelControl>().media = None);
    cx.run_until_parked();
    assert!(cx.update(|_, cx| plugins::screens(cx)).is_empty());
}

/// メディアのセッションが複数あれば、右上の前後のボタンで切り替える。
#[gpui::test]
fn media_switch_shows_only_with_several_sessions(cx: &mut TestAppContext) {
    let mut m = (*playing()).clone();
    m.sessions = 2;
    let cx = open(cx, m, Vec::new());
    click(cx, "now-playing-previous-media");
    click(cx, "now-playing-next-media");
    assert_eq!(
        take_requests(cx),
        [
            Request::Media(playing().session.clone(), media::Command::Switch(false)),
            Request::Media(playing().session.clone(), media::Command::Switch(true)),
        ]
    );
}

/// アプリのウィンドウがあれば、アプリのボタンでそのミラーリングを開く。
#[gpui::test]
fn the_app_button_mirrors_the_app_window(cx: &mut TestAppContext) {
    let window = Source::test_window("Spotify Premium", "Spotify.exe", 7);
    let cx = open(cx, (*playing()).clone(), vec![window]);
    click(cx, "now-playing-app");
    let spawns = cx.update(|_, cx| cx.default_global::<PanelControl>().spawns.len());
    assert_eq!(spawns, 1, "配信のパネルを開く");
    assert_eq!(take_requests(cx), []);
}

/// ウィンドウが無く、プレイヤーに前面化も要求できなければ、アプリのボタンは押せない。
#[gpui::test]
fn unavailable_app_window_is_not_clickable(cx: &mut TestAppContext) {
    let cx = open(cx, (*playing()).clone(), Vec::new());
    click(cx, "now-playing-app");
    let spawns = cx.update(|_, cx| cx.default_global::<PanelControl>().spawns.len());
    assert_eq!(spawns, 0);
    assert_eq!(take_requests(cx), []);
}

/// 何も再生していなければ、そう出す。
#[gpui::test]
fn nothing_playing_says_so(cx: &mut TestAppContext) {
    let cx = open(cx, (*playing()).clone(), Vec::new());
    cx.update(|window, cx| {
        cx.default_global::<PanelControl>().media = None;
        window.refresh();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("now-playing-title").is_none());
}

/// ウィンドウが無くても、プレイヤーに前面化を要求できれば、アプリのボタンで要求する。
#[gpui::test]
fn the_app_button_raises_the_player_without_a_window(cx: &mut TestAppContext) {
    let mut m = (*playing()).clone();
    m.controls.raise = true;
    let cx = open(cx, m, Vec::new());
    click(cx, "now-playing-app");
    assert_eq!(
        take_requests(cx),
        [Request::Media(
            playing().session.clone(),
            media::Command::Raise
        )]
    );
}

/// コンポーネントに渡せる長さを超える曲名でも切り詰めて表示し、プラグインは停止しない（文字の途中では切らない）。
#[gpui::test]
fn very_long_titles_are_clipped(cx: &mut TestAppContext) {
    let mut m = (*playing()).clone();
    m.title = "あ".repeat(3000);
    m.artist = "x".repeat(5000);
    let cx = open(cx, m, Vec::new());
    let error = cx.update(|_, cx| plugins::list(cx)[0].error.clone());
    assert_eq!(error, None);
    assert!(cx.debug_bounds("now-playing-title").is_some());
}

/// 押したページが、一覧を待つ間に閉じていたら開かない。
#[gpui::test]
fn a_closed_page_does_not_open_the_app(cx: &mut TestAppContext) {
    let window = Source::test_window("Spotify Premium", "Spotify.exe", 7);
    let cx = open(cx, (*playing()).clone(), vec![window]);
    cx.update(|_, cx| {
        panels_closed(cx, true);
        let window = Source::test_window("Spotify Premium", "Spotify.exe", 7);
        let apps = MediaWindows::new(WeakEntity::new_invalid(), 1).with_sources(vec![window]);
        apps.windows.borrow_mut().open = Some(Some(2));
        apps.opened(cx);
        assert!(cx.default_global::<PanelControl>().spawns.is_empty());
        // 開いたままなら開く。
        panels_closed(cx, false);
        apps.windows.borrow_mut().open = Some(Some(2));
        apps.opened(cx);
        assert_eq!(cx.default_global::<PanelControl>().spawns.len(), 1);
    });
}

/// 押した後に届いた一覧で開くかを決める。一覧を取得できなければ前の一覧では開かず、同じ名前の画面（ウィンドウでないもの）も
/// 開かない。
#[gpui::test]
fn the_app_opens_from_the_list_that_arrived(cx: &mut TestAppContext) {
    let window = Source::test_window("Spotify Premium", "Spotify.exe", 7);
    let mut screen = window.clone();
    screen.kind = SourceKind::Screen;
    cx.update(|cx| {
        cx.default_global::<PanelControl>().media = Some(playing());
        for (result, spawns) in [
            (Err(kernel::desktop::Error("no display".into())), 0),
            (Ok(vec![screen]), 0),
            (Ok(vec![window.clone()]), 1),
        ] {
            let apps =
                MediaWindows::new(WeakEntity::new_invalid(), 1).with_sources(vec![window.clone()]);
            {
                let mut w = apps.windows.borrow_mut();
                (w.pending, w.open) = (true, Some(None));
            }
            apps.received(result.clone(), cx);
            assert!(!apps.windows.borrow().pending);
            let got = std::mem::take(&mut cx.default_global::<PanelControl>().spawns).len();
            assert_eq!(got, spawns, "{result:?}");
        }
    });
}

/// 再取得の途中で押したら、その再取得の一覧では開かず、もう一度再取得してから開く。続けて押しても、開くのは1回だけ。
#[gpui::test]
fn pressing_during_a_refresh_waits_for_another_one(cx: &mut TestAppContext) {
    use plugins::MediaApps as _;
    let window = Source::test_window("Spotify Premium", "Spotify.exe", 7);
    cx.update(|cx| {
        cx.default_global::<PanelControl>().media = Some(playing());
        let apps = MediaWindows::new(WeakEntity::new_invalid(), 1);
        apps.windows.borrow_mut().pending = true;
        apps.open(Some(2), cx);
        apps.open(Some(3), cx);
        assert_eq!(apps.windows.borrow().open, Some(Some(2)), "the first press");

        apps.received(Ok(vec![window.clone()]), cx);
        let spawns = |cx: &mut App| cx.default_global::<PanelControl>().spawns.len();
        assert_eq!(spawns(cx), 0, "this list was requested before the press");
        assert!(apps.windows.borrow().pending, "another refresh has started");

        apps.received(Ok(vec![window]), cx);
        assert_eq!(spawns(cx), 1);
    });
}

fn panels_closed(cx: &mut App, closed: bool) {
    let panels = &mut cx.default_global::<PanelControl>().panels;
    panels.entry(2).or_default().status.closed = closed;
}
