//! Check, download and apply a release from a loopback feed, then open its details.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui::TestAppContext;
use preferences::UpdateChannel;

use settings::{Category, Page, Settings};
use testkit::{Driver, NoVrKit};

/// Update preferences live on About.
fn on_about(kit: &mut NoVrKit<'_, Settings>) -> bool {
    kit.read(|v| v.category == Category::General && v.pages == [Page::About])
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

/// A build that can be updated, for tests that never talk to its feed.
fn updatable() -> updater::Updater {
    updater::Updater {
        feed: Some(update::fake::feed("http://127.0.0.1:1")),
        ..Default::default()
    }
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
    kit.click("settings-about");
    assert!(on_about(&mut kit));
    assert!(kit.try_bounds("settings-update").is_none());
    let check = kit.bounds("update-check");
    assert!(check.bottom() <= kit.bounds("about-logo").top());
    kit.click("update-check").step().step();
    assert!(kit.bounds("settings-update").bottom() <= kit.bounds("setting-version").top());
    assert!(kit.try_bounds("update-notes").is_none());
    assert!(kit.try_bounds("update-restart").is_none());
    kit.hover("settings-update").step();
    let hover = kit.app(|cx| design::Theme::current(cx).accent_bg_hover >> 8);
    assert_eq!(kit.color_at("settings-update"), hover);
    kit.click("settings-update");
    assert_eq!(kit.read(|v| v.pages.clone()), [Page::About, Page::Update]);
    let (heading, install, notes) = (
        kit.bounds("settings-heading"),
        kit.bounds("update-restart"),
        kit.bounds("update-notes"),
    );
    assert_eq!(install.right(), heading.right());
    assert!(install.left() > kit.bounds("settings-back").right());
    assert!(heading.bottom() <= notes.top());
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
    kit.click("settings-back");
    assert!(on_about(&mut kit));
    kit.app(updater::reveal);
    kit.step();
    assert_eq!(kit.read(|v| v.pages.clone()), [Page::About, Page::Update]);
    kit.bounds("update-restart");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn checking_stays_in_the_header(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| {
        cx.set_global(updater::Updater {
            step: updater::Step::Checking,
            ..updatable()
        });
        Settings::new(0)
    });
    kit.click("settings-about");
    let check = kit.bounds("update-check");
    assert!(check.contains(&kit.bounds("update-checking").center()));
    assert!(check.bottom() <= kit.bounds("about-logo").top());
    assert!(kit.try_bounds("update-status").is_none());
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
    kit.click("settings-about").step();
    assert!(on_about(&mut kit));
    assert!(kit.try_bounds("settings-update").is_none());

    kit.app(updater::check_now);
    kit.step().step().step();
    kit.bounds("settings-update");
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
    kit.click("settings-about")
        .click("update-check")
        .step()
        .step();
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).update_channel,
        UpdateChannel::Stable
    );
    assert!(
        kit.try_bounds("settings-update").is_none(),
        "Stable: the newer pre-release is not offered"
    );

    assert!(kit.try_bounds("update-status").is_none());
    scenarios::choose(
        &mut kit,
        "setting-update-channel",
        "setting-channel-nightly",
    );
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).update_channel,
        UpdateChannel::Nightly
    );
    kit.bounds("settings-update");

    scenarios::choose(&mut kit, "setting-update-channel", "setting-channel-stable");
    assert!(kit.try_bounds("settings-update").is_none());
}

#[gpui::test]
fn download_button_keeps_its_width(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| {
        updater::simulate("Demo".into(), "Notes".into(), cx);
        Settings::new(0)
    });
    kit.click("settings-about").click("settings-update");
    for lang in [i18n::Lang::JA, i18n::Lang::EN] {
        kit.app(|cx| {
            cx.default_global::<preferences::State>().current.language = lang;
            i18n::set_current(cx, lang);
            cx.global_mut::<updater::Updater>();
        });
        kit.step().step();
        let button = kit.bounds("update-restart");
        for percent in [0, 9, 10, 11, 88, 99, 100] {
            kit.app(|cx| {
                let updater::Step::Downloading(done) = &cx.global_mut::<updater::Updater>().step
                else {
                    panic!("expected a simulated download");
                };
                done.store(percent, std::sync::atomic::Ordering::Relaxed);
            });
            kit.step();
            assert_eq!(kit.bounds("update-restart"), button, "{lang:?} {percent}%");
        }
    }
}

#[gpui::test]
fn ending_the_simulation_returns_to_about(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| {
        cx.set_global(updatable());
        let notes = i18n::t(cx, "testing.open.update_notes");
        updater::simulate("Demo".into(), notes.to_string(), cx);
        Settings::new(0)
    });
    kit.click("settings-about").click("settings-update");
    kit.bounds("update-notes-1-2-0");
    let button = kit.bounds("update-restart");
    let notes = kit.bounds("update-notes");
    assert!(button.bottom() <= notes.top());
    assert!(button.contains(&kit.bounds("update-progress").center()));
    kit.click("update-restart");
    assert!(kit.app(|cx| updater::simulating(cx)));
    for _ in 0..100 {
        kit.advance(std::time::Duration::from_millis(100));
    }
    let button = kit.bounds("update-restart");
    assert!(button.contains(&kit.bounds("update-applying").center()));
    assert_eq!(kit.bounds("update-notes").top(), notes.top());
    kit.click("update-restart");
    assert!(kit.app(|cx| updater::simulating(cx)));
    kit.advance(std::time::Duration::from_secs(3));
    assert!(kit.app(|cx| updater::ready(cx)));
    kit.click("update-restart");
    kit.step().step();
    assert!(on_about(&mut kit));
    kit.bounds("update-check");
}

/// Without an available release, the dashboard opens About.
#[gpui::test]
fn opening_from_the_dashboard_button_lands_on_about(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| {
        cx.set_global(updatable());
        updater::reveal(cx);
        Settings::new(0)
    });
    kit.step();
    assert!(on_about(&mut kit));
    kit.bounds("update-check");
    // It is taken once: choosing another category afterwards stays there.
    kit.click("settings-appearance").step();
    assert_eq!(
        kit.read(|v| (v.category, v.pages.clone())),
        (Category::Appearance, vec![])
    );
}

/// A build without a feed (built without the `updater` feature, or not installed from a release package) shows its
/// version, but no update settings and no button to check.
#[gpui::test]
fn a_build_that_cannot_update_shows_no_update_controls(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| {
        cx.set_global(updater::Updater {
            feed: None,
            ..Default::default()
        });
        Settings::new(0)
    });
    kit.click("settings-about");
    assert!(on_about(&mut kit));
    kit.bounds("setting-version");
    kit.bounds("setting-source");
    for id in [
        "update-check",
        "update-status",
        "setting-update-channel",
        "setting-auto-download",
    ] {
        assert!(kit.try_bounds(id).is_none(), "{id}");
    }
}

/// A package that only reports new releases (deb and the other Linux formats but AppImage): the release and its notes
/// are shown, with a button to the release page in place of the download, and there is no automatic update to turn off.
#[gpui::test]
fn a_notify_only_package_leads_to_the_release_page(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| {
        cx.set_global(updater::Updater {
            build: 0,
            feed: Some(update::fake::notify_only_feed()),
            found: update::fake::releases("http://127.0.0.1:1"),
            launch: |_, _| panic!("a notify-only package applies nothing"),
            incomplete_attempt: None,
            ..Default::default()
        });
        Settings::new(0)
    });
    kit.click("settings-about");
    kit.bounds("update-check");
    kit.bounds("setting-update-channel");
    assert!(kit.try_bounds("setting-auto-download").is_none());
    kit.click("settings-update");
    let (heading, open) = (
        kit.bounds("settings-heading"),
        kit.bounds("update-open-page"),
    );
    assert_eq!(open.right(), heading.right());
    assert!(open.left() > kit.bounds("settings-back").right());
    assert!(kit.bounds("update-manual").bottom() <= kit.bounds("update-notes").top());
    for id in ["update-download", "update-install", "update-restart"] {
        assert!(kit.try_bounds(id).is_none(), "{id}");
    }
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
    kit.click("settings-about")
        .click("setting-auto-download")
        .step();
    assert!(!kit.app(|cx| preferences::get(cx).auto_download));
    kit.click("update-check").step().step();
    kit.click("settings-update");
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
            feed: updater::Feed::installed(),
            launch: |path, release| {
                updater::start_installer(path, &release.installer, ["--novr".to_owned()])?;
                Ok(path.to_owned())
            },
            ..Default::default()
        });
        Settings::new(0)
    });
    kit.click("settings-about")
        .click("update-check")
        .step()
        .step();
    kit.click("settings-update");
    kit.bounds("settings-heading");
    kit.bounds("update-notes-0");
    kit.bounds("update-restart");
}
