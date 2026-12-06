//! 候補を探し続ける背景のスレッド（Linux）。

use crate::{Opener, PrimaryProbe, Processes, Shared};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 探し直しの間隔。`/proc` を読むため重く、ゲームの起動と終了には 2 秒の遅れで足りる。
const REFRESH: Duration = Duration::from_secs(2);

pub(crate) fn spawn(shared: &Arc<Mutex<Shared>>, openers: Vec<Opener>) {
    let weak = Arc::downgrade(shared);
    let me = std::process::id();
    let spawned = std::thread::Builder::new()
        .name("openxr-clients".into())
        .spawn(move || {
            let Some(runtime) = std::fs::read_to_string("/proc/self/maps")
                .ok()
                .and_then(|maps| runtime_library(&maps))
            else {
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
            while let Some(shared) = weak.upgrade() {
                let processes = clients(&library, me);
                let primary = probe.as_mut().map(|p| p.primary()).unwrap_or_default();
                if let Ok(mut now) = shared.lock() {
                    if now.processes != processes || now.primary != primary {
                        logger::info!("OpenXR clients changed", processes = ?processes, primary = ?primary);
                    }
                    *now = Shared { processes, primary };
                }
                drop(shared);
                std::thread::sleep(REFRESH);
            }
        });
    if let Err(error) = spawned {
        logger::warn!("cannot watch OpenXR clients", error = error);
    }
}

/// `/proc/<pid>/maps` の本文のうち、ランタイムのライブラリ（`libopenxr_*.so`。ローダーは除く）のパス。
fn runtime_library(maps: &str) -> Option<PathBuf> {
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
}
