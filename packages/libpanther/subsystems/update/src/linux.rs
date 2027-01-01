//! AppImage の更新の適用と、適用後の再起動（`AGENT.md` の「Linux での適用」）。

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::Package;

/// 引数の PID のプロセスが終了するまで待ってから、残りの引数を実行する。
const RELAUNCH: &str = r#"while kill -0 "$1" 2> /dev/null; do sleep 0.2; done; shift; exec "$@""#;

/// 実行中の AppImage をダウンロード済みの `path` で置き換え、更新後に起動するファイルを返す。呼び出し元のプロセスは終了しない。
pub(crate) fn apply(package: Package, path: &Path) -> Result<PathBuf, String> {
    if package != Package::AppImage {
        return Err("only an AppImage can update itself on Linux".into());
    }
    let target = os::running_appimage().ok_or("not running from an AppImage")?;
    replace_file(path, &target)?;
    Ok(target)
}

/// 呼び出し元の終了後に、`args` を指定して `exe` を起動する。
// ponytail: `--appimage-extract-and-run` で起動した AppImage は、再起動ではマウントして実行する。FUSE のない環境にも
// 対応する場合は、展開して実行していることを検出して `APPIMAGE_EXTRACT_AND_RUN` を設定する。
pub(crate) fn relaunch(exe: &Path, args: impl IntoIterator<Item = String>) -> Result<(), String> {
    relaunch_after(std::process::id(), exe, args)
}

fn relaunch_after(
    pid: u32,
    exe: &Path,
    args: impl IntoIterator<Item = String>,
) -> Result<(), String> {
    Command::new("/bin/sh")
        .args(["-c", RELAUNCH])
        .arg(format!("{}-relaunch", os::app().id))
        .arg(pid.to_string())
        .arg(exe)
        .args(args)
        .stdin(Stdio::null())
        // 呼び出し元のプロセスグループに送られるシグナルで終了しないよう、別のグループにする。
        .process_group(0)
        .spawn()
        .map(drop)
        .map_err(|e| format!("cannot restart {}: {e}", exe.display()))
}

/// `target` を `new` の内容に置き換える。実行中のファイルは書き換えられないため、同じディレクトリーに複製して名前を変える。
fn replace_file(new: &Path, target: &Path) -> Result<(), String> {
    let name = target
        .file_name()
        .ok_or_else(|| format!("{} is not a file", target.display()))?;
    let staged = target.with_file_name(format!(".{}.update", name.to_string_lossy()));
    let result = fs::copy(new, &staged)
        .and_then(|_| fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)))
        .and_then(|()| fs::rename(&staged, target));
    result.map_err(|e| {
        let _ = fs::remove_file(&staged);
        format!("cannot replace {}: {e}", target.display())
    })
}

#[cfg(test)]
mod tests;
