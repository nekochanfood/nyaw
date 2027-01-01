//! リリースの取得と更新の適用。GitHub のリリース一覧を取得してパースし、実行中のビルドと同じ配布形式の
//! アセット（インストーラー）をダウンロードしてサイズと SHA-256 を検証し、適用する。通信・ファイル・プロセスを扱うため、
//! 上位層（`updater`）はこれを呼ぶだけで、OS の API を直接使わない。配布形式とファイル名の規則は、このクレートの中だけで扱う。

use std::fmt::Display;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use sha2::{Digest, Sha256};

#[cfg(any(test, feature = "test-support"))]
pub mod fake;
#[cfg(target_os = "linux")]
mod linux;
mod package;
pub use package::{Package, UpdateInfo};

/// リリース一覧のサイズと、インストーラーのサイズ上限。
const MAX_LIST: u64 = 4 << 20;
const MAX_INSTALLER: u64 = 512 << 20;
/// ページ送りが終わらない場合も、無制限にリクエストしない。
const MAX_PAGES: usize = 100;
/// 一覧・インストーラーの取得タイムアウト。
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// 新しいリリース。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// バージョン（タグから v を除いた文字列。`2026.0.1-beta.1` など）とビルド番号。
    pub version: String,
    pub build: u32,
    /// リリースの名前（無ければタグ）と本文（Markdown）。
    pub title: String,
    pub notes: String,
    /// 公開日時（ISO 8601）とリリースページの URL。
    pub published_at: Option<String>,
    pub page: String,
    /// プレリリース（GitHub のフラグ。alpha・beta など）。ナイトリーチャンネルにのみ推奨する。
    pub prerelease: bool,
    pub installer: Installer,
}

/// リリースに付属するインストーラー。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installer {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// GitHub が提供する SHA-256（16進。アセットの `digest`）。未提供の場合は検証不可のため、推奨も実行もしない。
    pub sha256: String,
}

/// リリースノート末尾の非表示注釈 `<!-- <識別子>-build: <番号> -->`（リリースの発行時に追加する）からビルド番号を読み取る。
/// ファイル名には含めない。GitHub の画面は HTML コメントをレンダリングしない。
pub fn notes_build(notes: &str) -> Option<u32> {
    let (_, rest) = notes.rsplit_once(&format!("<!-- {}-build:", os::app().id))?;
    rest.split_once("-->")?.0.trim().parse().ok()
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    published_at: Option<String>,
    html_url: String,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    size: u64,
    browser_download_url: String,
    digest: Option<String>,
}

/// GitHub のリリース一覧（API の JSON）をパースする。下書きと、`package` のインストーラー・SHA-256・ビルド番号の
/// いずれかが欠けたものは除外する。
pub fn parse_releases(json: &[u8], package: Package) -> Result<Vec<Release>, String> {
    let list: Vec<ApiRelease> =
        serde_json::from_slice(json).map_err(|e| format!("cannot read the release list: {e}"))?;
    Ok(list
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let build = notes_build(r.body.as_deref()?)?;
            let asset = r.assets.iter().find(|a| package.matches(&a.name))?;
            let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?.to_owned();
            Some(Release {
                version: r
                    .tag_name
                    .strip_prefix('v')
                    .unwrap_or(&r.tag_name)
                    .to_owned(),
                build,
                title: r
                    .name
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| r.tag_name.clone()),
                notes: r.body.unwrap_or_default(),
                published_at: r.published_at,
                page: r.html_url,
                prerelease: r.prerelease,
                installer: Installer {
                    name: asset.name.clone(),
                    url: asset.browser_download_url.clone(),
                    size: asset.size,
                    sha256,
                },
            })
        })
        .collect())
}

/// 更新の検証用に、リリース一覧の URL を差し替える環境変数（接頭辞は [`os::env`]）。ループバックの URL だけを受け付ける。
const URL_OVERRIDE: &str = "UPDATE_URL";

/// `http://127.0.0.1:<ポート>/...` の形式の URL。それ以外のホストは、差し替え先として使わない。
fn loopback(url: String) -> Option<String> {
    let (port, _) = url.strip_prefix("http://127.0.0.1:")?.split_once('/')?;
    (!port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())).then_some(url)
}

/// 更新の取得元。リリース一覧と、そこから取得するアセットの配布形式をペアにする。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    url: String,
    package: Package,
}

impl Feed {
    /// 実行中のビルドの取得元。配布物から起動していないビルド（`cargo build` の成果物など）と、取得元のリポジトリが
    /// ないビルドは `None` であり、新しいリリースを確認しない。
    pub fn installed() -> Option<Self> {
        let package = Package::current()?;
        Some(Self {
            url: releases_url()?,
            package,
        })
    }

    /// 見つけたリリースをダウンロードして適用できるか（[`Package::self_updating`]）。できなければ通知だけに使う。
    pub fn self_updating(&self) -> bool {
        self.package.self_updating()
    }
}

/// リリース一覧を返す GitHub API の URL。リポジトリは、配布物の更新情報（[`UpdateInfo`]）があればその値、
/// なければアプリの識別情報の `repository` とする。どちらもなければ `None`。環境変数 [`URL_OVERRIDE`] にループバックの
/// URL があれば、その値を返す。
fn releases_url() -> Option<String> {
    if let Some(url) = os::env(URL_OVERRIDE).and_then(loopback) {
        return Some(url);
    }
    #[cfg(target_os = "linux")]
    if let Some(info) = UpdateInfo::installed() {
        return Some(github_releases(&info.repository));
    }
    os::app().repository.map(repository_releases)
}

/// リポジトリの URL（`https://github.com/<所有者>/<名前>`）から、リリース一覧の URL を作成する。
fn repository_releases(url: &str) -> String {
    let url = url.trim_end_matches('/');
    github_releases(url.trim_start_matches("https://github.com/"))
}

fn github_releases(repository: &str) -> String {
    format!("https://api.github.com/repos/{repository}/releases?per_page=100")
}

/// `feed` のすべてのページを取得する（どれを推奨するかは呼び出し側が決める）。別スレッドで呼び出す。
pub fn check(feed: &Feed) -> Result<Vec<Release>, String> {
    static GITHUB_RESET: Mutex<Option<SystemTime>> = Mutex::new(None);
    if feed.url.starts_with("https://api.github.com/") {
        check_pages(feed, &GITHUB_RESET)
    } else {
        check_pages(feed, &Mutex::new(None))
    }
}

/// 一覧の取得中に内容が変わった場合のエラー。途中で変わった一覧は完全とは限らないため返さない。
const CHANGED: &str = "the release list changed while it was being fetched";

fn page_url(base: Option<&str>, url: &str, size: usize, page: usize) -> String {
    let mut url = base.map_or_else(|| url.to_owned(), |url| format!("{url}?per_page={size}"));
    if page != 1 {
        let separator = if url.contains('?') { '&' } else { '?' };
        url.push_str(&format!("{separator}page={page}"));
    }
    url
}

/// 1ページを取得する（次ページの有無と、最大表示分より1バイト多いところまで読んだ本文）。
/// クールダウン中と全体の期限を超過した場合は取得せずにエラーを返す。失敗応答でも、使える
/// リセット時刻があればクールダウンを記録する。
fn fetch_page(
    cooldown: &Mutex<Option<SystemTime>>,
    deadline: Instant,
    url: &str,
) -> Result<(bool, Vec<u8>), String> {
    if let Some(wait) = cooldown
        .lock()
        .unwrap()
        .and_then(|t| t.duration_since(SystemTime::now()).ok())
    {
        return Err(format!(
            "GitHub rate limit: retry in {} seconds",
            wait.as_secs() + 1
        ));
    }
    let timeout = deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or("release list request timed out")?;
    let mut response = agent(timeout)
        .get(url)
        .config()
        .http_status_as_error(false)
        .build()
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("cannot reach {url}: {e}"))?;
    let headers = response.headers();
    let number = |name: &str| headers.get(name)?.to_str().ok()?.parse::<u64>().ok();
    let status = response.status().as_u16();
    let exhausted = number("x-ratelimit-remaining") == Some(0);
    if exhausted || matches!(status, 403 | 429) {
        let reset = exhausted
            .then(|| number("x-ratelimit-reset"))
            .flatten()
            .and_then(|epoch| UNIX_EPOCH.checked_add(Duration::from_secs(epoch)));
        let retry = number("retry-after")
            .and_then(|secs| SystemTime::now().checked_add(Duration::from_secs(secs)));
        if let Some(until) = reset.max(retry) {
            let mut current = cooldown.lock().unwrap();
            *current = Some(current.map_or(until, |old| old.max(until)));
        }
    }
    if !response.status().is_success() {
        return Err(format!("cannot fetch release list: HTTP {status}"));
    }
    // Link の URL は使わず、同じ取得元にページ番号だけを加える。
    let next = response.headers().get_all("link").iter().any(|header| {
        header.to_str().is_ok_and(|value| {
            value.split(',').any(|link| {
                link.split(';').skip(1).any(|param| {
                    param.trim().strip_prefix("rel=").is_some_and(|rel| {
                        rel.trim_matches('"')
                            .split_whitespace()
                            .any(|r| r == "next")
                    })
                })
            })
        })
    });
    let mut body = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_LIST + 1)
        .read_to_end(&mut body)
        .map_err(err)?;
    Ok((next, body))
}

fn check_pages(feed: &Feed, cooldown: &Mutex<Option<SystemTime>>) -> Result<Vec<Release>, String> {
    let deadline = Instant::now() + LIST_TIMEOUT;
    let mut releases = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let base = feed.url.strip_suffix("?per_page=100");
    let (mut page, mut size) = (1, 100);
    // 最初に取得できたページの大きさと、そのリリースのページ URL の並び。最後にもう一度先頭を取得して比べる。
    let mut first: Option<(usize, Vec<String>)> = None;
    let mut pages = 0usize;
    let mut attempts = 0usize;
    for _ in 0..MAX_PAGES {
        attempts += 1;
        let url = page_url(base, &feed.url, size, page);
        let (next, body) = fetch_page(cooldown, deadline, &url)?;
        if body.len() as u64 > MAX_LIST {
            if base.is_some() && size > 1 {
                // 読み込み済みの件数を保ち、同じ開始位置から小さいページで再試行する。
                let smaller = match size {
                    100 => 25,
                    25 => 5,
                    _ => 1,
                };
                page = (page - 1) * (size / smaller) + 1;
                size = smaller;
                continue;
            }
            return Err(format!(
                "the release list page is larger than {MAX_LIST} bytes"
            ));
        }
        let parsed = parse_releases(&body, feed.package)?;
        let ids: Vec<String> = parsed.iter().map(|r| r.page.clone()).collect();
        // ページの途中で一覧が変わると、境界で同じリリースが二度現れることがある。
        if ids.iter().any(|id| !seen.insert(id.clone())) {
            return Err(CHANGED.into());
        }
        if first.is_none() {
            first = Some((size, ids));
        }
        pages += 1;
        releases.extend(parsed);
        if Instant::now() >= deadline {
            return Err("release list request timed out".into());
        }
        if !next {
            // 途中で先頭のリリースが削除・追加されると、境界を越えたリリースが欠けることがある。
            // 複数ページを読んだ場合は先頭をもう一度取得し、変わっていれば結果を返さない。
            // 取得中にクォータを使い切った場合は検証もできないため、検証せずに返す。
            let cooled = cooldown
                .lock()
                .unwrap()
                .and_then(|t| t.duration_since(SystemTime::now()).ok())
                .is_some();
            if pages > 1
                && attempts < MAX_PAGES
                && !cooled
                && let Some((first_size, first_ids)) = &first
            {
                let url = page_url(base, &feed.url, *first_size, 1);
                let (_, verified) = fetch_page(cooldown, deadline, &url)?;
                if verified.len() as u64 > MAX_LIST {
                    return Err(CHANGED.into());
                }
                let verified_ids: Vec<String> = parse_releases(&verified, feed.package)?
                    .iter()
                    .map(|r| r.page.clone())
                    .collect();
                if verified_ids != *first_ids {
                    return Err(CHANGED.into());
                }
            }
            return Ok(releases);
        }
        page += 1;
    }
    Err(format!("the release list exceeds {MAX_PAGES} pages"))
}

/// `release` のインストーラーを `dir` にダウンロードし、サイズと SHA-256 を検証する。ダウンロード済みバイト数を `progress` に書き込む。
/// 不一致の場合はファイルを削除してエラーを返す。ネットワークとファイルアクセスを伴うため別スレッドで呼び出す。
pub fn download(release: &Release, dir: &Path, progress: &AtomicU64) -> Result<PathBuf, String> {
    let installer = &release.installer;
    if !Package::of(&installer.name).is_some_and(Package::self_updating)
        || installer.size > MAX_INSTALLER
    {
        return Err(format!("refusing to download {}", installer.name));
    }
    let cached = dir.join(&installer.name);
    if verify(&cached, installer).is_ok() {
        progress.store(installer.size, Ordering::Relaxed);
        return Ok(cached);
    }
    let mut response = agent(DOWNLOAD_TIMEOUT)
        .get(&installer.url)
        .call()
        .map_err(|e| format!("cannot download {}: {e}", installer.url))?;
    fs::create_dir_all(dir).map_err(err)?;
    let path = dir.join(&installer.name);
    let result = (|| {
        let mut file = fs::File::create(&path).map_err(err)?;
        verified_copy(
            response.body_mut().as_reader(),
            &mut file,
            installer,
            progress,
        )
    })();
    match result {
        Ok(()) => Ok(path),
        Err(e) => {
            let _ = fs::remove_file(&path);
            Err(e)
        }
    }
}

/// 保存後の差し替えや破損を検出する。
fn verify(path: &Path, installer: &Installer) -> Result<(), String> {
    if installer.size > MAX_INSTALLER
        || Package::of(&installer.name).is_none()
        || path.file_name() != Some(installer.name.as_ref())
    {
        return Err("invalid installer".into());
    }
    let file = fs::File::open(path).map_err(err)?;
    verified_copy(file, std::io::sink(), installer, &AtomicU64::new(0))
}

fn verified_copy(
    reader: impl Read,
    mut file: impl Write,
    installer: &Installer,
    progress: &AtomicU64,
) -> Result<(), String> {
    let mut reader = reader.take(installer.size + 1);
    let (mut hash, mut buf, mut total) = (Sha256::new(), vec![0; 64 << 10], 0u64);
    loop {
        let n = reader.read(&mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(err)?;
        total += n as u64;
        progress.store(total, Ordering::Relaxed);
    }
    if total != installer.size {
        return Err(format!(
            "downloaded {total} bytes, expected {}",
            installer.size
        ));
    }
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let want = &installer.sha256;
    if want.is_empty() || !want.eq_ignore_ascii_case(&digest) {
        return Err(format!(
            "the installer does not match sha256 {want:?} (got {digest})"
        ));
    }
    Ok(())
}

/// インストーラーに渡す引数: ウィザードもメッセージも表示せずにインストールし（ユーザー単位のため UAC も不要）、`pid` のプロセス
/// （このアプリ）の終了を待ってからファイルを入れ替え、完了後 `relaunch`（`--novr` など）で再起動する（アプリのインストーラーが行う）。
/// インストーラーは引数を空白で結合して再渡しするため、空白・引用符を含むものは除外する。
pub fn installer_args(pid: u32, relaunch: impl IntoIterator<Item = String>) -> Vec<String> {
    let flags = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"];
    let mut args: Vec<String> = flags.map(String::from).to_vec();
    let plain = |a: &String| !a.is_empty() && !a.contains(|c: char| c.is_whitespace() || c == '"');
    let relaunch: Vec<String> = relaunch.into_iter().filter(plain).collect();
    args.extend([
        format!("/WAITPID={pid}"),
        "/RELAUNCH=1".into(),
        format!("/ARGS={}", relaunch.join(" ")),
    ]);
    args
}

/// Windows のインストーラーがログを書く先（ダウンロードしたインストーラーと同じディレクトリー）。
fn installer_log(path: &Path) -> PathBuf {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join("installer.log"),
        _ => PathBuf::from("installer.log"),
    }
}

/// Windows のインストーラーに渡す引数。終了確認で更新を中止した場合の理由が実際の更新でも
/// ログに残るよう、`/LOG` でインストーラーの隣を指定する。
fn setup_args(path: &Path, pid: u32, relaunch: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut args = installer_args(pid, relaunch);
    args.push(format!("/LOG={}", installer_log(path).display()));
    args
}

/// ダウンロード済みの `installer`（`path`）を適用し、現在と同じ引数で再起動させる。呼び出し側は、成功後にアプリを終了する。
/// Linux では AppImage の置き換えが終わるまで戻らないため、別スレッドで呼び出す。
pub fn run_installer(path: &Path, installer: &Installer) -> Result<(), String> {
    start_installer(path, installer, std::env::args().skip(1))
}

/// [`run_installer`] と同じ処理を行い、`relaunch` の引数で再起動させる。Windows ではインストーラーを起動して完了を待たずに
/// 戻る（インストーラーがアプリの終了を待つ）。
pub fn start_installer(
    path: &Path,
    installer: &Installer,
    relaunch: impl IntoIterator<Item = String>,
) -> Result<(), String> {
    let package = Package::of(&installer.name)
        .ok_or_else(|| format!("unknown package: {}", installer.name))?;
    if package == Package::WindowsSetup {
        return std::process::Command::new(path)
            .args(setup_args(path, std::process::id(), relaunch))
            .spawn()
            .map(drop)
            .map_err(|e| format!("cannot start {}: {e}", path.display()));
    }
    #[cfg(target_os = "linux")]
    {
        let exe = linux::apply(package, path)?;
        linux::relaunch(&exe, relaunch)
    }
    #[cfg(not(target_os = "linux"))]
    Err(format!("{} cannot be installed on this OS", installer.name))
}

#[cfg(windows)]
use os::side_by_side;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
/// 設定やログを開く前に呼ぶ。新版を起動した場合は true を返すので呼び出し元は終了する。
pub fn redirect(build: u32) -> Result<bool, String> {
    windows::redirect(&std::env::current_exe().map_err(err)?, build).map_err(err)
}

/// [`restart`] で起動されたプロセスなら、呼び出し元の終了を待つ。[`redirect`] を呼ぶなら、その中で待つので要らない。
#[cfg(windows)]
pub fn wait_previous() -> Result<(), String> {
    windows::wait_previous().map(drop).map_err(err)
}

/// 新版が起動した後に、以前のビルドのうち使用中でないものを削除する。
#[cfg(windows)]
pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = windows::cleanup(&exe);
    }
}

#[derive(Debug)]
pub enum InstallError {
    Download(String),
    Apply(String),
}

pub type Apply = fn(&Path, &Release) -> Result<PathBuf, String>;

/// ダウンロード済みのファイルを再検証してから適用し、次回起動時に確認するビルド番号を記録する。
/// 成功すると再起動に使うパスを返す。呼び出し元は終了しない。
pub fn install(
    path: &Path,
    release: &Release,
    dir: &Path,
    apply: Apply,
) -> Result<PathBuf, InstallError> {
    verify(path, &release.installer).map_err(InstallError::Download)?;
    record_attempt(dir, release.build)
        .map_err(|e| InstallError::Apply(format!("cannot record the update attempt: {e}")))?;
    apply(path, release)
        .inspect_err(|_| remove_attempt(dir))
        .map_err(InstallError::Apply)
}

/// `install` に渡す標準の適用処理。
pub fn apply(path: &Path, release: &Release) -> Result<PathBuf, String> {
    #[cfg(windows)]
    return windows::stage(&os::launch_path().map_err(err)?, path, release.build).map_err(err);
    #[cfg(target_os = "linux")]
    {
        let package = Package::of(&release.installer.name).ok_or("unknown package")?;
        linux::apply(package, path)
    }
}

/// 現在のプロセスの終了を待ってから起動する。引数の選択はアプリが行う。
pub fn restart(exe: &Path, args: impl IntoIterator<Item = String>) -> Result<(), String> {
    #[cfg(windows)]
    return windows::restart(exe, args).map_err(err);
    #[cfg(target_os = "linux")]
    linux::relaunch(exe, args)
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        // GitHub の API は User-Agent のないリクエストを拒否する。
        .user_agent(os::app().user_agent())
        .build()
        .into()
}

fn err(e: impl Display) -> String {
    e.to_string()
}

/// インストーラーを起動する直前に記録する、完了していない更新の対象ビルドを書いたファイルの名前。
/// インストーラーが終了確認で中止してもアプリは終了するため、次回起動時にこの記録から
/// 「更新が完了しなかった」ことを区別する。対象ビルド以上で起動した場合は成功として消す。
pub const UPDATE_ATTEMPT: &str = "update-attempt";

/// [`UPDATE_ATTEMPT`] のパス。
pub fn attempt_path(dir: &Path) -> PathBuf {
    dir.join(UPDATE_ATTEMPT)
}

/// 完了していない更新の記録を書く。呼び出し側は起動の直前に呼ぶ。
pub fn record_attempt(dir: &Path, build: u32) -> Result<(), String> {
    fs::create_dir_all(dir)
        .and_then(|()| fs::write(attempt_path(dir), format!("{build}\n")))
        .map_err(err)
}

/// 完了していない更新の記録を消す。
pub fn remove_attempt(dir: &Path) {
    let _ = fs::remove_file(attempt_path(dir));
}

/// 完了しておらず、`current` より新しい対象ビルドの記録があればそれを返す。
/// 記録まで達した起動では消し、壊れた記録も消す。
pub fn pending_attempt(dir: &Path, current: u32) -> Option<u32> {
    let text = fs::read_to_string(attempt_path(dir)).ok()?;
    match text.trim().parse::<u32>() {
        Ok(build) if build > current => Some(build),
        _ => {
            remove_attempt(dir);
            None
        }
    }
}

/// インストーラーの既定のダウンロード先。Linux の一時ディレクトリーはユーザー間で共有されるため、ユーザーのデータの下にする。
pub fn download_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(dir) = os::data_dir() {
        return dir.join("update");
    }
    std::env::temp_dir().join(format!("{}-update", os::app().id))
}

#[cfg(test)]
mod tests;
