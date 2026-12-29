//! E2E for updates on the Settings screen (`settings-update`), against a loopback "GitHub": checking finds the newer
//! build, the page shows its version and release notes (Markdown), the package downloads automatically,
//! and installation leaves the app running until restart. The page opens from the general category, and opening from the dashboard's button
//! (`updater::reveal`) lands on it. A check started elsewhere shows on the open page. The update
//! channel decides whether pre-releases are offered.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui::TestAppContext;
use preferences::UpdateChannel;

use settings::{Category, Page, Settings};
use testkit::{Driver, NoVrKit};

/// The updates page: on the general category (the first in the sidebar).
fn on_updates(kit: &mut NoVrKit<'_, Settings>) -> bool {
    kit.read(|v| v.category == Category::General && v.pages == [Page::Update])
}
const INSTALLER: &str = "app-2026.0.1-patch.2-setup.exe";
const BODY: &[u8] = b"MZ fake installer";
/// `BODY` の SHA-256（GitHub がアセットの `digest` として通知する値。ダイジェストのないリリースは提示しない）。
const BODY_SHA256: &str = "9f7d203d2e9d47df255d63188d247ec305d7f3f9d40b9f1270574978cee3d1dd";

/// A loopback "GitHub": `/releases` lists an older build (650) and a newer one (655, with release notes), each build
/// number in the hidden note the release workflow appends, and the newer one's installer is downloadable. A pre-release
/// (660) is newer still, for the Nightly channel only.
/// Returns the list as the updater's feed.
fn github() -> updater::Feed {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let notes = "## What's Changed\\n* feat: updates by @someone in https://github.com/nekochanfood/nyaw/pull/83\\n* fix: **bold** and `code`\\n\\n<!-- app-build: 655 -->";
    let list = format!(
        r#"[
          {{"tag_name":"v2026.0.2-beta.1","name":null,"body":"<!-- app-build: 660 -->","draft":false,"prerelease":true,
            "published_at":null,"html_url":"https://github.com/nekochanfood/nyaw/releases/tag/v2026.0.2-beta.1",
            "assets":[{{"name":"app-2026.0.2-beta.1-setup.exe","size":1,"browser_download_url":"{base}/x","digest":"sha256:{BODY_SHA256}"}}]}},
          {{"tag_name":"v2026.0.1-patch.2","name":"v2026.0.1-patch.2","body":"{notes}","draft":false,
            "published_at":"2026-11-13T00:00:00Z","html_url":"https://github.com/nekochanfood/nyaw/releases/tag/v2026.0.1-patch.2",
            "assets":[{{"name":"{INSTALLER}","size":{size},"browser_download_url":"{base}/{INSTALLER}","digest":"sha256:{BODY_SHA256}"}}]}},
          {{"tag_name":"v2026.0.1-patch.1","name":null,"body":"<!-- app-build: 650 -->","draft":false,"published_at":null,
            "html_url":"https://github.com/nekochanfood/nyaw/releases/tag/v2026.0.1-patch.1",
            "assets":[{{"name":"app-2026.0.1-patch.1-setup.exe","size":1,"browser_download_url":"{base}/x","digest":"sha256:{BODY_SHA256}"}}]}}
        ]"#,
        size = BODY.len()
    );
    let files: HashMap<String, Vec<u8>> = [
        ("/releases".to_owned(), list.into_bytes()),
        (format!("/{INSTALLER}"), BODY.to_vec()),
    ]
    .into();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) <= 2 {
                    break;
                }
            }
            let (status, body) = match files.get(&path) {
                Some(b) => ("200 OK", b.clone()),
                None => ("404 Not Found", Vec::new()),
            };
            let mut stream = reader.into_inner();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
    });
    update::fake::feed(&base)
}

static LAUNCHED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Stands in for running the installer (the real one would replace this test binary).
fn launch(path: &Path, _: &updater::Release) -> Result<PathBuf, String> {
    *LAUNCHED.lock().unwrap() = Some(path.to_owned());
    Ok(path.to_owned())
}

/// The running build is 650; the "GitHub" has 655. The installer runs before the restart button is shown.
#[gpui::test]
fn check_installs_automatically_and_shows_notes_and_restart(cx: &mut TestAppContext) {
    let feed = Some(github());
    let dir = std::env::temp_dir().join(format!("nyaw-e2e-update-{}", std::process::id()));
    let download_dir = dir.clone();
    let mut kit = scenarios::novr(cx, move |_, cx| {
        cx.set_global(updater::Updater {
            build: 650,
            feed,
            dir: download_dir,
            launch,
            incomplete_attempt: None,
            ..Default::default()
        });
        Settings::new(0)
    });
    kit.click("settings-update");
    assert!(on_updates(&mut kit));
    let (current, status) = (kit.bounds("update-current"), kit.bounds("update-status"));
    assert!(
        current.bottom() <= status.top(),
        "the current version, then the status"
    );

    kit.click("update-check").step().step();
    // The newer release: its version and the update button, then the release notes rendered as Markdown.
    let (version, install, notes) = (
        kit.bounds("update-version"),
        kit.bounds("update-restart"),
        kit.bounds("update-notes"),
    );
    assert!(status.bottom() <= version.top());
    assert!(
        version.right() <= install.left(),
        "the button sits right of the version"
    );
    assert!(install.bottom() <= notes.top(), "notes below");
    let (heading, list, item) = (
        kit.bounds("update-notes-0"),
        kit.bounds("update-notes-1"),
        kit.bounds("update-notes-1-1-0"),
    );
    assert!(heading.bottom() <= list.top());
    assert!(
        heading.size.height > item.size.height,
        "the heading is larger than a list item"
    );
    let content = kit.bounds("settings-content");
    assert!(
        item.right() <= content.right(),
        "notes stay inside the page"
    );
    assert!(kit.try_bounds("update-install").is_none());

    assert_eq!(std::fs::read(dir.join(INSTALLER)).unwrap(), BODY);
    let launched = LAUNCHED
        .lock()
        .unwrap()
        .clone()
        .expect("the installer was started");
    assert_eq!(launched, dir.join(INSTALLER));
    assert_eq!(std::fs::read(&launched).unwrap(), BODY);
    kit.bounds("update-restart");
    let _ = std::fs::remove_dir_all(dir);
}

/// A check started elsewhere (the dashboard's periodic check) while the updates page stays open and idle: the page
/// shows the newer release without being pressed. The page body is drawn from a cache, so it must be told about the
/// updater's change by itself.
#[gpui::test]
fn a_check_started_elsewhere_shows_on_the_open_page(cx: &mut TestAppContext) {
    let feed = Some(github());
    let mut kit = scenarios::novr(cx, move |_, cx| {
        cx.set_global(updater::Updater {
            build: 650,
            feed,
            launch: |path, _| Ok(path.to_owned()),
            dir: std::env::temp_dir().join(format!("nyaw-external-check-{}", std::process::id())),
            incomplete_attempt: None,
            ..Default::default()
        });
        Settings::new(0)
    });
    kit.click("settings-update").step();
    assert!(on_updates(&mut kit));
    assert!(kit.try_bounds("update-version").is_none());

    kit.app(updater::check_now);
    kit.step().step().step();
    kit.bounds("update-version");
}

/// Stable leaves pre-releases out and Nightly offers them. Switching the channel changes the offer at once, without
/// checking again, and is saved in the settings.
#[gpui::test]
fn the_channel_decides_whether_pre_releases_are_offered(cx: &mut TestAppContext) {
    let feed = Some(github());
    let mut kit = scenarios::novr(cx, move |_, cx| {
        cx.set_global(updater::Updater {
            build: 655,
            feed,
            incomplete_attempt: None,
            ..Default::default()
        });
        Settings::new(0)
    });
    kit.click("settings-update")
        .click("update-check")
        .step()
        .step();
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).update_channel,
        UpdateChannel::Stable
    );
    assert!(
        kit.try_bounds("update-version").is_none(),
        "Stable: the newer pre-release is not offered"
    );

    scenarios::choose(
        &mut kit,
        "setting-update-channel",
        "setting-channel-nightly",
    );
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).update_channel,
        UpdateChannel::Nightly
    );
    kit.bounds("update-version");

    scenarios::choose(&mut kit, "setting-update-channel", "setting-channel-stable");
    assert!(kit.try_bounds("update-version").is_none());
}

/// The dashboard's update button asks for the updates page; the Settings screen opens on it.
#[gpui::test]
fn opening_from_the_dashboard_button_lands_on_updates(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| {
        updater::reveal(cx);
        Settings::new(0)
    });
    kit.step();
    assert!(on_updates(&mut kit));
    kit.bounds("update-check");
    // It is taken once: choosing another category afterwards stays there.
    kit.click("settings-appearance").step();
    assert_eq!(
        kit.read(|v| (v.category, v.pages.clone())),
        (Category::Appearance, vec![])
    );
}

#[gpui::test]
fn opting_out_keeps_checks_and_manual_downloads(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("nyaw-opt-out-{}", std::process::id()));
    let folder = dir.clone();
    let feed = Some(github());
    let mut kit = scenarios::novr(cx, move |_, cx| {
        cx.set_global(updater::Updater {
            build: 650,
            feed,
            dir: folder,
            incomplete_attempt: None,
            launch: |_, _| panic!("manual download must not install"),
            ..Default::default()
        });
        Settings::new(0)
    });
    kit.click("settings-update")
        .click("setting-auto-download")
        .step();
    assert!(!kit.app(|cx| preferences::get(cx).auto_download));
    kit.click("update-check").step().step();
    kit.bounds("update-download");
    assert!(!dir.join(INSTALLER).exists());
    kit.click("update-download").step().step();
    kit.bounds("update-install");
    assert_eq!(std::fs::read(dir.join(INSTALLER)).unwrap(), BODY);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
#[ignore = "talks to GitHub and installs nyaw for real"]
fn real_github_release_installs_on_request(cx: &mut TestAppContext) {
    let from = std::env::var("NYAW_UPDATE_FROM").unwrap().parse().unwrap();
    let mut kit = scenarios::novr(cx, move |_, cx| {
        cx.set_global(updater::Updater {
            build: from,
            launch: |path, release| {
                updater::start_installer(path, &release.installer, ["--novr".to_owned()])?;
                Ok(path.to_owned())
            },
            ..Default::default()
        });
        Settings::new(0)
    });
    kit.click("settings-update")
        .click("update-check")
        .step()
        .step();
    kit.bounds("update-version");
    kit.bounds("update-notes-0");
    kit.bounds("update-restart");
}
