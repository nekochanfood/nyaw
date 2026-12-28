// テストが一時ディレクトリーをクリーンアップするため、ファイル操作の制限（`clippy.toml`）を外す。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use super::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use update::fake::{self, fixture};

#[test]
fn the_newest_build_above_ours_wins_whatever_the_version_says() {
    let releases = fake::releases("https://example.com");
    let newer = |build| newest(&releases, build, UpdateChannel::Nightly).map(|r| r.version);
    assert_eq!(newer(650).as_deref(), Some("2026.0.1-patch.2"));
    assert_eq!(
        newer(0).as_deref(),
        Some("2026.0.1-patch.2"),
        "git のないビルドにはすべて新しい"
    );
    assert_eq!(newer(655), None, "同一ビルドは新しくない");
    assert_eq!(
        newer(700),
        None,
        "main より先のビルドに旧リリースを推奨しない"
    );
    // 安定版はプレリリースを除外して選択する（プレリリースの方が新しくても）。
    let stable = |build| newest(&releases, build, UpdateChannel::Stable).map(|r| r.version);
    assert_eq!(stable(0).as_deref(), Some("2026.0.2"));
    assert_eq!(stable(640), None);
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("nyaw-updater-{name}-{}", std::process::id()))
}

static LAUNCHED: Mutex<Option<PathBuf>> = Mutex::new(None);
static FAIL: AtomicBool = AtomicBool::new(false);

fn fake_launch(path: &Path, installer: &Installer) -> Result<(), String> {
    assert!(path.ends_with(&installer.name));
    if FAIL.load(Ordering::Relaxed) {
        return Err("cannot start".into());
    }
    *LAUNCHED.lock().unwrap() = Some(path.to_owned());
    Ok(())
}

/// 確認すると新しいリリースを記録し、ユーザーが選択するとダウンロードしてインストーラーを実行し、アプリを終了する。
#[gpui::test]
fn check_then_install_quits_for_the_installer(cx: &mut gpui::TestAppContext) {
    let (base, _files) = fixture();
    let dir = temp("install");
    cx.update(|cx| {
        cx.set_global(Updater {
            build: 650,
            feed: Some(fake::feed(&base)),
            dir: dir.clone(),
            launch: fake_launch,
            incomplete_attempt: None,
            ..Default::default()
        });
        // fixture のリリースはどちらもプレリリースのため、ナイトリーチャンネルで受け取る。
        cx.default_global::<preferences::State>()
            .current
            .update_channel = UpdateChannel::Nightly;
        assert!(!available(cx));
        // 確認前にインストールを試みても何もしない。
        install(cx);
        assert!(matches!(state(cx).step, Step::Idle));
        check_now(cx);
        assert!(matches!(state(cx).step, Step::Checking));
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(available(cx));
        let u = state(cx);
        assert!(u.checked && u.error.is_none());
        assert_eq!(latest(cx).unwrap().version, "2026.0.1-patch.2");
        assert!(
            !cx.default_global::<PanelControl>().quit,
            "検出のみではインストールしない"
        );
        // 安定版に切り替えると、再確認なしで推奨されなくなる（インストールを試みても何もしない）。
        cx.default_global::<preferences::State>()
            .current
            .update_channel = UpdateChannel::Stable;
        assert!(!available(cx));
        install(cx);
        assert!(matches!(state(cx).step, Step::Idle));
        cx.default_global::<preferences::State>()
            .current
            .update_channel = UpdateChannel::Nightly;

        FAIL.store(true, Ordering::Relaxed);
        install(cx);
    });
    cx.run_until_parked();
    let mut launched_before = None;
    cx.update(|cx| {
        let u = state(cx);
        assert_eq!(u.error.as_deref(), Some("cannot start"));
        assert!(matches!(u.step, Step::Idle), "失敗後は再試行可能");
        assert!(!cx.default_global::<PanelControl>().quit);
        assert!(
            !update::attempt_path(&dir).exists(),
            "起動に失敗した場合は、完了しなかった更新の記録を残さない"
        );
        // 記録だけできないようにする（記録先をディレクトリーにする）。
        std::fs::create_dir_all(update::attempt_path(&dir)).unwrap();
        launched_before = LAUNCHED.lock().unwrap().clone();
        FAIL.store(false, Ordering::Relaxed);
        install(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let u = state(cx);
        assert!(
            u.error
                .as_deref()
                .is_some_and(|e| e.contains("cannot record")),
            "{:?}",
            u.error
        );
        assert!(matches!(u.step, Step::Idle), "記録できなければ再試行可能");
        assert!(!cx.default_global::<PanelControl>().quit);
        assert_eq!(
            LAUNCHED.lock().unwrap().as_deref(),
            launched_before.as_deref(),
            "記録なしではインストーラーを起動しない"
        );
        std::fs::remove_dir(update::attempt_path(&dir)).unwrap();
        install(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(matches!(state(cx).step, Step::Installing));
        assert!(
            cx.default_global::<PanelControl>().quit,
            "更新のために終了する"
        );
    });
    assert_eq!(
        LAUNCHED.lock().unwrap().as_deref(),
        Some(dir.join(fake::installer()).as_path())
    );
    // 起動できた更新は、完了するか次回起動で分かるよう対象ビルドを記録してからアプリを終了する。
    assert_eq!(
        std::fs::read_to_string(update::attempt_path(&dir))
            .unwrap()
            .trim(),
        "655"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// 前回完了しなかった更新は、確認後も「完了しなかった」旨を示し、再試行できる状態を保つ。
#[gpui::test]
fn a_previous_incomplete_update_is_reported_after_checking(cx: &mut gpui::TestAppContext) {
    let (base, _files) = fixture();
    let dir = temp("incomplete");
    update::record_attempt(&dir, 655).unwrap();
    cx.update(|cx| {
        cx.set_global(Updater {
            build: 650,
            feed: Some(fake::feed(&base)),
            dir: dir.clone(),
            launch: fake_launch,
            incomplete_attempt: Some(655),
            ..Default::default()
        });
        cx.default_global::<preferences::State>()
            .current
            .update_channel = UpdateChannel::Nightly;
        check_now(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let u = state(cx);
        assert_eq!(u.incomplete_attempt, Some(655));
        assert!(
            u.error
                .as_deref()
                .is_some_and(|e| e.contains("did not complete")),
            "{:?}",
            u.error
        );
        assert!(available(cx), "再試行できるよう、更新は引き続き提示される");
        assert!(
            update::attempt_path(&dir).exists(),
            "再試行するまで記録は残る"
        );
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// 完了しなかった更新の対象リリースが一覧から消えた場合は、確認の完了までに記録も消え、
/// 次の更新が新しい記録を書く前に競合しない。
#[gpui::test]
fn a_stale_attempt_is_cleared_by_the_time_checking_finishes(cx: &mut gpui::TestAppContext) {
    let (base, _files) = fixture();
    let dir = temp("stale");
    update::record_attempt(&dir, 999).unwrap();
    cx.update(|cx| {
        cx.set_global(Updater {
            build: 650,
            feed: Some(fake::feed(&base)),
            dir: dir.clone(),
            launch: fake_launch,
            incomplete_attempt: Some(999),
            ..Default::default()
        });
        cx.default_global::<preferences::State>()
            .current
            .update_channel = UpdateChannel::Nightly;
        check_now(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let u = state(cx);
        assert_eq!(u.incomplete_attempt, None);
        assert!(u.error.is_none(), "{:?}", u.error);
        assert!(matches!(u.step, Step::Idle));
    });
    assert!(!update::attempt_path(&dir).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_version_is_embedded() {
    assert!(!VERSION.is_empty());
}

#[gpui::test]
fn reveal_is_taken_once(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        assert!(!take_reveal(cx));
        reveal(cx);
        assert!(take_reveal(cx));
        assert!(!take_reveal(cx));
    });
}

/// 配布物から起動していないビルドでは、一覧を参照せずに、確認できない理由をエラーとして示す。
#[gpui::test]
fn without_a_feed_checking_reports_that_updates_are_unavailable(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Updater {
            feed: None,
            incomplete_attempt: None,
            ..Default::default()
        });
        check_now(cx);
        let u = state(cx);
        assert!(matches!(u.step, Step::Idle));
        assert!(!u.checked);
        assert_eq!(u.error.as_deref(), Some(NOT_PACKAGED));
    });
}

/// 一覧を読めないか、インストーラーを取得できなければ、理由を残して再試行できる状態に戻し、アプリを終了しない。
#[gpui::test]
fn a_failed_check_or_download_can_be_retried(cx: &mut gpui::TestAppContext) {
    let (base, files) = fixture();
    let dir = temp("unreachable");
    let listing = files.lock().unwrap().clone();
    files.lock().unwrap().clear();
    cx.update(|cx| {
        cx.set_global(Updater {
            build: 650,
            feed: Some(fake::feed(&base)),
            dir: dir.clone(),
            launch: |_, _| unreachable!("nothing was downloaded"),
            incomplete_attempt: None,
            ..Default::default()
        });
        cx.default_global::<preferences::State>()
            .current
            .update_channel = UpdateChannel::Nightly;
        check_now(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let u = state(cx);
        assert!(u.error.is_some() && !u.checked);
        assert!(matches!(u.step, Step::Idle));
        // 一覧だけを戻す（インストーラーはまだ取得できない）。
        *files.lock().unwrap() = listing;
        files
            .lock()
            .unwrap()
            .retain(|path, _| !path.contains(&fake::installer()));
        check_now(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(available(cx) && state(cx).error.is_none());
        install(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let u = state(cx);
        assert!(u.error.is_some());
        assert!(matches!(u.step, Step::Idle));
        assert!(!cx.default_global::<PanelControl>().quit);
    });
    let _ = std::fs::remove_dir_all(dir);
}
