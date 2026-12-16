//! Linux でアプリを起動する（nyaw の中のコンポジタへ接続させる）と、デスクトップ側で動いているアプリを数える。
//! アプリ情報の解決は [`apps`] クレートが行う。

use std::{
    collections::HashSet,
    path::Path,
    process::{Command, Stdio},
};

use crate::{Error, InstalledApp};

/// アプリ（`.desktop` のファイル名）を起動し、nyaw の中のコンポジタへ接続させる。起動の完了は待たない。
pub(crate) fn launch(id: &str) -> Result<(), Error> {
    let not_found = || Error(format!("no application named {id}"));
    if id.is_empty() || id.contains('/') {
        return Err(not_found());
    }
    let entry = ::apps::desktop_entry(id).ok_or_else(not_found)?;
    let args = entry
        .exec
        .as_deref()
        .and_then(::apps::exec_args)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| Error(format!("{id} has no command to start it")))?;
    let compositor = super::embedded::shared()?;
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]).stdin(Stdio::null());
    // nyaw の中のコンポジタへ接続させる環境変数（表示先、ツールキットの選択、IME）は、コンポジタが決める。
    compositor.configure_app(&mut command);
    if let Some(dir) = entry.path.as_deref().filter(|d| Path::new(d).is_dir()) {
        command.current_dir(dir);
    }
    // コンポジタが起動したプロセスを記録し、nyaw が終了する前に終了させる。
    compositor::spawn(&mut command, id).map_err(|e| Error(format!("cannot start {}: {e}", args[0])))
}

/// `apps` のうち、nyaw の外（デスクトップ）で動いているアプリの ID。ブラウザーや Kate のように、すでに動いている
/// プロセスに新しいウィンドウを開かせるアプリは、nyaw から起動してもデスクトップ側に開く。そのため、ランチャーは
/// 押せなくする。プロセスは、表示サーバーにつながっていて（`WAYLAND_DISPLAY` か `DISPLAY` がある）、nyaw の中の
/// コンポジタのものでないものを数える。アプリとは、`Exec` の最初の語、`StartupWMClass`、ID の最後の語の名前で
/// 照合する（`/proc/<pid>/comm` は 15 文字に切られている）。
pub(crate) fn running_outside(apps: &[InstalledApp]) -> HashSet<String> {
    // 起動の前置き（`env` など）は、アプリの名前にならない。
    const WRAPPERS: [&str; 9] = [
        "env", "sh", "bash", "flatpak", "snap", "python", "python3", "java", "electron",
    ];
    let ours = compositor::running_displays();
    let mut names: HashSet<String> = HashSet::new();
    let Ok(procs) = std::fs::read_dir("/proc") else {
        return HashSet::new();
    };
    for entry in procs.flatten() {
        let dir = entry.path();
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let Ok(environ) = std::fs::read(dir.join("environ")) else {
            continue;
        };
        let var = |name: &[u8]| {
            environ
                .split(|&b| b == 0)
                .find_map(|v| v.strip_prefix(name)?.strip_prefix(b"="))
                .map(|v| String::from_utf8_lossy(v).into_owned())
        };
        let (wayland, x11) = (var(b"WAYLAND_DISPLAY"), var(b"DISPLAY"));
        if wayland.is_none() && x11.is_none() {
            continue;
        }
        if let Some((socket, display)) = &ours
            && (wayland.as_deref() == Some(socket.as_str())
                || display.is_some() && x11.as_deref() == display.as_deref())
        {
            continue;
        }
        if let Ok(comm) = std::fs::read_to_string(dir.join("comm")) {
            names.insert(comm.trim().to_lowercase());
        }
        if let Some(exe) = std::fs::read_link(dir.join("exe"))
            .ok()
            .and_then(|e| e.file_name().map(|n| n.to_string_lossy().to_lowercase()))
        {
            names.insert(exe);
        }
    }
    apps.iter()
        .filter(|app| {
            let exec = ::apps::desktop_entry(&app.id)
                .and_then(|e| e.exec.as_deref().and_then(::apps::exec_args))
                .and_then(|args| args.into_iter().next())
                .map(|a| {
                    Path::new(&a)
                        .file_name()
                        .map_or(a.clone(), |n| n.to_string_lossy().into_owned())
                        .to_lowercase()
                })
                .filter(|a| !WRAPPERS.contains(&a.as_str()));
            let keys = exec
                .into_iter()
                .chain(app.exe.as_deref().map(str::to_lowercase))
                .chain(app.id.rsplit('.').next().map(str::to_lowercase));
            keys.into_iter().any(|key| {
                let short: String = key.chars().take(15).collect();
                names.contains(&key) || names.contains(&short)
            })
        })
        .map(|app| app.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_lines_become_arguments_without_field_codes() {
        assert_eq!(::apps::exec_args("firefox %u").unwrap(), ["firefox"]);
        assert_eq!(
            ::apps::exec_args(r#""/opt/My App/run" --name "say \"hi\"" 100%% %F"#).unwrap(),
            ["/opt/My App/run", "--name", r#"say "hi""#, "100%"]
        );
        assert_eq!(
            ::apps::exec_args(r#"sh -c "echo \$HOME""#).unwrap(),
            ["sh", "-c", "echo $HOME"]
        );
        assert_eq!(::apps::exec_args(r#"broken "quote"#), None);
    }

    /// 一覧には、メニューに表示し、nyaw から起動できるアプリだけを載せる。ウィンドウとの照合には StartupWMClass を使う。
    #[test]
    fn launching_rejects_paths_and_unknown_apps() {
        for id in ["", "../evil", "/usr/share/applications/x.desktop", "a/b"] {
            let error = launch(id).unwrap_err();
            assert_eq!(error.0, format!("no application named {id}"));
        }
        assert!(launch("nyaw-no-such-application-for-this-test").is_err());
    }
}
