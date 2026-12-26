//! 設定やデータのファイルの書き込み順序制御。ファイルごとに未書き込みの最後のリクエストのみを保持し、別スレッドで1つずつ書く。
//! リクエストが連続しても待機は1つで、前のリクエストが後のリクエストを上書きすることはない。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Global};

/// 書けなかったときに書き直すまでの間隔。
const RETRY: Duration = Duration::from_secs(2);

/// 1回書くたびに、結果を渡す処理。
type Done = Box<dyn Fn(Result<(), String>, &mut App)>;

struct Job {
    write: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    /// 書いてみる残りの回数。
    tries: u32,
    done: Done,
}

#[derive(Default)]
struct Queue {
    waiting: HashMap<PathBuf, Job>,
    writing: HashSet<PathBuf>,
}

impl Global for Queue {}

/// `write` でファイル `path` を書く（丸ごと上書きする処理にする）。未開始の前のリクエストは破棄する。失敗したら、後の
/// リクエストが無い間、`tries` 回まで間隔を置いて再試行する。`done` には1回ごとの結果を要求順に渡す。
pub(crate) fn save(
    path: PathBuf,
    tries: u32,
    write: impl Fn() -> Result<(), String> + Send + Sync + 'static,
    done: impl Fn(Result<(), String>, &mut App) + 'static,
    cx: &mut App,
) {
    let job = Job {
        write: Arc::new(write),
        tries,
        done: Box::new(done),
    };
    let queue = cx.default_global::<Queue>();
    queue.waiting.insert(path.clone(), job);
    if !queue.writing.insert(path.clone()) {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            let next = cx.update(|cx| {
                let queue = cx.default_global::<Queue>();
                let next = queue.waiting.remove(&path);
                if next.is_none() {
                    queue.writing.remove(&path);
                }
                next
            });
            let Some(mut job) = next else {
                return;
            };
            let write = job.write.clone();
            let result = cx.background_executor().spawn(async move { write() }).await;
            let failed = result.is_err();
            cx.update(|cx| (job.done)(result, cx));
            job.tries = job.tries.saturating_sub(1);
            if failed && job.tries > 0 {
                cx.background_executor().timer(RETRY).await;
                cx.update(|cx| {
                    let waiting = &mut cx.default_global::<Queue>().waiting;
                    waiting.entry(path.clone()).or_insert(job);
                });
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 連続して要求すると、未開始の前のリクエストは破棄して最後のリクエストを書く。失敗時は後のリクエストが来ない間のみ再試行する。
    #[gpui::test]
    fn the_last_request_wins_and_failures_are_retried(cx: &mut gpui::TestAppContext) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let request = |n: u32, tries, ok: bool, cx: &mut gpui::TestAppContext| {
            let (log, results) = (log.clone(), log.clone());
            let write = move || {
                log.lock().unwrap().push(format!("write {n}"));
                ok.then_some(()).ok_or_else(|| "failed".to_string())
            };
            let done = move |r: Result<(), String>, _: &mut App| {
                results.lock().unwrap().push(format!("{n}: {}", r.is_ok()))
            };
            cx.update(|cx| save("a".into(), tries, write, done, cx));
        };
        let taken = || std::mem::take(&mut *log.lock().unwrap());
        for n in 1..=3 {
            request(n, 1, true, cx);
        }
        cx.run_until_parked();
        assert_eq!(taken(), ["write 3", "3: true"]);

        request(4, 2, false, cx);
        cx.run_until_parked();
        assert_eq!(taken(), ["write 4", "4: false"]);
        cx.executor().advance_clock(RETRY);
        cx.run_until_parked();
        assert_eq!(taken(), ["write 4", "4: false"], "2 回まで書いてみる");
        cx.executor().advance_clock(RETRY);
        cx.run_until_parked();
        assert!(taken().is_empty());

        request(5, 5, false, cx);
        cx.run_until_parked();
        request(6, 1, true, cx);
        cx.executor().advance_clock(RETRY);
        cx.run_until_parked();
        let expected = ["write 5", "5: false", "write 6", "6: true"];
        assert_eq!(taken(), expected, "後の頼みが来たら前の頼みは書き直さない");
    }
}
