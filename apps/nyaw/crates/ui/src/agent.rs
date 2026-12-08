//! GNOME 拡張（`wm::agent`）の導入の状態と、導入の操作。設定の画面（導入の操作）と、ゲームへ運ぶ指先の表示（拡張が
//! 要る旨の案内）が同じ状態を見る。状態の確認と導入は D-Bus とファイルを待つため、別スレッドで行い、結果をここに持つ。
//! 描画からは、持っている結果を読むだけにする。

use std::time::Duration;

use gpui::{App, Global};
use wm::agent::Enabled;

pub use wm::agent::State;

/// 導入の操作の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// 置いて、有効にした。ログインし直すと動く。
    Done,
    /// 利用者が、ユーザーの拡張をすべて無効にしている。
    UserExtensionsDisabled,
    /// 置いたが、有効にできなかった。
    Unavailable,
    /// 置けなかった。
    Failed(String),
}

/// 今の状態の写し。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// 最後に確認した状態。確認が終わるまでは `None`。
    pub state: Option<State>,
    /// 導入の操作の実行中。
    pub busy: bool,
    /// 最後の導入の操作の結果。
    pub result: Option<Outcome>,
}

/// ゲームへ送るために、拡張が足りないときの案内。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// 拡張が置かれていない。設定から入れる。
    NotInstalled,
    /// 拡張を有効にする操作が要る。
    NeedsEnable,
    /// 動いていない旧版。更新して、ログインし直す。
    NeedsUpdate,
    /// 有効に設定されている。ログインし直す。
    NeedsLogin,
}

#[derive(Default)]
struct Agent {
    state: Option<State>,
    /// 定期確認を始めたか。
    started: bool,
    /// 導入前の確認結果を捨てるための番号。
    install_revision: u64,
    busy: bool,
    result: Option<Outcome>,
}

impl Global for Agent {}

/// 今の状態。初めて呼ぶと、バックグラウンドで定期確認を始める。
pub fn snapshot(cx: &mut App) -> Snapshot {
    let agent = cx.default_global::<Agent>();
    let start = !agent.started;
    agent.started = true;
    let snapshot = Snapshot {
        state: agent.state,
        busy: agent.busy,
        result: agent.result.clone(),
    };
    if start {
        start_refreshing(cx);
    }
    snapshot
}

/// ゲームへ送れない理由が、拡張にあるか。GNOME で、拡張が動いていないときだけ `Some`（古い版が置いてあっても、
/// 動いていれば送れるので、案内しない）。確認が終わるまでは `None`。
pub fn missing(cx: &mut App) -> Option<Missing> {
    hint(snapshot(cx).state)
}

fn hint(state: Option<State>) -> Option<Missing> {
    match state? {
        State::NotInstalled => Some(Missing::NotInstalled),
        State::Installed => Some(Missing::NeedsEnable),
        State::NeedsLogin => Some(Missing::NeedsLogin),
        State::Outdated { running: false } => Some(Missing::NeedsUpdate),
        State::NotApplicable | State::Outdated { running: true } | State::Running => None,
    }
}

fn start_refreshing(cx: &mut App) {
    const INTERVAL: Duration = Duration::from_secs(5);
    cx.spawn(async move |cx| {
        loop {
            let revision = cx.update(|cx| {
                let agent = cx.default_global::<Agent>();
                (!agent.busy).then_some(agent.install_revision)
            });
            if let Some(revision) = revision {
                let state = cx
                    .background_executor()
                    .spawn(async { wm::agent::state() })
                    .await;
                cx.update(|cx| {
                    let agent = cx.default_global::<Agent>();
                    if agent.install_revision == revision && agent.state != Some(state) {
                        agent.state = Some(state);
                        cx.refresh_windows();
                    }
                });
                if state == State::NotApplicable {
                    break;
                }
            }
            cx.background_executor().timer(INTERVAL).await;
        }
    })
    .detach();
}

/// 拡張を置いて有効にする（別スレッド）。実行中は何もしない。終わると、状態を確認し直す。
pub fn install(cx: &mut App) {
    let agent = cx.default_global::<Agent>();
    if agent.busy {
        return;
    }
    agent.busy = true;
    agent.install_revision += 1;
    agent.result = None;
    cx.refresh_windows();
    let task = cx
        .background_executor()
        .spawn(async { (wm::agent::install(), wm::agent::state()) });
    cx.spawn(async move |cx| {
        let (result, state) = task.await;
        cx.update(|cx| {
            let outcome = match result {
                Ok(Enabled::Yes) => Outcome::Done,
                Ok(Enabled::UserExtensionsDisabled) => Outcome::UserExtensionsDisabled,
                Ok(Enabled::Unavailable) => Outcome::Unavailable,
                Err(e) => {
                    logger::warn!("cannot install the GNOME extension", error = e);
                    Outcome::Failed(e.to_string())
                }
            };
            let agent = cx.default_global::<Agent>();
            agent.busy = false;
            agent.result = Some(outcome);
            agent.state = Some(state);
            cx.refresh_windows();
        })
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_gnome_without_a_running_extension_needs_a_hint() {
        let cases = [
            (None, None),
            (Some(State::NotApplicable), None),
            (Some(State::Running), None),
            (Some(State::Outdated { running: true }), None),
            (
                Some(State::Outdated { running: false }),
                Some(Missing::NeedsUpdate),
            ),
            (Some(State::NotInstalled), Some(Missing::NotInstalled)),
            (Some(State::Installed), Some(Missing::NeedsEnable)),
            (Some(State::NeedsLogin), Some(Missing::NeedsLogin)),
        ];
        for (state, expected) in cases {
            assert_eq!(hint(state), expected, "{state:?}");
        }
    }
}
