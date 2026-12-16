//! 運んでいる中身を送る、実行中のゲームを 1 つに決める。

use std::sync::mpsc::{Receiver, TryRecvError};

use kernel::{VrBackend, desktop};

/// 実行中のゲームの候補の確定結果。`Pending` は照会が終わっていないため、まだ決められない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PickedGame {
    One(u32),
    None,
    Pending,
    /// 送り先を特定できないが、離したら案内を出す（GNOME で拡張が動いていない。[`GameDrag::set_blocked`](super::GameDrag::set_blocked)）。
    /// 特定を待たず、ゲームがあるものとして扱う。
    Blocked,
}

impl PickedGame {
    /// ゲームの有無だけにする（照会中は `None`）。
    pub(super) fn flag(self) -> Option<bool> {
        match self {
            PickedGame::One(_) | PickedGame::Blocked => Some(true),
            PickedGame::None => Some(false),
            PickedGame::Pending => None,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct GameQuery {
    windows: Option<desktop::WindowQuery>,
    primary: Option<PrimaryCheck>,
    pub(super) confirmed: Option<u32>,
    /// ウィンドウの照会が終わり、主アプリを二度目に確かめているか。
    primary_rechecked: bool,
}

impl GameQuery {
    fn poll(
        &mut self,
        candidates: Option<Vec<u32>>,
        check_primary: impl FnOnce() -> Option<Receiver<Option<Vec<u32>>>>,
        windows: impl FnOnce(&mut Option<desktop::WindowQuery>, &[u32]) -> Option<Option<u32>>,
    ) -> PickedGame {
        if let Some(primary) = &self.primary {
            match primary.poll(candidates.as_deref()) {
                PickedGame::One(pid) => {
                    if self.primary_rechecked {
                        return PickedGame::One(pid);
                    }
                    self.confirmed = Some(pid);
                    self.primary = None;
                    self.windows = None;
                }
                other => return other,
            }
        }
        let picked = pick_game(candidates.as_deref(), |pids| {
            windows(&mut self.windows, pids)
        });
        if let Some(pid) = self.confirmed {
            return match picked {
                PickedGame::One(current) if current != pid => PickedGame::None,
                PickedGame::One(current) => {
                    if self.primary_rechecked {
                        return PickedGame::One(current);
                    }
                    // ウィンドウの照会のあいだに主アプリが変わっていたら止めるため、主アプリをもう一度確かめる。
                    if let Some(candidates) = candidates
                        && let Some(result) = check_primary()
                    {
                        self.primary = Some(PrimaryCheck {
                            pid: current,
                            candidates,
                            result,
                        });
                        self.primary_rechecked = true;
                        return PickedGame::Pending;
                    }
                    PickedGame::One(current)
                }
                other => other,
            };
        }
        if let PickedGame::One(pid) = picked
            && let Some(candidates) = candidates
            && let Some(result) = check_primary()
        {
            self.primary = Some(PrimaryCheck {
                pid,
                candidates,
                result,
            });
            return PickedGame::Pending;
        }
        picked
    }
}

#[derive(Debug)]
struct PrimaryCheck {
    pid: u32,
    candidates: Vec<u32>,
    result: Receiver<Option<Vec<u32>>>,
}

impl PrimaryCheck {
    fn poll(&self, current: Option<&[u32]>) -> PickedGame {
        match self.result.try_recv() {
            Ok(Some(fresh)) if fresh == self.candidates && current == Some(&self.candidates) => {
                PickedGame::One(self.pid)
            }
            Err(TryRecvError::Empty) => PickedGame::Pending,
            _ => PickedGame::None,
        }
    }
}

/// 転送を確定するときは、候補全体のウィンドウを調べ、主アプリを再確認して同じ PID に決まるか確かめ、ウィンドウを調べ直した後にもう一度主アプリを再確認する。
pub(super) fn picked_game(vr: &mut dyn VrBackend, query: Option<&mut GameQuery>) -> PickedGame {
    if let Some(pid) = vr.scene_app() {
        return PickedGame::One(pid);
    }
    let candidates = vr.forwarding_apps();
    let Some(query) = query else {
        return pick_game(candidates.as_deref(), |candidates| match candidates {
            [pid] => Some(Some(*pid)),
            many => pick_window(many, desktop::window_presence),
        });
    };
    query.poll(
        candidates,
        || vr.check_forwarding_apps(),
        desktop::WindowQuery::poll_for,
    )
}

/// 送り先を特定できないとき（`blocked`）は、特定を待たずに [`PickedGame::Blocked`] にする。特定できたときはそのまま。
/// 特定できるかを確認している間（`checking`）は、送り先が見つからなくても `Pending` にして、確認が終わるまで離した
/// 操作を保持する（確認が終わってから、案内するか通常の解放かを決める）。
pub(super) fn blockable(blocked: bool, checking: bool, picked: PickedGame) -> PickedGame {
    match picked {
        PickedGame::One(_) => picked,
        _ if blocked => PickedGame::Blocked,
        PickedGame::None if checking => PickedGame::Pending,
        _ => picked,
    }
}

fn pick_game(
    identified: Option<&[u32]>,
    windows: impl FnOnce(&[u32]) -> Option<Option<u32>>,
) -> PickedGame {
    let Some(candidates) = identified.filter(|pids| !pids.is_empty()) else {
        return PickedGame::None;
    };
    match windows(candidates) {
        Some(Some(pid)) => PickedGame::One(pid),
        Some(None) => PickedGame::None,
        None => PickedGame::Pending,
    }
}

fn pick_window(candidates: &[u32], window: impl Fn(u32) -> Option<bool>) -> Option<Option<u32>> {
    let mut windowed = None;
    let mut pending = false;
    for &pid in candidates {
        match window(pid) {
            Some(true) => {
                if windowed.is_some() {
                    return Some(None);
                }
                windowed = Some(pid);
            }
            Some(false) => {}
            None => pending = true,
        }
    }
    (!pending).then_some(windowed)
}

#[cfg(test)]
mod tests;
