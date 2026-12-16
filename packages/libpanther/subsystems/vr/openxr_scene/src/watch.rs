//! 候補を探し続ける背景のスレッド（Linux）。

use crate::{BlockControl, BlockOutcome, Opener, Primary, PrimaryProbe, Processes, Shared};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 探し直しの間隔。`/proc` を読むため重く、ゲームの起動と終了には 2 秒の遅れで足りる。
const REFRESH: Duration = Duration::from_secs(2);

/// 停止時に解除を再試行する上限時間。過ぎたら諦めて終わる（次の起動時の残存解除で戻す）。
const STOP_RELEASE_LIMIT: Duration = Duration::from_secs(5);

pub(crate) fn spawn(
    shared: &Arc<Mutex<Shared>>,
    block: &Arc<BlockControl>,
    handle_block: bool,
    openers: Vec<Opener>,
) -> Option<std::thread::JoinHandle<()>> {
    let shared = Arc::clone(shared);
    let block = Arc::clone(block);
    let me = std::process::id();
    let spawned = std::thread::Builder::new()
        .name("openxr-clients".into())
        .spawn(move || {
            let Some(runtime) = crate::loaded_runtime_library() else {
                logger::warn!("cannot find the OpenXR runtime library, so the running game is unknown");
                return;
            };
            let library = runtime
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut probe: Option<Box<dyn PrimaryProbe>> =
                openers.iter().find_map(|open| open(&runtime));
            if probe.is_none() {
                logger::info!("the runtime has no way to tell the primary app");
            }
            // 入力の遮断を扱わないときは、起動時の残存の解除も設定も行わない。
            if handle_block {
                clear_leftover(&mut probe);
            }
            let mut last_primary = Primary::Unknown;
            let mut stop_since: Option<Instant> = None;
            loop {
                // 要求の適用を先に行う（プロセス一覧の走査より前に遮断する。設定側が主アプリを調べる）。
                if handle_block {
                    apply_block(&block, &mut probe, false);
                }
                if block.stopping() {
                    if should_stop(&block, handle_block, &mut stop_since) {
                        break;
                    }
                    // 解除の再試行中は、走査を飛ばして再試行の時刻まで待つ。
                    block.wait(REFRESH);
                    continue;
                }
                let checks = block.take_forwarding_checks();
                let processes = clients(&library, me);
                let primary = probe.as_mut().map(|p| p.primary()).unwrap_or_default();
                let snapshot = Shared { processes, primary: primary.clone() };
                let pids = (!checks.is_empty()).then(|| snapshot.identified_pids()).flatten();
                if let Ok(mut now) = shared.lock() {
                    if now.processes != snapshot.processes || now.primary != snapshot.primary {
                        logger::info!("OpenXR clients changed", processes = ?snapshot.processes, primary = ?snapshot.primary);
                    }
                    *now = snapshot;
                }
                for check in checks {
                    let _ = check.send(pids.clone());
                }
                let changed = primary != last_primary;
                last_primary = primary;
                if handle_block {
                    apply_block(&block, &mut probe, changed);
                }
                if block.stopping() {
                    if should_stop(&block, handle_block, &mut stop_since) {
                        break;
                    }
                    block.wait(REFRESH);
                    continue;
                }
                block.wait(REFRESH);
            }
        });
    match spawned {
        Ok(thread) => Some(thread),
        Err(error) => {
            logger::warn!("cannot watch OpenXR clients", error = error);
            None
        }
    }
}

/// 遮断の要求があれば、ランタイムへ設定し、結果で状態を確定させる（失敗したら次回へ再試行を残す）。
fn apply_block(block: &BlockControl, probe: &mut Option<Box<dyn PrimaryProbe>>, changed: bool) {
    if let Some(blocked) = block.tick(changed) {
        let outcome = match probe.as_mut() {
            Some(probe) => {
                logger::info!("setting the primary app input block", blocked = blocked);
                probe.set_primary_input_blocked(blocked)
            }
            None => BlockOutcome::Unsupported,
        };
        block.confirm(blocked, outcome);
    }
}

/// 停止要求が出ていても、解除が確定するまでは終われない。上限時間を過ぎたら諦める。
fn should_stop(block: &BlockControl, handle_block: bool, since: &mut Option<Instant>) -> bool {
    if !handle_block || !block.release_pending() {
        return true;
    }
    let since = since.get_or_insert_with(Instant::now);
    if since.elapsed() > STOP_RELEASE_LIMIT {
        logger::warn!(
            "giving up releasing the primary app input block at shutdown; it will be cleared at the next startup"
        );
        true
    } else {
        false
    }
}

/// 起動時に主アプリへ入力の遮断が残っていれば解除する（前回の異常終了への備え。詳細は `monado` の `AGENT.md`）。
/// 確認に失敗した場合も含め、解除の判断は探手段に委ねる（失敗したら次回以降に再試行させるため）。
fn clear_leftover(probe: &mut Option<Box<dyn PrimaryProbe>>) {
    let Some(probe) = probe.as_mut() else {
        return;
    };
    if probe.primary_input_blocked() {
        logger::warn!("the primary app input is blocked at startup, releasing the left-over block");
    }
    probe.clear_leftover_input_block();
}

/// `/proc/<pid>/maps` の本文のうち、ランタイムのライブラリ（`libopenxr_*.so`。ローダーは除く）のパス。
pub(crate) fn runtime_library(maps: &str) -> Option<PathBuf> {
    maps.lines().find_map(|line| {
        let path = line.split_whitespace().nth(5)?;
        let name = path.rsplit('/').next()?;
        (name.starts_with("libopenxr_")
            && !name.starts_with("libopenxr_loader")
            && name.contains(".so"))
        .then(|| PathBuf::from(path))
    })
}

/// `maps` が、ファイル名が `library` のライブラリを読み込んでいるか。
fn maps_library(maps: &str, library: &str) -> bool {
    maps.lines()
        .filter_map(|line| line.split_whitespace().nth(5))
        .any(|path| path.rsplit('/').next() == Some(library))
}

fn clients(library: &str, me: u32) -> Processes {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut found: Processes = dir
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|&pid| pid != me)
        .filter(|pid| {
            std::fs::read_to_string(format!("/proc/{pid}/maps"))
                .is_ok_and(|maps| maps_library(&maps, library))
        })
        .map(|pid| {
            let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
            (pid, comm.trim().to_owned())
        })
        .collect();
    found.sort_unstable();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIVRN: &str = "7f00-7f10 r-xp 00000000 00:2b 123 /run/host/usr/lib/wivrn/libopenxr_wivrn.so\n\
        7f11-7f20 r--p 00000000 00:2b 124 /usr/lib/libc.so.6\n";

    #[test]
    fn the_runtime_library_is_found_inside_a_container_path() {
        assert_eq!(
            runtime_library(WIVRN),
            Some(PathBuf::from("/run/host/usr/lib/wivrn/libopenxr_wivrn.so"))
        );
        assert!(maps_library(WIVRN, "libopenxr_wivrn.so"));
        assert!(!maps_library(WIVRN, "libopenxr_monado.so"));
    }

    #[test]
    fn the_loader_is_not_the_runtime() {
        let maps = "7f00-7f10 r-xp 0 00:2b 1 /usr/lib/libopenxr_loader.so.1\n";
        assert_eq!(runtime_library(maps), None);
    }

    /// 呼び出しを数えるだけの [`PrimaryProbe`]。
    struct CountingProbe {
        blocked: bool,
        counts: Arc<Mutex<(u32, u32)>>,
        applied: Arc<Mutex<Vec<bool>>>,
    }

    impl PrimaryProbe for CountingProbe {
        fn primary(&mut self) -> crate::Primary {
            crate::Primary::Named("Game".into())
        }

        fn set_primary_input_blocked(&mut self, blocked: bool) -> BlockOutcome {
            self.applied.lock().unwrap().push(blocked);
            BlockOutcome::Done
        }

        fn primary_input_blocked(&mut self) -> bool {
            self.counts.lock().unwrap().0 += 1;
            self.blocked
        }

        fn clear_leftover_input_block(&mut self) {
            self.counts.lock().unwrap().1 += 1;
        }
    }

    #[test]
    fn leftover_clearing_is_delegated_to_the_probe() {
        // 探手段が無いときは何もしない。
        let mut absent: Option<Box<dyn PrimaryProbe>> = None;
        clear_leftover(&mut absent);

        // 確認の結果にかかわらず、解除の判断は探手段に委ねる。
        let counts = Arc::new(Mutex::new((0, 0)));
        let mut probe: Option<Box<dyn PrimaryProbe>> = Some(Box::new(CountingProbe {
            blocked: false,
            counts: Arc::clone(&counts),
            applied: Arc::new(Mutex::new(Vec::new())),
        }));
        clear_leftover(&mut probe);
        assert_eq!(*counts.lock().unwrap(), (1, 1));

        // 残っているときも同じく委ねる。
        let counts = Arc::new(Mutex::new((0, 0)));
        let mut probe: Option<Box<dyn PrimaryProbe>> = Some(Box::new(CountingProbe {
            blocked: true,
            counts: Arc::clone(&counts),
            applied: Arc::new(Mutex::new(Vec::new())),
        }));
        clear_leftover(&mut probe);
        assert_eq!(*counts.lock().unwrap(), (1, 1));
    }

    #[test]
    fn stopping_waits_for_the_release_until_the_limit() {
        let block = BlockControl::default();
        let mut since: Option<Instant> = None;
        // 遮断を扱わないときと、解除が済んでいるときはすぐ終われる。
        assert!(should_stop(&block, false, &mut since));
        assert!(should_stop(&block, true, &mut since));

        // 解除が確定していない間は終われず、上限を過ぎたら諦める。
        block.set_desired(true);
        assert_eq!(block.tick(false), Some(true));
        block.confirm(true, BlockOutcome::Done);
        block.request_stop();
        assert!(!should_stop(&block, true, &mut since));
        let old = Instant::now()
            .checked_sub(STOP_RELEASE_LIMIT + Duration::from_secs(1))
            .expect("instant arithmetic");
        assert!(should_stop(&block, true, &mut Some(old)));
    }

    #[test]
    fn apply_block_only_calls_on_transitions() {
        let applied = Arc::new(Mutex::new(Vec::new()));
        let mut probe: Option<Box<dyn PrimaryProbe>> = Some(Box::new(CountingProbe {
            blocked: false,
            counts: Arc::new(Mutex::new((0, 0))),
            applied: Arc::clone(&applied),
        }));
        let block = BlockControl::default();
        // 要求が無ければ呼ばない。探手段が無くても呼ばない。
        apply_block(&block, &mut probe, false);
        apply_block(&block, &mut None, false);
        assert!(applied.lock().unwrap().is_empty());

        block.set_desired(true);
        apply_block(&block, &mut probe, false);
        apply_block(&block, &mut probe, false);
        assert_eq!(*applied.lock().unwrap(), vec![true]);

        // 主アプリが入れ替わったら設定し直し、解除の要求で戻す。
        apply_block(&block, &mut probe, true);
        block.set_desired(false);
        apply_block(&block, &mut probe, false);
        assert_eq!(*applied.lock().unwrap(), vec![true, true, false]);
    }
}
