//! インストール済みアプリの解決と、Windows での起動。アプリ ID から名前・実行ファイル名・アイコンを引く。
//! Linux では起動しない（内蔵コンポジターへの接続設定とプロセス管理は `desktop` が持つ）ため、
//! 起動に必要な項目の取得（[`desktop_entry`]）だけをここに置く。

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(any(test, feature = "test-support"))]
use std::sync::Mutex;
use std::{fmt, sync::mpsc, thread};

pub use pixels::Icon;

/// 解決の失敗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// 実行ファイル名を照合するためのキー（小文字化して拡張子 `.exe` を除去する。"Chrome.exe" → "chrome"）。
pub fn app_key(exe: &str) -> String {
    let exe = exe.to_ascii_lowercase();
    exe.strip_suffix(".exe").map(str::to_owned).unwrap_or(exe)
}

/// インストールされているアプリ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    pub name: String,
    /// 起動に使うバックエンド固有の ID。
    pub id: String,
    /// 実行ファイル名（"chrome.exe" など）。起動中のウィンドウと照合する。取得不可であれば `None`。
    pub exe: Option<String>,
    pub icon: Option<Icon>,
}

impl InstalledApp {
    /// ウィンドウ（`app` はウィンドウの申告するアプリ識別子、`name` はタイトル）がこのアプリのものか。
    /// 実行ファイル名で判定し、判定不可のアプリ（ストアのアプリなど）はウィンドウの名前にアプリの名前を含むかで判定する。
    /// Linux では、ウィンドウの app_id が ID（`.desktop` のファイル名）と一致するものも含める。
    pub fn owns_window(&self, app: Option<&str>, name: &str) -> bool {
        match &self.exe {
            Some(exe) => {
                app.is_some_and(|a| a.eq_ignore_ascii_case(exe) || a.eq_ignore_ascii_case(&self.id))
            }
            None => {
                let name_lower = self.name.to_lowercase();
                !name_lower.is_empty() && name.to_lowercase().contains(&name_lower)
            }
        }
    }
}

/// アプリの一覧の取得。アイコンを読み込むため時間を要する。フレームループで待機しない。
pub struct InstalledApps(Receiver<Result<Vec<InstalledApp>, Error>>);

type Receiver<T> = mpsc::Receiver<T>;

impl InstalledApps {
    pub fn refresh() -> Result<Self, Error> {
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("installed-apps".into())
            .spawn(move || {
                let _ = tx.send(installed_apps().map(|mut apps| {
                    apps.sort_by_key(|a| a.name.to_lowercase());
                    apps
                }));
            })
            .map_err(|e| Error(e.to_string()))?;
        Ok(Self(rx))
    }

    pub fn poll(&self) -> Option<Result<Vec<InstalledApp>, Error>> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(Error("installed app worker stopped".into())))
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
static SAMPLE_APPS: Mutex<Option<Vec<InstalledApp>>> = Mutex::new(None);

/// これ以降の [`installed_apps`] / [`InstalledApps`] が返すアプリ一覧を差し替える（撮影やテスト用）。
#[cfg(any(test, feature = "test-support"))]
pub fn set_installed_apps(apps: Option<Vec<InstalledApp>>) {
    *SAMPLE_APPS.lock().unwrap() = apps;
}

/// メニューに表示するアプリの一覧（アイコン込み）。シェルへの問い合わせやファイルの読み込みで待機するため、
/// フレームループでは呼び出さない（別スレッドの [`InstalledApps`] を使う）。
pub fn installed_apps() -> Result<Vec<InstalledApp>, Error> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(apps) = SAMPLE_APPS.lock().unwrap().clone() {
        return Ok(apps);
    }
    #[cfg(windows)]
    return windows::installed_apps();
    #[cfg(target_os = "linux")]
    return linux::installed_apps();
    #[cfg(not(any(windows, target_os = "linux")))]
    Err(Error(
        "listing apps is not available on this platform yet".into(),
    ))
}

/// アプリ（[`InstalledApp::id`] と同じ ID）の名前・実行ファイル名・アイコン。一覧に無いアプリは `None`。
/// シェルへの問い合わせやファイルの読み込みで待機するため、フレームループでは呼び出さない。
pub fn installed_app(id: &str) -> Option<InstalledApp> {
    #[cfg(windows)]
    return windows::installed_app(id);
    #[cfg(target_os = "linux")]
    return linux::installed_app(id);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = id;
        None
    }
}

/// アプリ（[`InstalledApp::id`] と同じ ID）のスタートメニューのアイコン（64px）。Windows 以外では `None`。
/// シェルに問い合わせて待機するため、フレームループでは呼び出さない。
pub fn app_icon(id: &str) -> Option<Icon> {
    #[cfg(windows)]
    return windows::app_icon(id);
    #[cfg(not(windows))]
    {
        let _ = id;
        None
    }
}

/// `.desktop` の `Icon` と同じ形式の値（画像の絶対パス、またはアイコン名）が指す画像（64px 以内）。Linux 以外では `None`。
/// ファイルの読み込みで待機するため、フレームループでは呼び出さない。
pub fn themed_icon(value: &str) -> Option<Icon> {
    #[cfg(target_os = "linux")]
    return linux::themed_icon(value);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = value;
        None
    }
}

/// アプリ（[`InstalledApp::id`] と同じ ID）を起動する（アプリの起動完了は待たない）。Windows のみ。
/// Linux では内蔵コンポジターへの接続設定が必要なため、`desktop` が起動する。
#[cfg(windows)]
pub fn launch(id: &str) -> Result<(), Error> {
    windows::launch(id)
}

/// 起動に使う `.desktop` の項目（起動コマンドと作業ディレクトリー）。Linux の起動は `desktop` が行う。
#[cfg(target_os = "linux")]
pub use linux::desktop_entry;

/// `Exec` の値を引数に分ける（引用符とフィールドコードを取り除く）。Linux の起動は `desktop` が行うため、分け方だけをここに置く。
#[cfg(target_os = "linux")]
pub use linux::exec_args;

/// [`desktop_entry`] の結果。
#[cfg(target_os = "linux")]
pub use linux::DesktopEntry;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_apps_override_installed_apps() {
        let sample = vec![InstalledApp {
            name: "Notes".into(),
            id: "notes".into(),
            exe: Some("notes.exe".into()),
            icon: None,
        }];
        set_installed_apps(Some(sample.clone()));
        let got = installed_apps().unwrap();
        set_installed_apps(None);
        assert_eq!(got, sample);
    }

    /// 一覧を取得するスレッドが結果を返さずに終わったら、待ち続けずに失敗を返す。
    #[test]
    fn a_worker_that_ended_without_a_result_is_an_error() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let pending = InstalledApps(receiver);
        assert_eq!(pending.poll(), None);
        drop(sender);
        let error = pending.poll().unwrap().unwrap_err();
        assert_eq!(error.to_string(), "installed app worker stopped");
    }
}
