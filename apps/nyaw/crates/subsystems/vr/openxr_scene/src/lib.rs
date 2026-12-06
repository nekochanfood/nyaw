//! OpenXR の実行中のゲーム（主アプリ）の候補。OpenXR には主アプリのプロセスを知る API が無いので、推定する。
//!
//! このクレートは、どのランタイムにも共通の部分を持つ。使用中のランタイムのライブラリ（`libopenxr_wivrn.so`、
//! `libopenxr_monado.so` など）を読み込んでいる、自分以外のプロセスを探す。主アプリのほか、ほかのオーバーレイも含まれる。
//!
//! ランタイムが主アプリの有無や名前を知らせる手段を持つなら、[`PrimaryProbe`] を実装したクレートを [`Opener`] として
//! [`Clients::watch`] へ渡すと、候補を絞り込める（例: Monado 系は `monado` クレート）。ランタイム別の処理は、このクレートに
//! 入れない。最終的にウィンドウを持つものへ絞るのは呼び出し側が行う。

#[cfg(target_os = "linux")]
mod watch;

use std::path::Path;
use std::sync::{Arc, Mutex};

/// ランタイムが知らせる、主アプリの状態。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Primary {
    /// ランタイムに問い合わせる手段が無いか、問い合わせに失敗した。
    #[default]
    Unknown,
    /// 主アプリが無い。
    Absent,
    /// 主アプリがあり、そのアプリ名（`XrApplicationInfo` の `applicationName`）。
    Named(String),
}

/// ランタイム固有の手段で、主アプリの状態を調べる。背景のスレッドで繰り返し呼ばれる。
pub trait PrimaryProbe: Send {
    fn primary(&mut self) -> Primary;
}

/// 使用中のランタイムのライブラリのパスから、そのランタイム用の [`PrimaryProbe`] を作る。対応しないランタイムなら `None`。
pub type Opener = fn(runtime_library: &Path) -> Option<Box<dyn PrimaryProbe>>;

/// ランタイムのライブラリを読み込んでいるプロセスと、その名前（`/proc/<pid>/comm`）。
pub(crate) type Processes = Vec<(u32, String)>;

#[derive(Default)]
pub(crate) struct Shared {
    pub(crate) processes: Processes,
    pub(crate) primary: Primary,
}

/// 実行中のゲームの候補。背景のスレッドが更新する。Linux 以外では、候補は常に空になる。
pub struct Clients(Arc<Mutex<Shared>>);

impl Clients {
    /// 自分が読み込んだランタイムのライブラリを調べ、候補を探し続ける。ライブラリが見つからなければ、候補は常に空になる。
    /// `openers` は先頭から試し、最初に作れた [`PrimaryProbe`] を使う。
    pub fn watch(openers: &[Opener]) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        #[cfg(target_os = "linux")]
        watch::spawn(&shared, openers.to_vec());
        #[cfg(not(target_os = "linux"))]
        let _ = openers;
        Self(shared)
    }

    /// 候補のプロセス ID。主アプリが無ければ空。主アプリの名前が分かり、ちょうど 1 つのプロセスに一致すれば、そのプロセスだけ。
    pub fn pids(&self) -> Vec<u32> {
        let Ok(shared) = self.0.lock() else {
            return Vec::new();
        };
        narrow(&shared.processes, &shared.primary)
    }
}

/// 主アプリの状態で候補を絞る。
pub(crate) fn narrow(processes: &[(u32, String)], primary: &Primary) -> Vec<u32> {
    let all = || processes.iter().map(|(pid, _)| *pid).collect();
    match primary {
        Primary::Unknown => all(),
        Primary::Absent => Vec::new(),
        Primary::Named(name) => {
            let mut matching = processes.iter().filter(|(_, comm)| same_app(name, comm));
            match (matching.next(), matching.next()) {
                (Some((pid, _)), None) => vec![*pid],
                _ => all(),
            }
        }
    }
}

/// このプロセスが読み込んだランタイムのライブラリ（`libopenxr_*.so`）のパス。Linux 以外では `None`。
/// ランタイム専用のクレートが、そばの管理用ライブラリ（libmonado など）を探すために使う。
pub fn loaded_runtime_library() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/self/maps")
            .ok()
            .and_then(|maps| watch::runtime_library(&maps))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// アプリ名とプロセス名（`comm`。15 文字で切られる）が同じアプリを指すか。大文字小文字と、末尾の `.exe` は区別しない。
pub fn same_app(name: &str, comm: &str) -> bool {
    let name = normalize(name);
    let comm = normalize(comm);
    !comm.is_empty() && (name == comm || (comm.len() >= 15 && name.starts_with(&comm)))
}

fn normalize(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn procs() -> Processes {
        vec![(10, "VRChat.exe".into()), (20, "wayvr".into())]
    }

    #[test]
    fn the_primary_app_narrows_the_candidates() {
        assert_eq!(narrow(&procs(), &Primary::Unknown), vec![10, 20]);
        assert_eq!(narrow(&procs(), &Primary::Absent), Vec::<u32>::new());
        assert_eq!(narrow(&procs(), &Primary::Named("VRChat".into())), vec![10]);
        // 一致するものが無い、または複数あるときは絞らない（ウィンドウで絞る）。
        assert_eq!(
            narrow(&procs(), &Primary::Named("Other".into())),
            vec![10, 20]
        );
    }

    #[test]
    fn watching_without_a_runtime_finds_no_candidates() {
        // ランタイムが読み込まれていないため、候補は空のまま終わる（背景スレッドの入口も通る）。
        let clients = Clients::watch(&[]);
        assert!(clients.pids().is_empty());
    }

    #[test]
    fn no_runtime_library_is_loaded_in_the_test_binary() {
        // テストバイナリは libopenxr_* を読み込んでいない（Linux では自分の maps に無い、ほかでは常に None）。
        assert_eq!(loaded_runtime_library(), None);
    }

    #[test]
    fn the_process_name_is_cut_at_fifteen_characters() {
        assert!(same_app("Resonite Platform", "resonite platfo"));
        assert!(!same_app("Resonite", "resonite platfo"));
        assert!(!same_app("", ""));
    }
}
