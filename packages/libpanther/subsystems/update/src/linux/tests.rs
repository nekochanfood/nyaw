use super::*;
use crate::UpdateInfo;

/// テストごとの空のディレクトリー。
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-update-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_build_outside_a_package_has_no_package_format() {
    assert_eq!(UpdateInfo::installed(), None);
    assert_eq!(Package::current(), None, "テストのバイナリは配布物ではない");
}

#[test]
fn an_appimage_is_replaced_in_place_and_stays_executable() {
    let dir = temp("replace");
    let (new, target) = (dir.join("download"), dir.join("app.AppImage"));
    fs::write(&new, b"new").unwrap();
    fs::write(&target, b"old").unwrap();
    replace_file(&new, &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(
        fs::read_dir(&dir).unwrap().count(),
        2,
        "作業用のファイルは残さない"
    );
    // 置き換えに失敗した場合は、元のファイルを残す。
    assert!(replace_file(&dir.join("missing"), &target).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    fs::remove_dir_all(dir).unwrap();
}

/// AppImage ではない形式の適用は、ファイルに触れずに断る。
#[test]
fn other_packages_are_not_applied() {
    for package in [Package::Tar, Package::Deb, Package::Rpm, Package::Pacman] {
        let error = apply(package, Path::new("/nonexistent")).unwrap_err();
        assert!(error.contains("only an AppImage"), "{package:?}: {error}");
    }
}

#[test]
fn normal_launch_after_exit_uses_the_new_executable() {
    let dir = temp("live-appimage");
    let exe = dir.join("app");
    // 並列テストの fork が書き込み中のファイルを引き継がないよう、別プロセスでコピーする。
    let copied = Command::new("cp").arg("/bin/sh").arg(&exe).status();
    assert!(copied.unwrap().success());
    let mut old = Command::new(&exe).stdin(Stdio::piped()).spawn().unwrap();
    replace_file(Path::new("/bin/true"), &exe).unwrap();
    assert!(old.try_wait().unwrap().is_none());
    use std::io::Write;
    old.stdin.take().unwrap().write_all(b"exit 42\n").unwrap();
    assert_eq!(old.wait().unwrap().code(), Some(42));
    assert!(
        Command::new(&exe)
            .args(["-c", "exit 42"])
            .status()
            .unwrap()
            .success()
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_relauncher_waits_for_the_caller_to_exit() {
    let dir = temp("relaunch");
    let marker = dir.join("started");
    let mut caller = Command::new("sleep").arg("0.6").spawn().unwrap();
    relaunch_after(
        caller.id(),
        Path::new("/bin/sh"),
        [
            "-c".to_owned(),
            r#"printf %s "$1" > "$0""#.to_owned(),
            marker.to_string_lossy().into_owned(),
            "--novr".to_owned(),
        ],
    )
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!marker.exists(), "呼び出し元の実行中は起動しない");
    // 回収するまで、終了したプロセスには `kill -0` が成功する。
    caller.wait().unwrap();
    for _ in 0..50 {
        if fs::read_to_string(&marker).is_ok_and(|s| s == "--novr") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(fs::read_to_string(&marker).unwrap(), "--novr");
    fs::remove_dir_all(dir).unwrap();
}
