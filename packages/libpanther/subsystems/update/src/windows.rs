use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::side_by_side::versions;

fn executable(exe: &Path) -> io::Result<&std::ffi::OsStr> {
    exe.file_name()
        .ok_or_else(|| io::Error::other("missing executable name"))
}

fn current(dir: &Path) -> io::Result<u32> {
    fs::read_to_string(dir.join("current"))?
        .trim()
        .parse()
        .map_err(|_| io::Error::other("invalid update build"))
}

// インストーラーは別のディレクトリーだけに展開する。成功後に起動先を一度に切り替える。
pub(super) fn stage(root: &Path, setup: &Path, build: u32) -> io::Result<PathBuf> {
    let dir = versions(root);
    fs::create_dir_all(&dir)?;
    let _lock = fs::File::create(dir.join("install.lock"))?;
    _lock.try_lock()?;
    if current(&dir).is_ok_and(|n| n >= build) {
        return Err(io::Error::other("a newer version is already installed"));
    }
    let target = dir.join(build.to_string());
    if target.join(".panther-update").is_file() {
        fs::remove_dir_all(&target)?;
    }
    fs::create_dir(&target)?;
    fs::write(target.join(".panther-update"), [])?;
    let status = Command::new(setup)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/SP-",
            "/STAGE=1",
            "/NOCLOSEAPPLICATIONS",
        ])
        .arg(format!("/DIR={}", target.display()))
        .arg(format!(
            "/LOG={}",
            setup.with_file_name("installer.log").display()
        ))
        .status()?;
    if !status.success() || !target.join(executable(root)?).is_file() {
        return Err(io::Error::other(format!("installer failed ({status})")));
    }
    let next = dir.join("next");
    fs::write(&next, build.to_string())?;
    fs::rename(next, dir.join("current"))?;
    Ok(root.to_owned())
}

// 新版の初期化が済んだ後にだけ、以前のビルドを削除する。使用中の実行ファイルは削除できない。
pub(super) fn cleanup(exe: &Path) -> io::Result<()> {
    let dir = versions(&super::side_by_side::launcher(exe.to_owned()));
    let active = current(&dir)?;
    let name = executable(exe)?;
    if exe != dir.join(active.to_string()).join(name) {
        return Ok(());
    }
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .open(dir.join("install.lock"))?;
    lock.try_lock()?;
    for entry in fs::read_dir(&dir)?.flatten() {
        let path = entry.path();
        if entry.file_type()?.is_dir()
            && entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|n| n < active)
            && path.join(".panther-update").is_file()
            && fs::remove_file(path.join(name)).is_ok()
        {
            let _ = fs::remove_dir_all(path);
        }
    }
    Ok(())
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn WaitForSingleObject(handle: isize, timeout: u32) -> u32;
    fn CloseHandle(handle: isize) -> i32;
}

/// 起動するプロセスに、終了を待つ相手（呼び出し元）の PID を渡す引数。
const WAIT: &str = "--wait-update=";

pub(super) fn restart(root: &Path, args: impl IntoIterator<Item = String>) -> io::Result<()> {
    Command::new(root)
        .arg(format!("{WAIT}{}", std::process::id()))
        .args(args)
        .spawn()
        .map(drop)
}

// 最初の引数が `WAIT` なら、その PID のプロセスの終了を待ち、`true` を返す。
pub(super) fn wait_previous() -> io::Result<bool> {
    let pid = std::env::args_os()
        .nth(1)
        .and_then(|a| a.to_str()?.strip_prefix(WAIT)?.parse::<u32>().ok());
    if let Some(pid) = pid {
        // SAFETY: 終了を待つ権限だけで開き、取得したハンドルを一度だけ閉じる。
        unsafe {
            let handle = OpenProcess(0x100000, 0, pid);
            if handle == 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(87) {
                    return Err(e);
                }
            } else {
                let result = WaitForSingleObject(handle, 60000);
                CloseHandle(handle);
                if result != 0 {
                    return Err(io::Error::other("restart timed out"));
                }
            }
        }
    }
    Ok(pid.is_some())
}

// 固定の起動先から、設定やログを開く前に新版へ引き渡す。
pub(super) fn redirect(exe: &Path, build: u32) -> io::Result<bool> {
    let waited = wait_previous()?;
    let args = std::env::args_os().skip(1 + usize::from(waited));
    let dir = versions(exe);
    let Ok(n) = current(&dir) else {
        return Ok(false);
    };
    if n <= build {
        return Ok(false);
    }
    let child = dir.join(n.to_string()).join(executable(exe)?);
    Command::new(child).args(args).spawn()?;
    Ok(true)
}
