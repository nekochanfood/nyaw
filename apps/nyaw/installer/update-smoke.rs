//! 実際のインストーラーで、実行中のビルドからの更新と再起動を検査する。
#[path = "../../../packages/libpanther/subsystems/os/src/side_by_side.rs"]
mod side_by_side;
#[path = "../../../packages/libpanther/subsystems/update/src/windows.rs"]
mod windows;

use std::{env, fs, path::Path, thread, time::Duration};

fn main() {
    let exe = env::current_exe().unwrap();
    if windows::redirect(&exe, 1).unwrap() {
        return;
    }
    let args: Vec<_> = env::args().skip(1).collect();
    if args[0] == "--novr" {
        assert_eq!(args[1], "argument with spaces");
        let launcher = side_by_side::launcher(exe.clone());
        assert_eq!(
            exe,
            side_by_side::versions(&launcher)
                .join("2")
                .join(launcher.file_name().unwrap())
        );
        windows::cleanup(&exe).unwrap();
        assert!(!side_by_side::versions(&launcher).join("1").exists());
        fs::write(&args[2], "started").unwrap();
        return;
    }
    let setup = Path::new(&args[0]);
    let marker = exe.with_file_name("started");
    let dir = side_by_side::versions(&exe);
    assert!(!dir.exists());
    let root = windows::stage(&exe, setup, 2).unwrap();
    fs::create_dir(dir.join("1")).unwrap();
    fs::write(dir.join("1/.panther-update"), []).unwrap();
    fs::write(dir.join("1").join(exe.file_name().unwrap()), []).unwrap();
    assert!(dir.join(r"2\phonon.dll").is_file());
    assert!(!dir.join(r"2\unins000.exe").exists());
    assert!(windows::stage(&exe, &exe.with_file_name("missing.exe"), 3).is_err());
    assert_eq!(fs::read_to_string(dir.join("current")).unwrap(), "2");
    assert!(windows::stage(&exe, setup, 2).is_err());
    assert!(!marker.exists());
    if args.get(1).is_some_and(|arg| arg == "--defer") {
        return;
    }
    windows::restart(
        &root,
        [
            "--novr".into(),
            "argument with spaces".into(),
            marker.to_str().unwrap().into(),
        ],
    )
    .unwrap();
    thread::sleep(Duration::from_secs(2));
    assert!(!marker.exists(), "the next process started before shutdown");
}
