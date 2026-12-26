use super::*;
use crate::test_util::*;

/// 再生中の画面を、ウィンドウの一覧 `windows` で開く（パネル2）。
fn open(
    cx: &mut TestAppContext,
    media: media::NowPlaying,
    windows: Vec<Source>,
) -> (gpui::Entity<Screen>, &mut VisualTestContext) {
    let (screen, cx) = cx.add_window_view(move |_, cx| {
        cx.default_global::<PanelControl>().media = Some(Arc::new(media));
        let mut screen = Screen::new(2, Page::NowPlaying, WeakEntity::new_invalid(), cx);
        screen.media_windows =
            MediaWindows::new(WeakEntity::new_invalid(), 1).with_sources(windows);
        screen
    });
    cx.run_until_parked();
    (screen, cx)
}

/// 曲名・再生位置・長さを出し、操作のボタンとシークバーはカーネルへの要求を出す。プレイヤーが受け付けない操作（前へ）は
/// 送らない。
#[gpui::test]
fn now_playing_shows_the_song_and_sends_commands(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, (*playing()).clone(), Vec::new());
    assert!(cx.debug_bounds("now-playing-title").is_some());
    assert!(cx.debug_bounds("now-playing-position").is_some());
    assert!(cx.debug_bounds("now-playing-duration").is_some());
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

/// 描画後、再描画前に短い曲へ替わってから押されたシークは、現在の曲の長さに収めて送信する。
#[gpui::test]
fn seek_fits_the_song_that_plays_now(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, (*playing()).clone(), Vec::new());
    let mut short = (*playing()).clone();
    short.duration = Some(Duration::from_secs(30));
    cx.update(|_, cx| cx.global_mut::<PanelControl>().media = Some(Arc::new(short)));
    let bar = cx.debug_bounds("now-playing-seek").unwrap();
    cx.simulate_click(
        gpui::point(bar.right() - px(1.0), bar.center().y),
        Modifiers::none(),
    );
    cx.run_until_parked();
    assert_eq!(
        take_requests(cx),
        [Request::Media(
            playing().session.clone(),
            media::Command::Seek(Duration::from_secs(30))
        )]
    );
}

/// メディアのセッションが複数あれば、右上の前後のボタンで切り替える。
#[gpui::test]
fn media_switch_shows_only_with_several_sessions(cx: &mut TestAppContext) {
    let mut m = (*playing()).clone();
    m.sessions = 2;
    let (_, cx) = open(cx, m, Vec::new());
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
    let (_, cx) = open(cx, (*playing()).clone(), vec![window]);
    click(cx, "now-playing-app");
    let spawns = cx.update(|_, cx| cx.default_global::<PanelControl>().spawns.len());
    assert_eq!(spawns, 1, "配信のパネルを開く");
    assert_eq!(take_requests(cx), []);
}

/// ウィンドウが無く、プレイヤーに前面化も要求できなければ、アプリのボタンは押せない。
#[gpui::test]
fn unavailable_app_window_is_not_clickable(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, (*playing()).clone(), Vec::new());
    click(cx, "now-playing-app");
    let spawns = cx.update(|_, cx| cx.default_global::<PanelControl>().spawns.len());
    assert_eq!(spawns, 0);
    assert_eq!(take_requests(cx), []);
}

/// ウィンドウが無くても、プレイヤーに前面化を要求できれば、アプリのボタンで要求する。
#[gpui::test]
fn the_app_button_raises_the_player_without_a_window(cx: &mut TestAppContext) {
    let mut m = (*playing()).clone();
    m.controls.raise = true;
    let (_, cx) = open(cx, m, Vec::new());
    click(cx, "now-playing-app");
    assert_eq!(
        take_requests(cx),
        [Request::Media(
            playing().session.clone(),
            media::Command::Raise
        )]
    );
}

/// 何も再生していなければ、そう出す。
#[gpui::test]
fn nothing_playing_says_so(cx: &mut TestAppContext) {
    let (screen, cx) = open(cx, (*playing()).clone(), Vec::new());
    cx.update(|_, cx| cx.default_global::<PanelControl>().media = None);
    screen.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(cx.debug_bounds("now-playing-title").is_none());
    assert!(cx.debug_bounds("now-playing-nothing").is_some());
}

/// 再生位置と再生時間は `分:秒`、1時間以上なら `時:分:秒` で出す。
#[test]
fn clock_shows_minutes_or_hours() {
    assert_eq!(clock(Duration::from_secs(0)), "0:00");
    assert_eq!(clock(Duration::from_secs(185)), "3:05");
    assert_eq!(clock(Duration::from_secs(3725)), "1:02:05");
}
