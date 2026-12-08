//! GNOME 拡張（`wm::agent`）の導入の状態と、導入の操作。設定の画面（導入の操作）と、ゲームへ運ぶ指先の表示（拡張が
//! 要る旨の案内）が同じ状態を見る。状態の確認と導入は D-Bus とファイルを待つため、別スレッドで行い、結果をここに持つ。
//! 描画からは、持っている結果を読むだけにする。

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
    /// 置いてあるが動いていない。ログインし直すと動く。
    NeedsLogin,
}

#[derive(Default)]
struct Agent {
    state: Option<State>,
    /// 確認を始めたか（描画のたびに始めない）。
    started: bool,
    busy: bool,
    result: Option<Outcome>,
}

impl Global for Agent {}

/// 今の状態。初めて呼ぶと、状態の確認を始める（確認が終わるまで `state` は `None`）。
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
        refresh(cx);
    }
    snapshot
}

/// ゲームへ送れない理由が、拡張にあるか。GNOME で、拡張が動いていないときだけ `Some`（古い版が置いてあっても、
/// 動いていれば送れるので、案内しない）。確認が終わるまでは `None`。
pub fn missing(cx: &mut App) -> Option<Missing> {
    match snapshot(cx).state? {
        State::NotInstalled => Some(Missing::NotInstalled),
        State::Installed => Some(Missing::NeedsLogin),
        State::NotApplicable | State::Outdated | State::Running => None,
    }
}

/// 状態を確認し直す（別スレッド）。
pub fn refresh(cx: &mut App) {
    cx.default_global::<Agent>().started = true;
    let task = cx.background_executor().spawn(async { wm::agent::state() });
    cx.spawn(async move |cx| {
        let state = task.await;
        cx.update(|cx| cx.default_global::<Agent>().state = Some(state))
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
    agent.result = None;
    let task = cx
        .background_executor()
        .spawn(async { wm::agent::install() });
    cx.spawn(async move |cx| {
        let result = task.await;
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
            refresh(cx);
        })
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn only_a_gnome_without_a_running_extension_needs_a_hint(cx: &mut gpui::TestAppContext) {
        let cases = [
            (None, None),
            (Some(State::NotApplicable), None),
            (Some(State::Running), None),
            (Some(State::Outdated), None),
            (Some(State::NotInstalled), Some(Missing::NotInstalled)),
            (Some(State::Installed), Some(Missing::NeedsLogin)),
        ];
        for (state, expected) in cases {
            // 状態を持たせて引く（確認のスレッドは、この場では走らせない）。
            let got = cx.update(|cx| {
                let agent = cx.default_global::<Agent>();
                agent.started = true;
                agent.state = state;
                missing(cx)
            });
            assert_eq!(got, expected, "{state:?}");
        }
    }
}
