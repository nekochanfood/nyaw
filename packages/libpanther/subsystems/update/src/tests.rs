use super::*;
use fake::fixture;

#[test]
fn the_build_number_hides_in_the_notes_and_installers_are_plain_names() {
    let notes = "## What's Changed\n* fix\n\n<!-- app-build: 655 -->\n";
    assert_eq!(notes_build(notes), Some(655));
    assert_eq!(
        notes_build("<!--app-build:7-->"),
        None,
        "ワークフロー定義どおりの書式のみ有効"
    );
    assert_eq!(notes_build("<!-- app-build: 7 -->"), Some(7));
    // 本文に同一の注釈を記述しても、最後のもの（ワークフローが追加したもの）が有効。
    assert_eq!(
        notes_build("例: `<!-- app-build: 1 -->`\n\n<!-- app-build: 9 -->"),
        Some(9)
    );
    assert_eq!(notes_build("## What's Changed"), None);
    assert_eq!(notes_build("<!-- app-build: x -->"), None);
    // インストーラーのファイル名にはバージョンのみ（ビルド番号は含めない）。バージョン名は任意。
    let setup = |name| Package::WindowsSetup.matches(name);
    assert!(setup("app-2026.0.1-patch.2-setup.exe"));
    assert!(setup("app-2026.0.1-リリース候補.1-setup.exe"));
    assert!(!setup("app--setup.exe"));
    assert!(!setup("phonon.dll"));
    assert!(!setup("app-..\\x-setup.exe"));
}

/// リリースに添付する各形式のアセット名（`installer/linux.sh`、`installer/app.iss`）は、それぞれ1つの形式に対応する。
#[test]
fn each_asset_name_belongs_to_one_package() {
    for (name, package) in [
        ("app-2026.0.4-setup.exe", Package::WindowsSetup),
        ("app-2026.0.4-x86_64.AppImage", Package::AppImage),
        ("app-2026.0.4-beta.1-x86_64.tar.gz", Package::Tar),
        ("app-2026.0.4-beta.1-amd64.deb", Package::Deb),
        ("app-2026.0.4-x86_64.rpm", Package::Rpm),
        ("app-2026.0.4-x86_64.pkg.tar.zst", Package::Pacman),
    ] {
        assert_eq!(Package::of(name), Some(package), "{name}");
        assert_eq!(
            Package::ALL.iter().filter(|p| p.matches(name)).count(),
            1,
            "{name}"
        );
    }
    for other in [
        "app-2026.0.4-x86_64.AppImage.zsync",
        "app--amd64.deb",
        "app-../x-amd64.deb",
        "other-2026.0.4-amd64.deb",
    ] {
        assert_eq!(Package::of(other), None, "{other}");
    }
}

#[test]
fn the_bundled_update_information_names_the_repository_and_the_format() {
    for (pattern, package) in [
        ("app-*-x86_64.tar.gz", Package::Tar),
        ("app-*-amd64.deb", Package::Deb),
        ("app-*-x86_64.rpm", Package::Rpm),
        ("app-*-x86_64.pkg.tar.zst", Package::Pacman),
    ] {
        for channel in ["latest", "latest-all"] {
            assert_eq!(
                UpdateInfo::parse(&format!("gh-releases|example|app|{channel}|{pattern}\n")),
                Some(UpdateInfo {
                    repository: "example/app".into(),
                    package
                }),
                "{pattern}"
            );
        }
    }
    for broken in [
        "",
        "deb",
        "zsync|https://example.com/app.zsync",
        "gh-releases|example|app|v1|app-*-amd64.deb",
        "gh-releases|example|app|latest|other-*.deb",
        "gh-releases|example|app|latest|app-*-setup.exe",
        "gh-releases|..|app|latest|app-*-amd64.deb",
        "gh-releases|a/b|app|latest|app-*-amd64.deb",
        "gh-releases||app|latest|app-*-amd64.deb",
    ] {
        assert_eq!(UpdateInfo::parse(broken), None, "{broken}");
    }
}

/// 各形式は、一覧の中から自身のアセットを選ぶ。そのアセットがないリリースは対象にしない。
#[test]
fn a_release_offers_the_asset_of_the_running_package() {
    let digest = Some("sha256:abc");
    let list = serde_json::to_vec(&serde_json::json!([
        fake::release(
            "v2026.0.4",
            false,
            Some(700),
            &[
                ("app-2026.0.4-setup.exe", 1, digest),
                ("app-2026.0.4-x86_64.AppImage.zsync", 1, digest),
                ("app-2026.0.4-x86_64.AppImage", 2, digest),
                ("app-2026.0.4-amd64.deb", 3, digest),
            ],
            "https://example.com"
        ),
        fake::release(
            "v2026.0.3",
            false,
            Some(600),
            &[("app-2026.0.3-setup.exe", 1, digest)],
            "https://example.com"
        ),
    ]))
    .unwrap();
    let offered = |package| {
        parse_releases(&list, package)
            .unwrap()
            .into_iter()
            .map(|r| r.installer.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(offered(Package::AppImage), ["app-2026.0.4-x86_64.AppImage"]);
    assert_eq!(offered(Package::Deb), ["app-2026.0.4-amd64.deb"]);
    assert_eq!(offered(Package::Rpm), Vec::<String>::new());
    assert_eq!(offered(Package::WindowsSetup).len(), 2);
}

/// アプリが自分で更新するのは Windows のインストーラーと AppImage だけで、他の形式はダウンロードもしない。
#[test]
fn only_the_windows_installer_and_the_appimage_update_themselves() {
    for package in Package::ALL {
        let expected = matches!(package, Package::WindowsSetup | Package::AppImage);
        assert_eq!(package.self_updating(), expected, "{package:?}");
    }
    let release = |name: &str| Release {
        installer: Installer {
            name: name.into(),
            url: "http://127.0.0.1:1/".into(),
            size: 1,
            sha256: "abc".into(),
        },
        ..fake::releases("http://127.0.0.1:1").remove(0)
    };
    for name in [
        "app-2026.0.4-x86_64.tar.gz",
        "app-2026.0.4-amd64.deb",
        "app-2026.0.4-x86_64.rpm",
        "app-2026.0.4-x86_64.pkg.tar.zst",
    ] {
        let error = download(&release(name), &temp("refused"), &AtomicU64::new(0)).unwrap_err();
        assert!(error.contains("refusing"), "{name}: {error}");
    }
}

#[test]
fn incomplete_and_draft_releases_are_dropped() {
    let releases =
        parse_releases(&fake::varied("https://example.com"), Package::WindowsSetup).unwrap();
    assert_eq!(
        releases
            .iter()
            .map(|r| (r.version.as_str(), r.build))
            .collect::<Vec<_>>(),
        [
            ("2026.0.1-patch.2", 655),
            ("2026.0.1-ぽてと.1", 650),
            ("2026.0.2", 640)
        ],
        "下書きおよびインストーラー・SHA-256・ビルド番号のいずれかが欠けたものは除外する"
    );
    assert_eq!(
        releases.iter().map(|r| r.prerelease).collect::<Vec<_>>(),
        [true, true, false]
    );
    let patch2 = &releases[0];
    assert_eq!(patch2.installer.sha256, "abc");
    assert_eq!(
        patch2.installer.url,
        "https://example.com/app-2026.0.1-patch.2-setup.exe"
    );
    assert!(
        patch2
            .notes
            .starts_with("## What's Changed\n* v2026.0.1-patch.2")
    );
}

#[test]
fn the_api_url_comes_from_the_repository() {
    assert_eq!(
        repository_releases("https://github.com/example/app/"),
        "https://api.github.com/repos/example/app/releases?per_page=100"
    );
    // 識別情報を指定していないテストのバイナリには、取得元がない。
    assert_eq!(releases_url(), None);
}

#[test]
fn only_a_loopback_server_can_stand_in_for_github() {
    let accepts = |url: &str| loopback(url.to_owned()).is_some();
    assert!(accepts("http://127.0.0.1:8080/releases"));
    for url in [
        "https://127.0.0.1:8080/releases",
        "http://example.com/releases",
        "http://127.0.0.1.example.com:80/releases",
        "http://127.0.0.1:80@example.com/releases",
        "http://127.0.0.1:/releases",
        "http://127.0.0.1:8080",
    ] {
        assert!(!accepts(url), "{url}");
    }
}

/// 100件のプレリリースの後に正式版を返す。2ページ目の失敗も再現する。
/// 複数ページを取得した場合は最後に先頭を検証するため、応答は要求のパスで選ぶ。
#[derive(Clone, Copy)]
enum SecondPage {
    Stable,
    Fail,
    Oversize,
    Exhausted,
    Changed,
}

fn paged_feed(second: SecondPage) -> (Feed, std::sync::mpsc::Receiver<String>) {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let first: Vec<_> = (0..100)
        .map(|i| {
            fake::release(
                &format!("v2026.0.2-beta.{i}"),
                false,
                Some(100 + i),
                &[("app-2026.0.2-beta.1-setup.exe", 1, Some("sha256:abc"))],
                &base,
            )
        })
        .collect();
    let last = vec![fake::release(
        "v2026.0.1",
        false,
        Some(99),
        &[("app-2026.0.1-setup.exe", 1, Some("sha256:abc"))],
        &base,
    )];
    let expected = match second {
        SecondPage::Fail | SecondPage::Exhausted => 2,
        SecondPage::Oversize => 4,
        SecondPage::Stable | SecondPage::Changed => 3,
    };
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().take(expected).enumerate() {
            let mut reader = BufReader::new(stream.unwrap());
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let path = request.split_whitespace().nth(1).unwrap().to_owned();
            sent.send(path.clone()).unwrap();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() <= 2 {
                    break;
                }
            }
            let (status, headers, body) = if i == 1 && matches!(second, SecondPage::Oversize) {
                ("200 OK", "", vec![b' '; MAX_LIST as usize + 1])
            } else if path.contains("page=2") && matches!(second, SecondPage::Exhausted) {
                ("403 Forbidden", "Retry-After: 60\r\n", Vec::new())
            } else if path.contains("page=2") && matches!(second, SecondPage::Fail) {
                ("500 Internal Server Error", "", Vec::new())
            } else if path.contains("page=2") || path.contains("page=5") {
                ("200 OK", "", serde_json::to_vec(&last).unwrap())
            } else if i > 0 && matches!(second, SecondPage::Changed) {
                // 検証時の先頭は、取得時より1件減っている。
                ("200 OK", "", serde_json::to_vec(&first[1..]).unwrap())
            } else {
                (
                    "200 OK",
                    "Link: <https://example.invalid/other>; rel=\"next\"\r\n",
                    serde_json::to_vec(&first).unwrap(),
                )
            };
            let mut stream = reader.into_inner();
            write!(
                stream,
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        }
    });
    (
        Feed {
            url: format!("{base}/releases?per_page=100"),
            ..fake::feed(&base)
        },
        received,
    )
}

#[test]
fn checks_later_pages_for_stable_releases() {
    let (feed, requests) = paged_feed(SecondPage::Stable);
    let releases = check(&feed).unwrap();
    assert_eq!(releases.len(), 101);
    assert_eq!(
        releases
            .iter()
            .filter(|r| !r.prerelease)
            .map(|r| r.build)
            .collect::<Vec<_>>(),
        [99]
    );
    assert_eq!(requests.recv().unwrap(), "/releases?per_page=100");
    assert_eq!(requests.recv().unwrap(), "/releases?per_page=100&page=2");
    // 最後に先頭を検証する。
    assert_eq!(requests.recv().unwrap(), "/releases?per_page=100");
}

#[test]
fn a_list_that_changes_during_the_scan_is_not_reported() {
    let (feed, requests) = paged_feed(SecondPage::Changed);
    let err = check(&feed).unwrap_err();
    assert!(err.contains("changed"), "{err}");
    assert_eq!(requests.recv().unwrap(), "/releases?per_page=100");
    assert_eq!(requests.recv().unwrap(), "/releases?per_page=100&page=2");
    assert_eq!(requests.recv().unwrap(), "/releases?per_page=100");
}

#[test]
fn a_later_page_failure_does_not_report_an_incomplete_list() {
    let (feed, requests) = paged_feed(SecondPage::Fail);
    assert!(check(&feed).is_err());
    assert_eq!(requests.recv().unwrap(), "/releases?per_page=100");
    assert_eq!(requests.recv().unwrap(), "/releases?per_page=100&page=2");
}

#[test]
fn an_oversized_later_page_resumes_at_the_same_release() {
    let (feed, requests) = paged_feed(SecondPage::Oversize);
    let releases = check(&feed).unwrap();
    assert_eq!(releases.len(), 101);
    assert_eq!(releases.last().unwrap().build, 99);
    assert_eq!(
        requests.into_iter().collect::<Vec<_>>(),
        [
            "/releases?per_page=100",
            "/releases?per_page=100&page=2",
            "/releases?per_page=25&page=5",
            // 最後に先頭を検証する。
            "/releases?per_page=100"
        ]
    );
}

#[test]
fn rate_limit_on_a_later_page_defers_the_next_check() {
    let (feed, _requests) = paged_feed(SecondPage::Exhausted);
    let cooldown = Mutex::new(None);
    assert!(check_pages(&feed, &cooldown).unwrap_err().contains("403"));
    assert!(
        check_pages(&feed, &cooldown)
            .unwrap_err()
            .contains("retry in")
    );
}

#[test]
fn installer_runs_silently_and_waits_for_us() {
    let args = installer_args(42, ["--novr".into(), "--profile".into()]);
    for flag in [
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/SP-",
        "/WAITPID=42",
        "/RELAUNCH=1",
        "/ARGS=--novr --profile",
    ] {
        assert!(args.iter().any(|a| a == flag), "{flag}");
    }
    // 再起動引数は空白で結合されるため、空白・引用符を含むものは渡さない。
    let args = installer_args(
        1,
        [
            "--profile=C:\\a b.csv".into(),
            "\"".into(),
            "--openxr".into(),
        ],
    );
    assert_eq!(args.last().map(String::as_str), Some("/ARGS=--openxr"));
    assert_eq!(
        installer_args(1, []).last().map(String::as_str),
        Some("/ARGS=")
    );
    // 実際の更新ではインストーラーの隣にログを残す。
    let args = setup_args(
        Path::new("downloads")
            .join("app-2026.0.1-setup.exe")
            .as_path(),
        42,
        [],
    );
    let log = format!(
        "/LOG={}",
        Path::new("downloads").join("installer.log").display()
    );
    assert!(args.iter().any(|a| a == &log), "{args:?}");
    assert_eq!(
        installer_log(Path::new("app-setup.exe")),
        PathBuf::from("installer.log")
    );
}

#[test]
fn an_incomplete_attempt_is_pending_until_the_target_build_is_reached() {
    let dir = temp("attempt");
    assert_eq!(pending_attempt(&dir, 650), None);
    record_attempt(&dir, 655).unwrap();
    assert_eq!(pending_attempt(&dir, 650), Some(655));
    assert_eq!(
        pending_attempt(&dir, 650),
        Some(655),
        "読み取りでは消さない（再試行するまで残す）"
    );
    assert_eq!(
        pending_attempt(&dir, 655),
        None,
        "対象ビルドに達したら完了として消す"
    );
    assert!(!attempt_path(&dir).exists());
    fs::create_dir_all(&dir).unwrap();
    fs::write(attempt_path(&dir), "broken\n").unwrap();
    assert_eq!(pending_attempt(&dir, 650), None, "壊れた記録は消す");
    assert!(!attempt_path(&dir).exists());
    let _ = fs::remove_dir_all(&dir);
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("app-updater-{name}-{}", std::process::id()))
}

#[test]
fn downloads_and_verifies_the_installer() {
    let (base, files) = fixture();
    let found = check(&fake::feed(&base)).unwrap();
    let release = found
        .into_iter()
        .find(|r| r.build == 655)
        .expect("patch.2 is listed");
    let dir = temp("download");
    let progress = AtomicU64::new(0);
    let path = download(&release, &dir, &progress).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"MZ fake installer");
    assert_eq!(progress.load(Ordering::Relaxed), release.installer.size);
    // 検証用 SHA-256 がなければ、内容が正しくても実行対象として保持しない。
    let mut blank = release.clone();
    blank.installer.sha256.clear();
    assert!(
        download(&blank, &dir, &progress)
            .unwrap_err()
            .contains("sha256")
    );
    assert!(!path.exists());

    // 内容が SHA-256 と不一致、またはサイズが異なるものは保持しない。
    files.lock().unwrap().insert(
        "/app-2026.0.1-patch.2-setup.exe".into(),
        b"MZ evil installer".to_vec(),
    );
    assert!(
        download(&release, &dir, &progress)
            .unwrap_err()
            .contains("sha256")
    );
    assert!(!path.exists());
    files
        .lock()
        .unwrap()
        .insert("/app-2026.0.1-patch.2-setup.exe".into(), b"MZ".to_vec());
    assert!(
        download(&release, &dir, &progress)
            .unwrap_err()
            .contains("bytes")
    );
    assert!(!path.exists());
    files.lock().unwrap().clear();
    assert!(check(&fake::feed(&base)).is_err(), "404");
    let _ = fs::remove_dir_all(dir);
}
