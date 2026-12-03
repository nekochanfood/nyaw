//! Linux のアプリ情報の解決と起動。`.desktop` ファイル（Desktop Entry Specification）と、アイコンテーマの PNG を
//! 読む。起動したアプリは nyaw の中のコンポジタ（`compositor`）へ接続させる。

use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};

use crate::{Error, Icon, InstalledApp};

/// アイコンの一辺の上限（px）。
const ICON_PX: u32 = 64;
/// アイコンテーマで探す大きさ。[`ICON_PX`] 以上を小さい順に、続けて未満を大きい順に調べる。
const SIZES: [u32; 11] = [64, 96, 128, 192, 256, 512, 48, 32, 24, 22, 16];
/// 読み込むファイルの大きさの上限（バイト）。
const MAX_BYTES: u64 = 4 << 20;

pub(crate) fn installed_app(id: &str) -> Option<InstalledApp> {
    find(&os::data_search_dirs(), os::ui_language().as_deref(), id)
}

/// メニューに表示するアプリの一覧（端末で動くものは除く）。アイコンを読み込むため時間を要する。
pub(crate) fn installed_apps() -> Result<Vec<InstalledApp>, Error> {
    // 一覧を開いた利用者が最初のアプリを押すまでに、コンポジタを起動しておく。
    super::compositor::warm_up();
    Ok(list(&os::data_search_dirs(), os::ui_language().as_deref()))
}

/// アプリ（`.desktop` のファイル名）を起動し、nyaw の中のコンポジタへ接続させる。起動の完了は待たない。
pub(crate) fn launch(id: &str) -> Result<(), Error> {
    let not_found = || Error(format!("no application named {id}"));
    if id.is_empty() || id.contains('/') {
        return Err(not_found());
    }
    let dirs = os::data_search_dirs();
    let (_, entry) = by_file_name(&dirs, None, id).ok_or_else(not_found)?;
    let args = entry
        .exec
        .as_deref()
        .and_then(exec_args)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| Error(format!("{id} has no command to start it")))?;
    let compositor = super::compositor::shared()?;
    // xwayland-satellite がある場合に限り、Wayland に対応しないビルド（xcb だけの Qt など）を X11 へ退避させる。
    let x11 = compositor.x11().is_some();
    let mut command = Command::new(&args[0]);
    command
        .args(&args[1..])
        .stdin(Stdio::null())
        .env("WAYLAND_DISPLAY", compositor.socket())
        .env("XDG_SESSION_TYPE", "wayland")
        .env("GDK_BACKEND", if x11 { "wayland,x11" } else { "wayland" })
        .env(
            "QT_QPA_PLATFORM",
            if x11 { "wayland;xcb" } else { "wayland" },
        )
        .env(
            "SDL_VIDEODRIVER",
            if x11 { "wayland,x11" } else { "wayland" },
        )
        .env("MOZ_ENABLE_WAYLAND", "1")
        .env("ELECTRON_OZONE_PLATFORM_HINT", "wayland")
        .env_remove("WAYLAND_SOCKET");
    // X11 専用のアプリは xwayland-satellite を通して接続させる。無ければホストの X に出ないよう、DISPLAY を外す。
    match compositor.x11() {
        Some(display) => command.env("DISPLAY", display),
        None => command.env_remove("DISPLAY"),
    };
    // fcitx5 をコンポジタにつないだら、アプリには text-input-v3（X11 のアプリは xwayland-satellite の X での XIM）
    // で使わせる。ホストの IME へ D-Bus で直接つなぐと、変換候補の窓がホストの画面に出て、VR では見えない。
    // GTK には IM モジュールを指定せず、ホストから引き継いだ指定（fcitx など）だけを消す。GTK は、指定が無ければ
    // Wayland では text-input-v3 のモジュールを選ぶ。`wayland` を指定すると、GTK 3 は X11 で動くアプリにも Wayland の
    // モジュールを読み込み、右クリックのメニューなどで IM を使った時点で落ちる（X11 で動く Spotify）。
    if compositor.fcitx() {
        command
            .env_remove("GTK_IM_MODULE")
            .env("QT_IM_MODULE", "wayland");
        match compositor.xim() {
            Some(server) => command.env("XMODIFIERS", format!("@im={server}")),
            None => command.env_remove("XMODIFIERS"),
        };
    }
    if let Some(dir) = entry.path.as_deref().filter(|d| Path::new(d).is_dir()) {
        command.current_dir(dir);
    }
    let mut child = command
        .spawn()
        .map_err(|e| Error(format!("cannot start {}: {e}", args[0])))?;
    // 終了したアプリがゾンビとして残らないよう、終了を待つ。
    let _ = thread::Builder::new()
        .name("app-reaper".into())
        .spawn(move || child.wait());
    Ok(())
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
    let ours = super::compositor::running_displays();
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
    let dirs = os::data_search_dirs();
    apps.iter()
        .filter(|app| {
            let exec = by_file_name(&dirs, None, &app.id)
                .and_then(|(_, e)| e.exec.as_deref().and_then(exec_args))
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

/// `Exec` の値を引数に分ける。引用符と、ファイルや URL を表すフィールドコード（`%f`、`%U` など）を取り除く。
/// 閉じていない引用符があれば `None`。
fn exec_args(exec: &str) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut arg = String::new();
    let (mut quoted, mut started) = (false, false);
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => arg.push(chars.next()?),
            ' ' | '\t' if !quoted => {
                if started {
                    args.push(std::mem::take(&mut arg));
                    started = false;
                }
            }
            '%' => {
                // `%%` は % そのもの。それ以外はファイル・URL・アイコン・名前などを差し込むフィールドコードで、何も渡さない。
                if chars.next()? == '%' {
                    arg.push('%');
                }
                started = true;
            }
            c => {
                arg.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if started {
        args.push(arg);
    }
    // フィールドコードだけの引数（`%U` など）は、差し込む値が無いので除く。
    Some(args.into_iter().filter(|a| !a.is_empty()).collect())
}

pub(crate) fn themed_icon(value: &str) -> Option<Icon> {
    icon(&os::data_search_dirs(), value)
}

/// `.desktop` ファイルの `[Desktop Entry]` のうち、使用する項目。
#[derive(Debug, Default, PartialEq, Eq)]
struct Entry {
    name: String,
    /// 表示言語の名前（`Name[ja]` など）。
    localized: Option<String>,
    icon: Option<String>,
    wm_class: Option<String>,
    no_display: bool,
    hidden: bool,
    exec: Option<String>,
    /// 起動するときの作業ディレクトリ。
    path: Option<String>,
    terminal: bool,
    /// `Type`（`Application` 以外は起動できない）。
    kind: Option<String>,
}

fn parse(text: &str, language: Option<&str>) -> Entry {
    let mut entry = Entry::default();
    let mut inside = false;
    let localized_key = language.map(|l| format!("Name[{l}]"));
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| inside) else {
            continue;
        };
        let (key, value) = (key.trim_end(), value.trim_start().to_owned());
        match key {
            "Name" => entry.name = value,
            "Icon" => entry.icon = Some(value).filter(|v| !v.is_empty()),
            "StartupWMClass" => entry.wm_class = Some(value),
            "NoDisplay" => entry.no_display = value == "true",
            "Hidden" => entry.hidden = value == "true",
            "Exec" => entry.exec = Some(unescape(&value)),
            "Path" => entry.path = Some(unescape(&value)),
            "Terminal" => entry.terminal = value == "true",
            "Type" => entry.kind = Some(value),
            key if Some(key) == localized_key.as_deref() => entry.localized = Some(value),
            _ => {}
        }
    }
    entry
}

/// 文字列の値のエスケープ（`\s`、`\n`、`\t`、`\r`、`\\`）を戻す。
fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// `entry` を一覧に載せるアプリにする。
fn app(dirs: &[PathBuf], stem: String, entry: Entry) -> InstalledApp {
    let icon = entry.icon.as_deref().and_then(|i| icon(dirs, i));
    InstalledApp {
        name: entry.localized.unwrap_or(entry.name),
        // ウィンドウ（xdg_toplevel の app_id）との照合に使う。app_id は、StartupWMClass があればその値、無ければ
        // `.desktop` のファイル名と一致する。
        exe: Some(entry.wm_class.unwrap_or_else(|| stem.clone())),
        id: stem,
        icon,
    }
}

/// 起動できて、メニューに表示するアプリ。優先度の高いディレクトリのファイルが、後のディレクトリの同名のファイルを隠す。
fn list(dirs: &[PathBuf], language: Option<&str>) -> Vec<InstalledApp> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        let Ok(list) = fs::read_dir(dir.join("applications")) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = list.filter_map(|e| Some(e.ok()?.path())).collect();
        paths.sort();
        for path in paths {
            if path.extension().is_none_or(|e| e != "desktop") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !seen.insert(stem.to_owned()) {
                continue;
            }
            let Some(text) = read(&path) else {
                continue;
            };
            let entry = parse(&String::from_utf8_lossy(&text), language);
            let launchable = entry.kind.as_deref().is_none_or(|k| k == "Application")
                && entry.exec.as_deref().is_some_and(|e| !e.trim().is_empty());
            if entry.hidden
                || entry.no_display
                || entry.terminal
                || entry.name.is_empty()
                || !launchable
            {
                continue;
            }
            apps.push(app(dirs, stem.to_owned(), entry));
        }
    }
    apps
}

fn find(dirs: &[PathBuf], language: Option<&str>, id: &str) -> Option<InstalledApp> {
    // ID は他のプロセス（メディアプレイヤー）が申告する値であるため、パスとして解釈される文字を受け付けない。
    if id.is_empty() || id.contains('/') {
        return None;
    }
    let (stem, entry) = by_file_name(dirs, language, id).or_else(|| search(dirs, language, id))?;
    Some(app(dirs, stem, entry))
}

/// `<id>.desktop`。優先度の高いディレクトリのファイルが、後のディレクトリの同名のファイルを隠す。
fn by_file_name(dirs: &[PathBuf], language: Option<&str>, id: &str) -> Option<(String, Entry)> {
    let text = dirs
        .iter()
        .find_map(|d| read(&d.join("applications").join(format!("{id}.desktop"))))?;
    let entry = parse(&String::from_utf8_lossy(&text), language);
    (!entry.hidden && !entry.name.is_empty()).then(|| (id.to_owned(), entry))
}

/// ファイル名が一致しないアプリを、大文字と小文字を区別せずに、ファイル名、`StartupWMClass`、名前の順で照合する。
/// 同じ順位では、メニューに表示するエントリー、優先度の高いディレクトリ、ファイル名の順で先のものを選ぶ。
// ponytail: applications/ のサブディレクトリは調べない。必要になれば再帰的に走査する。
fn search(dirs: &[PathBuf], language: Option<&str>, id: &str) -> Option<(String, Entry)> {
    let wanted = id.to_lowercase();
    let same = |s: &str| s.to_lowercase() == wanted;
    let mut seen = HashSet::new();
    let mut best: Option<((u8, bool), String, Entry)> = None;
    for dir in dirs {
        let Ok(list) = fs::read_dir(dir.join("applications")) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = list.filter_map(|e| Some(e.ok()?.path())).collect();
        paths.sort();
        for path in paths {
            if path.extension().is_none_or(|e| e != "desktop") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !seen.insert(stem.to_owned()) {
                continue;
            }
            let Some(text) = read(&path) else {
                continue;
            };
            let entry = parse(&String::from_utf8_lossy(&text), language);
            if entry.hidden || entry.name.is_empty() {
                continue;
            }
            let rank = if same(stem) {
                0
            } else if entry.wm_class.as_deref().is_some_and(same) {
                1
            } else if same(&entry.name) {
                2
            } else {
                continue;
            };
            let score = (rank, entry.no_display);
            if best.as_ref().is_none_or(|(b, _, _)| score < *b) {
                best = Some((score, stem.to_owned(), entry));
            }
        }
    }
    best.map(|(_, stem, entry)| (stem, entry))
}

/// `Icon` の値（絶対パス、またはアイコン名）が指す画像。
// ponytail: 調べるのは hicolor テーマと pixmaps の PNG だけで、利用者が選んだテーマと SVG は読まない。必要になれば
// index.theme の解釈と SVG の描画を追加する。
fn icon(dirs: &[PathBuf], value: &str) -> Option<Icon> {
    if value.starts_with('/') {
        return decode(Path::new(value));
    }
    if value.contains('/') {
        return None;
    }
    let file = format!("{value}.png");
    let themed = SIZES.iter().flat_map(|size| {
        let file = &file;
        dirs.iter().map(move |d| {
            d.join(format!("icons/hicolor/{size}x{size}/apps"))
                .join(file)
        })
    });
    themed
        .chain(dirs.iter().map(|d| d.join("pixmaps").join(&file)))
        .find_map(|path| decode(&path))
}

fn decode(path: &Path) -> Option<Icon> {
    let mut image = image::load_from_memory(&read(path)?).ok()?;
    if image.width() > ICON_PX || image.height() > ICON_PX {
        image = image.thumbnail(ICON_PX, ICON_PX);
    }
    let rgba = image.into_rgba8();
    Some(Icon {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw().into(),
    })
}

/// 通常のファイルで、大きさが [`MAX_BYTES`] 以下のときだけ読む（FIFO やデバイスは、開くだけで待機し得る）。
fn read(path: &Path) -> Option<Vec<u8>> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 利用者とシステムの 2 つの検索先を持つ一時ディレクトリ。ドロップすると削除する。
    struct Data {
        root: PathBuf,
        dirs: Vec<PathBuf>,
    }

    impl Data {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("nyaw-apps-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let dirs = vec![root.join("user"), root.join("system")];
            for dir in &dirs {
                fs::create_dir_all(dir.join("applications")).unwrap();
            }
            Self { root, dirs }
        }

        fn entry(&self, dir: usize, stem: &str, body: &str) {
            let path = self.dirs[dir].join(format!("applications/{stem}.desktop"));
            fs::write(path, format!("[Desktop Entry]\nType=Application\n{body}\n")).unwrap();
        }

        fn png(&self, path: &Path, side: u32) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            image::RgbaImage::from_pixel(side, side, image::Rgba([1, 2, 3, 255]))
                .save(path)
                .unwrap();
        }

        fn find(&self, id: &str) -> Option<InstalledApp> {
            find(&self.dirs, Some("ja"), id)
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn only_the_main_group_is_read() {
        let entry = parse(
            "# comment\n[Desktop Entry]\nName = Player\nName[ja]=プレイヤー\nName[de]=Spieler\n\
             Icon=player\nStartupWMClass=PlayerWindow\nNoDisplay=true\n\
             [Desktop Action New]\nName=New Window\nIcon=other\n",
            Some("ja"),
        );
        assert_eq!(
            entry,
            Entry {
                name: "Player".into(),
                localized: Some("プレイヤー".into()),
                icon: Some("player".into()),
                wm_class: Some("PlayerWindow".into()),
                no_display: true,
                hidden: false,
                ..Entry::default()
            }
        );
    }

    #[test]
    fn exec_lines_become_arguments_without_field_codes() {
        assert_eq!(exec_args("firefox %u").unwrap(), ["firefox"]);
        assert_eq!(
            exec_args(r#""/opt/My App/run" --name "say \"hi\"" 100%% %F"#).unwrap(),
            ["/opt/My App/run", "--name", r#"say "hi""#, "100%"]
        );
        assert_eq!(
            exec_args(r#"sh -c "echo \$HOME""#).unwrap(),
            ["sh", "-c", "echo $HOME"]
        );
        assert_eq!(exec_args(r#"broken "quote"#), None);
        // 文字列の値のエスケープは、引数に分ける前に戻す。
        let entry = parse("[Desktop Entry]\nExec=run\\sthis --x\n", None);
        assert_eq!(
            exec_args(&entry.exec.unwrap()).unwrap(),
            ["run", "this", "--x"]
        );
    }

    /// 一覧には、メニューに表示し、nyaw から起動できるアプリだけを載せる。ウィンドウとの照合には StartupWMClass を使う。
    #[test]
    fn the_list_has_launchable_apps_shown_in_the_menu() {
        let data = Data::new("list");
        data.entry(
            1,
            "editor",
            "Name=Editor\nExec=editor %F\nStartupWMClass=Edit",
        );
        data.entry(0, "editor", "Name=User editor\nExec=editor");
        data.entry(1, "player", "Name=Player\nExec=player");
        data.entry(1, "handler", "Name=Handler\nExec=handler\nNoDisplay=true");
        data.entry(1, "top", "Name=Top\nExec=top\nTerminal=true");
        data.entry(1, "nothing", "Name=Nothing");
        fs::write(
            data.dirs[1].join("applications/link.desktop"),
            "[Desktop Entry]\nType=Link\nName=Link\nURL=https://example.com\n",
        )
        .unwrap();
        let apps = list(&data.dirs, None);
        let names: Vec<_> = apps
            .iter()
            .map(|a| (a.id.as_str(), a.name.as_str(), a.exe.as_deref()))
            .collect();
        assert_eq!(
            names,
            [
                ("editor", "User editor", Some("editor")),
                ("player", "Player", Some("player"))
            ]
        );
        assert_eq!(data.find("editor").unwrap().exe.as_deref(), Some("editor"));
        data.entry(
            0,
            "editor",
            "Name=User editor\nExec=editor\nStartupWMClass=Edit",
        );
        assert_eq!(data.find("editor").unwrap().exe.as_deref(), Some("Edit"));
    }

    #[test]
    fn the_users_file_hides_the_system_file_of_the_same_name() {
        let data = Data::new("shadow");
        data.entry(1, "player", "Name=System");
        assert_eq!(data.find("player").unwrap().name, "System");
        data.entry(0, "player", "Name=User\nName[ja]=利用者");
        assert_eq!(data.find("player").unwrap().name, "利用者");
        // Hidden は削除されたアプリを表し、システムのファイルへは戻らない。
        data.entry(0, "player", "Name=User\nHidden=true");
        assert_eq!(data.find("player"), None);
    }

    /// Spotify のように、プレイヤーが申告する名前と `.desktop` のファイル名が異なるアプリがある。
    #[test]
    fn apps_are_matched_by_window_class_and_name_when_the_file_name_differs() {
        let data = Data::new("match");
        data.entry(1, "a-by-name", "Name=Spotify");
        data.entry(
            1,
            "spotify-launcher",
            "Name=Spotify (Launcher)\nStartupWMClass=Spotify",
        );
        let app = data.find("spotify").unwrap();
        assert_eq!(
            app.id, "spotify-launcher",
            "StartupWMClass は名前より優先する"
        );
        assert_eq!(app.name, "Spotify (Launcher)");

        data.entry(1, "chromium-based", "Name=Helium");
        assert_eq!(data.find("helium").unwrap().id, "chromium-based");
        data.entry(1, "Helium", "Name=Something else");
        assert_eq!(
            data.find("helium").unwrap().id,
            "Helium",
            "ファイル名は大文字と小文字を区別せず、最も優先する"
        );
        assert_eq!(data.find("unknown"), None);
    }

    #[test]
    fn entries_shown_in_the_menu_come_first() {
        let data = Data::new("nodisplay");
        data.entry(0, "a-handler", "Name=Player\nNoDisplay=true");
        data.entry(1, "z-app", "Name=Player");
        assert_eq!(data.find("player").unwrap().id, "z-app");
    }

    #[test]
    fn ids_that_look_like_paths_are_rejected() {
        let data = Data::new("traversal");
        fs::write(
            data.dirs[0].join("secret.desktop"),
            "[Desktop Entry]\nName=S\n",
        )
        .unwrap();
        assert_eq!(data.find("../secret"), None);
        assert_eq!(data.find(""), None);
    }

    #[test]
    fn icons_come_from_an_absolute_path_or_the_closest_theme_size() {
        let data = Data::new("icons");
        let absolute = data.root.join("icon-without-extension");
        // 拡張子の無いファイルも、内容から形式を判定する。
        data.png(&data.root.join("source.png"), 256);
        fs::rename(data.root.join("source.png"), &absolute).unwrap();
        data.entry(0, "abs", &format!("Name=A\nIcon={}", absolute.display()));
        let icon = data.find("abs").unwrap().icon.unwrap();
        assert_eq!((icon.width, icon.height), (64, 64), "64px に縮小する");

        data.entry(0, "themed", "Name=T\nIcon=themed");
        let theme =
            |size: u32| data.dirs[1].join(format!("icons/hicolor/{size}x{size}/apps/themed.png"));
        data.png(&data.dirs[1].join("pixmaps/themed.png"), 10);
        assert_eq!(data.find("themed").unwrap().icon.unwrap().width, 10);
        data.png(&theme(32), 32);
        assert_eq!(data.find("themed").unwrap().icon.unwrap().width, 32);
        data.png(&theme(48), 48);
        assert_eq!(data.find("themed").unwrap().icon.unwrap().width, 48);
        data.png(&theme(128), 128);
        assert_eq!(data.find("themed").unwrap().icon.unwrap().width, 64);

        data.entry(0, "svg", "Name=S\nIcon=missing");
        assert_eq!(data.find("svg").unwrap().icon, None);
    }
}
