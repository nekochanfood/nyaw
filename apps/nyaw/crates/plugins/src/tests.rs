// テストはプラグインのディレクトリーを一時ディレクトリーに作って読む。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use super::*;
use gpui::{AnyView, Context, Modifiers, Render, TestAppContext, VisualTestContext, Window};
use std::fs;

/// テスト用の同梱プラグイン（`BUNDLED`）の ID。
const BUNDLED_SAMPLE: &str = "net.chanfoo.nyaw.bundled-sample";
/// 同梱の再生中の画面（`apps/nyaw/plugins/extras/now-playing`）の ID。
const NOW_PLAYING: &str = "net.chanfoo.nyaw.extras.now-playing";

/// テスト用プラグインのディレクトリー（`name` ごとに別。前回の内容は消す）。
fn plugin_dir(name: &str, id: &str, code: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("nyaw-plugins-{}", std::process::id()))
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let manifest = format!("id = \"{id}\"\nname = \"Test\"\nversion = \"1.0.0\"\napi = 1\n");
    fs::write(dir.join("plugin.toml"), manifest).unwrap();
    fs::write(dir.join("init.luau"), code).unwrap();
    dir
}

const COUNTER: &str = r#"
local count = 0
nyaw.page { title = "Counter", icon = "plus", render = function()
    return nyaw.ui.column {
        nyaw.ui.text(tostring(count), { id = "count-" .. count }),
        nyaw.ui.button { id = "inc", label = "+1", on_press = function() count += 1 end },
        nyaw.ui.button { id = "later", label = "Later", on_press = function()
            nyaw.timer.after(1, function() count += 10 end)
        end },
        nyaw.ui.button { id = "boom", label = "Boom", on_press = function() error("boom") end },
    }
end }
"#;

/// ページをウィンドウに出すための入れ物。
struct Host(AnyView);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.clone()
    }
}

use gpui::{InteractiveElement, IntoElement};

fn open<'a>(cx: &'a mut TestAppContext, dir: &Path, key: &str) -> &'a mut VisualTestContext {
    let dir = dir.to_path_buf();
    let key = key.to_string();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        load_now(&dir, Source::Dev, cx);
        let dir = dir.clone();
        Host(page_spec(1, key, dir, "Counter".into(), |_, _| {}).build(2, window, cx))
    });
    cx.run_until_parked();
    cx
}

/// 一覧で提示している現在の内容を有効にする（[`super::enable`] が別スレッドで読む現在の内容を、ここで読んで渡す）。
fn enable(target: Target, permissions: &[String], cx: &mut App) {
    let shown = (list(cx).into_iter())
        .find(|p| p.dir == target.dir)
        .map(|p| p.fingerprint)
        .unwrap_or_default();
    enable_shown(target, permissions, &shown, cx);
}

/// 内容の指紋が `shown` だったと見せて有効にする。現在の内容はこの場で読む。
fn enable_shown(target: Target, permissions: &[String], shown: &str, cx: &mut App) {
    let current = read(target.dir).ok().map(|files| fingerprint(&files));
    let started = Started {
        revoked: revoked_count(target.dir, cx),
        before: None,
        on_file: OnFile::Unchecked,
    };
    enable_read(target, permissions, shown, current.as_deref(), started, cx);
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn a_page_renders_and_handles_presses(cx: &mut TestAppContext) {
    let dir = plugin_dir("counter", "com.example.counter", COUNTER);
    let cx = open(cx, &dir, "com.example.counter");
    assert!(cx.debug_bounds("count-0").is_some());
    click(cx, "inc");
    let error = cx.update(|_, cx| list(cx)[0].error.clone());
    assert!(
        cx.debug_bounds("count-1").is_some(),
        "押すと描き直す: {error:?}"
    );
    let summary = cx.update(|_, cx| list(cx));
    let files = os::read_tree(&dir, SIZE_LIMIT).unwrap();
    assert_eq!(
        summary,
        [Summary {
            key: "com.example.counter".into(),
            dir: dir.clone(),
            source: Source::Dev,
            name: "Test".into(),
            version: Some("1.0.0".into()),
            permissions: Vec::new(),
            fingerprint: fingerprint(&files),
            disabled: false,
            page: Some("Counter".into()),
            icon: Some("plus".into()),
            button: None,
            pinned: false,
            bar: None,
            error: None,
        }]
    );
}

#[gpui::test]
fn timers_fire_and_redraw(cx: &mut TestAppContext) {
    let dir = plugin_dir("timer", "com.example.timer", COUNTER);
    let cx = open(cx, &dir, "com.example.timer");
    click(cx, "later");
    assert!(
        cx.debug_bounds("count-0").is_some(),
        "時間が来るまでは変わらない"
    );
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("count-10").is_some(),
        "時間が来たら呼んで描き直す"
    );
}

/// ハンドラーのエラーでプラグインを停止し、理由をページに表示する。ファイルを修正してリロードすると復帰する。
#[gpui::test]
fn errors_stop_the_plugin_until_it_is_reloaded(cx: &mut TestAppContext) {
    let dir = plugin_dir("error", "com.example.error", COUNTER);
    let cx = open(cx, &dir, "com.example.error");
    click(cx, "boom");
    assert!(cx.debug_bounds("plugin-error").is_some());
    let error = cx.update(|_, cx| list(cx)[0].error.clone().unwrap());
    assert!(error.contains("boom"), "{error}");
    assert!(
        error.contains("init.luau:10"),
        "ファイルと行を示す: {error}"
    );
    cx.update(|_, cx| load_now(&dir, Source::Dev, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("count-0").is_some(), "読み直すと動く");
}

/// 動いている間のエラーで止まったプラグインは、間隔を空けて自動でリロードする。短い間に何度も止まれば止めたままにし、
/// ユーザーがリロードすると数え直す。開発用のディレクトリーのものは、エラーを読めるよう止めたままにする。
#[gpui::test]
fn stopped_plugins_restart_a_few_times(cx: &mut TestAppContext) {
    let key = "com.example.auto-restart";
    let dir = plugin_dir("auto-restart", key, COUNTER);
    let stop = |source: Source, cx: &mut App| {
        load_now(&dir, source, cx);
        let plugin = &cx.global::<Plugins>().list[0];
        let (f, generation) = (
            plugin.vm.as_ref().unwrap().function("error('boom')"),
            plugin.generation,
        );
        call(key, generation, &f, Value::Nil, None, cx);
        assert!(list(cx)[0].error.is_some());
    };
    // 止まってから `after` が過ぎたときに、リロードを要求したか。
    let restarts = |after: Duration, cx: &mut App| {
        let plugins = cx.global_mut::<Plugins>();
        plugins.restart_stopped(Instant::now() + after);
        plugins.list[0].stamp == RELOAD
    };
    cx.update(|cx| {
        for delay in RESTART_DELAYS {
            stop(Source::Bundled, cx);
            assert!(!restarts(delay - Duration::from_secs(1), cx));
            assert!(restarts(delay, cx), "{delay:?}");
        }
        stop(Source::Bundled, cx);
        assert!(!restarts(RESTART_WINDOW / 2, cx), "諦める");
        assert!(!restarts(RESTART_WINDOW * 2, cx), "時間が過ぎても試さない");
        reload(key, cx);
        stop(Source::Bundled, cx);
        assert!(restarts(RESTART_DELAYS[0], cx), "数え直す");
        stop(Source::Dev, cx);
        assert!(!restarts(RESTART_WINDOW * 2, cx));

        // 初めての読み込みの失敗は繰り返さないが、自動のリロードでの失敗なら、残りの回数も試す。
        reload(key, cx);
        fs::write(dir.join("init.luau"), "error('init failed')").unwrap();
        load_now(&dir, Source::Bundled, cx);
        assert!(!restarts(RESTART_WINDOW / 2, cx));
        fs::write(dir.join("init.luau"), COUNTER).unwrap();
        stop(Source::Bundled, cx);
        assert!(restarts(RESTART_DELAYS[0], cx));
        fs::write(dir.join("init.luau"), "error('init failed')").unwrap();
        for delay in &RESTART_DELAYS[1..] {
            load_now(&dir, Source::Bundled, cx);
            assert!(restarts(*delay, cx), "{delay:?}");
        }
        load_now(&dir, Source::Bundled, cx);
        assert!(!restarts(RESTART_WINDOW / 2, cx));
    });
}

/// `nyaw.worker` は、プラグインのファイルの計算を別のスレッドで行い、結果を渡して関数を呼ぶ。計算の失敗ではプラグインを
/// 止めない。
#[gpui::test]
fn worker_jobs_run_and_report_back(cx: &mut TestAppContext) {
    let code = r#"
local got = "none"
local function run(file, input)
    nyaw.worker.run(file, input, function(r) got = if r.error then "failed" else tostring(r.value) end)
end
nyaw.page { title = "Work", render = function()
    return nyaw.ui.column {
        nyaw.ui.text(got, { id = "got-" .. got }),
        nyaw.ui.button { id = "sum", label = "Sum", on_press = function() run("sum.luau", { 1, 2, 3 }) end },
        nyaw.ui.button { id = "fail", label = "Fail", on_press = function() run("sum.luau", nil) end },
        nyaw.ui.button { id = "missing", label = "Missing", on_press = function() run("init.luau", nil) end },
    }
end }
"#;
    let dir = plugin_dir("worker", "com.example.worker", code);
    let sum = "return function(t) local n = 0 for _, v in t do n += v end return n end";
    fs::write(dir.join("sum.luau"), sum).unwrap();
    let cx = open(cx, &dir, "com.example.worker");
    for (button, shown) in [("sum", "got-6"), ("fail", "got-failed")] {
        click(cx, button);
        for _ in 0..200 {
            cx.executor().advance_clock(SOCKET_POLL);
            cx.run_until_parked();
            if cx.debug_bounds(shown).is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let error = cx.update(|_, cx| list(cx)[0].error.clone());
        assert!(cx.debug_bounds(shown).is_some(), "{shown}: {error:?}");
        assert_eq!(error, None);
    }
    click(cx, "missing");
    let error = cx.update(|_, cx| list(cx)[0].error.clone());
    assert!(error.is_some_and(|e| e.contains("not a .luau file")));
    cx.update(|_, cx| assert!(cx.global::<Plugins>().workers.is_empty(), "止めたら落とす"));
}

#[gpui::test]
fn a_broken_plugin_stays_in_the_list_with_the_reason(cx: &mut TestAppContext) {
    let broken = plugin_dir("broken", "com.example.broken", "this is not luau");
    let bad_id = plugin_dir("bad-id", "Bad", "");
    cx.update(|cx| {
        load_now(&broken, Source::Dev, cx);
        load_now(&bad_id, Source::Dev, cx);
        let list = list(cx);
        assert_eq!(list.len(), 2);
        assert!(list[0].error.as_ref().unwrap().contains("init.luau:1"));
        assert_eq!(list[0].page, None);
        assert_eq!(list[1].error.as_deref(), Some("invalid plugin id: \"Bad\""));
        assert_eq!(list[1].name, "bad-id", "宣言を読めなければフォルダーの名前");
    });
}

#[gpui::test]
fn the_same_id_is_loaded_only_once(cx: &mut TestAppContext) {
    let a = plugin_dir("dup-a", "com.example.dup", COUNTER);
    let b = plugin_dir("dup-b", "com.example.dup", COUNTER);
    cx.update(|cx| {
        load_now(&a, Source::Dev, cx);
        load_now(&b, Source::Dev, cx);
        let list = list(cx);
        assert_eq!(list[0].error, None);
        assert_eq!(
            list[1].error.as_deref(),
            Some("another plugin already uses the id \"com.example.dup\"")
        );
        // 先のプラグインが消えたら、後のディレクトリーを次の監視でリロードする。
        assert!(apply(vec![Change::Removed(a.clone())], cx));
        assert_eq!(cx.global::<Plugins>().list[0].stamp, RELOAD);
    });
}

/// 監視: 変更されたディレクトリーだけを読み、削除されたディレクトリーを通知する。
#[test]
fn scanning_reads_only_changed_folders() {
    let root = std::env::temp_dir().join(format!("nyaw-plugin-scan-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("a")).unwrap();
    fs::create_dir_all(root.join("b")).unwrap();
    fs::write(root.join("a/init.luau"), "").unwrap();
    let roots = [(root.clone(), Source::Dev)];
    let mut watch = Watch::default();
    let first = scan(&roots, Vec::new(), &mut watch);
    assert_eq!(first.len(), 2);
    let known: Vec<_> = first
        .iter()
        .map(|c| match c {
            Change::Read { dir, stamp, .. } => (dir.clone(), *stamp),
            Change::Removed(_) => unreachable!(),
        })
        .collect();
    assert!(
        scan(&roots, known.clone(), &mut watch).is_empty(),
        "変わらなければ読まない"
    );
    fs::write(root.join("a/init.luau"), "-- changed").unwrap();
    fs::remove_dir_all(root.join("b")).unwrap();
    let changes = scan(&roots, known.clone(), &mut watch);
    assert!(
        matches!(&changes[0], Change::Removed(dir) if dir.ends_with("b")),
        "消えたフォルダーを先に知らせる（名前を変えたとき、同じ ID を読み込めるように）"
    );
    assert!(matches!(&changes[1], Change::Read { dir, .. } if dir.ends_with("a")));
    fs::remove_dir_all(&root).unwrap();
    // 親のフォルダーが読めなくても、消えたとは見なさない。
    assert!(scan(&roots, known.clone(), &mut watch).is_empty());
    assert!(watch.failing.contains(&root));
    // ただし入れ子の他のディレクトリーが読めて削除と判明したものは、読めない親のせいで残さない。
    // 一覧のみ読めなくする（中には入れる）権限は Unix にしか無いため、Unix で確認する。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let inner = root.join("inner");
        fs::create_dir_all(&inner).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o300)).unwrap();
        // root で動かすと権限を無視して一覧を読めるため、その環境ではこの確認を省略する。
        let listable = fs::read_dir(&root).is_ok();
        let nested = vec![(inner.join("gone"), 1)];
        let changes = scan(
            &[(root.clone(), Source::Dev), (inner.clone(), Source::Dev)],
            nested,
            &mut watch,
        );
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        if !listable {
            assert!(matches!(&changes[..], [Change::Removed(d)] if d.ends_with("gone")));
        }
        fs::remove_dir_all(&root).unwrap();
    }
}

/// 1回の監視で読むディレクトリーは2つまでで、次回は前回最後に読んだディレクトリーの次から読む。
#[test]
fn scanning_reads_a_bounded_batch_in_turn() {
    let root = std::env::temp_dir().join(format!("nyaw-plugin-batch-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for name in ["a", "b", "c"] {
        fs::create_dir_all(root.join(name)).unwrap();
        fs::write(root.join(name).join("init.luau"), "").unwrap();
    }
    let roots = [(root.clone(), Source::Dev)];
    let read = |changes: &[Change]| -> Vec<(PathBuf, u64)> {
        changes
            .iter()
            .map(|c| match c {
                Change::Read { dir, stamp, .. } => (dir.clone(), *stamp),
                Change::Removed(_) => unreachable!(),
            })
            .collect()
    };
    let mut watch = Watch::default();
    let first = read(&scan(&roots, Vec::new(), &mut watch));
    let names = |r: &[(PathBuf, u64)]| -> Vec<String> {
        r.iter()
            .map(|(d, _)| d.file_name().unwrap().to_string_lossy().into())
            .collect()
    };
    assert_eq!(names(&first), ["a", "b"]);
    // a が変わり続けても、待っている c を先に読む。
    fs::write(root.join("a/init.luau"), "-- changed").unwrap();
    let second = read(&scan(&roots, first, &mut watch));
    assert_eq!(names(&second), ["c", "a"]);
    fs::remove_dir_all(&root).unwrap();
}

/// リロード後は古い VM の関数を呼ばない（呼ぶと `mlua` がパニックする）。
#[gpui::test]
fn handlers_of_a_reloaded_plugin_are_not_called(cx: &mut TestAppContext) {
    let dir = plugin_dir("reload", "com.example.reload", COUNTER);
    cx.update(|cx| {
        load_now(&dir, Source::Dev, cx);
        let old = {
            let plugin = &cx.global::<Plugins>().list[0];
            (
                plugin.vm.as_ref().unwrap().page().unwrap().render,
                plugin.generation,
            )
        };
        load_now(&dir, Source::Dev, cx);
        call("com.example.reload", old.1, &old.0, Value::Nil, None, cx);
        assert_eq!(list(cx)[0].error, None);
    });
}

/// 停止したタイマーと、リロードしたプラグインのタイマーは、待機を終了する。
#[gpui::test]
fn timer_tasks_end_with_the_timer(cx: &mut TestAppContext) {
    let dir = plugin_dir(
        "tasks",
        "com.example.tasks",
        "t = nyaw.timer.every(1000, function() end) nyaw.timer.after(1000, function() end)",
    );
    let tasks = |cx: &mut App| cx.global::<Plugins>().tasks.len();
    cx.update(|cx| {
        load_now(&dir, Source::Dev, cx);
        assert_eq!(tasks(cx), 2);
        let plugin = &cx.global::<Plugins>().list[0];
        let vm = plugin.vm.as_ref().unwrap();
        let generation = plugin.generation;
        let stop = vm.function("nyaw.timer.cancel(t)");
        call("com.example.tasks", generation, &stop, Value::Nil, None, cx);
        assert_eq!(tasks(cx), 1, "止めたタイマー");
        load_now(&dir, Source::Dev, cx);
        assert_eq!(
            tasks(cx),
            2,
            "読み直すと古いタイマーは捨てて、新しいタイマーを待つ"
        );
        let manifest =
            "id = \"com.example.renamed\"\nname = \"Test\"\nversion = \"1.0.0\"\napi = 1\n";
        fs::write(dir.join("plugin.toml"), manifest).unwrap();
        load_now(&dir, Source::Dev, cx);
        let keys: Vec<_> = cx
            .global::<Plugins>()
            .tasks
            .values()
            .map(|(k, _)| k.clone())
            .collect();
        assert_eq!(
            keys, ["com.example.renamed"; 2],
            "ID を変えても、前の ID のタイマーは捨てる"
        );
    });
}

/// 内容を読めなかったプラグインは、次の監視でリロードする（フラグを `UNREADABLE` にする）。
#[gpui::test]
fn a_plugin_that_could_not_be_read_is_retried(cx: &mut TestAppContext) {
    let dir = plugin_dir("retry", "com.example.retry", COUNTER);
    cx.update(|cx| {
        cx.set_global(Plugins::default());
        let failed = || Change::Read {
            dir: dir.clone(),
            source: Source::Dev,
            stamp: 7,
            fingerprint: String::new(),
            files: Err("denied".into()),
            disk: None,
        };
        apply(vec![failed()], cx);
        assert_eq!(cx.global::<Plugins>().list[0].stamp, UNREADABLE);
        assert_eq!(list(cx)[0].error.as_deref(), Some("denied"));
        assert!(
            !apply(vec![failed()], cx),
            "同じ理由で失敗し続ける間は描き直さない"
        );
        assert_eq!(list(cx).len(), 1);
        let files = os::read_tree(&dir, SIZE_LIMIT).map_err(|e| e.to_string());
        apply(
            vec![Change::Read {
                dir: dir.clone(),
                source: Source::Dev,
                stamp: 7,
                fingerprint: String::new(),
                files,
                disk: None,
            }],
            cx,
        );
        assert_eq!(list(cx)[0].error, None, "読めるようになったら動く");
    });
}

/// インストールしたプラグインは、有効にするまで動かさない。無効にするとすぐに止め、消すとフォルダーと許可を消す。
#[gpui::test]
fn installed_plugins_run_only_when_enabled(cx: &mut TestAppContext) {
    let dir = plugin_dir("installed", "com.example.installed", COUNTER);
    let key = "com.example.installed";
    let target = || Target { key, dir: &dir };
    cx.update(|cx| {
        load_now(&dir, Source::Installed, cx);
        assert!(list(cx)[0].disabled);
        assert_eq!(list(cx)[0].page, None, "有効にするまでコードを動かさない");
        enable(target(), &["network".into()], cx);
        assert!(!notices(cx).is_empty(), "見せた権限と違えば有効にしない");
        assert!(cx.global::<Plugins>().approvals.is_empty());
        enable(target(), &[], cx);
        assert_eq!(cx.global::<Plugins>().list[0].stamp, RELOAD);
        load_now(&dir, Source::Installed, cx);
        assert!(!list(cx)[0].disabled);
        assert_eq!(list(cx)[0].page.as_deref(), Some("Counter"));
        disable(target(), cx);
        assert!(list(cx)[0].disabled);
        assert_eq!(list(cx)[0].page, None, "無効にしたらすぐ止める");
        enable(target(), &[], cx);
        load_now(&dir, Source::Installed, cx);
        // 宣言を読めなくなっても、最後に読めた ID の許可を消す。
        fs::write(dir.join("plugin.toml"), "broken").unwrap();
        load_now(&dir, Source::Installed, cx);
        let broken = list(cx)[0].key.clone();
        assert_ne!(broken, key);
        remove(
            Target {
                key: &broken,
                dir: &dir,
            },
            cx,
        );
        assert!(cx.global::<Plugins>().approvals.is_empty(), "許可も消す");
        // 削除している途中は再有効化できない（許可が残らないように）。
        let target = Target {
            key: &broken,
            dir: &dir,
        };
        enable(target, &[], cx);
        assert_eq!(notices(cx)[0].key, "plugins.removing");
    });
    cx.run_until_parked();
    assert!(!dir.exists(), "フォルダーを消す");
    cx.update(|cx| {
        let keys: Vec<_> = notices(cx).into_iter().map(|n| n.key).collect();
        assert_eq!(keys, ["plugins.removing"], "削除は失敗していない");
    });
}

/// 確認後に同じ ID の別ディレクトリーへ替わっていたら削除しない。
#[gpui::test]
fn a_changed_target_is_not_removed(cx: &mut TestAppContext) {
    let a = plugin_dir("target-a", "com.example.target", COUNTER);
    let b = plugin_dir("target-b", "com.example.target", COUNTER);
    cx.update(|cx| {
        load_now(&a, Source::Installed, cx);
        apply(vec![Change::Removed(a.clone())], cx);
        load_now(&b, Source::Installed, cx);
        remove(
            Target {
                key: "com.example.target",
                dir: &a,
            },
            cx,
        );
        assert!(!notices(cx).is_empty());
    });
    cx.run_until_parked();
    assert!(b.exists(), "替わった先のフォルダーは消さない");
}

/// 監視開始後に要求されたリロードは、その監視結果で消さない（要求前の内容を読んだ可能性がある）。
#[gpui::test]
fn a_reload_requested_during_a_scan_is_kept(cx: &mut TestAppContext) {
    let dir = plugin_dir("request", "com.example.request", COUNTER);
    let read = |dir: &Path| Change::Read {
        dir: dir.to_path_buf(),
        source: Source::Dev,
        stamp: 5,
        fingerprint: String::new(),
        files: os::read_tree(dir, SIZE_LIMIT).map_err(|e| e.to_string()),
        disk: None,
    };
    cx.update(|cx| {
        load_now(&dir, Source::Dev, cx);
        let since = cx.global::<Plugins>().requests;
        let scanned = read(&dir);
        reload("com.example.request", cx);
        apply_scan(vec![scanned], since, cx);
        assert_eq!(cx.global::<Plugins>().list[0].stamp, RELOAD, "頼みを残す");
        let since = cx.global::<Plugins>().requests;
        apply_scan(vec![read(&dir)], since, cx);
        assert_eq!(
            cx.global::<Plugins>().list[0].stamp,
            5,
            "頼んだ後の見張りで済む"
        );
    });
}

/// 版を上げて権限を増やしたら、もう一度有効にしてもらう。別のフォルダーに置いた同じ ID のプラグインにも求める。
#[test]
fn new_permissions_need_another_approval() {
    let mut manifest = Manifest::parse(
        "id = \"com.example.p\"\nname = \"P\"\nversion = \"1\"\napi = 1\n",
        false,
    )
    .unwrap();
    let dir = Path::new("plugins/p");
    let grant = Grant {
        dir: dir.into(),
        fingerprint: String::new(),
        permissions: Vec::new(),
    };
    let approvals = Approvals::from([("com.example.p".to_string(), grant)]);
    assert!(approved(&manifest, dir, "", &approvals));
    assert!(!approved(&manifest, dir, "other", &approvals));
    assert!(!approved(
        &manifest,
        Path::new("plugins/other"),
        "",
        &approvals
    ));
    manifest.permissions.push("network".into());
    assert!(!approved(&manifest, dir, "", &approvals));
    assert!(!approved(&manifest, dir, "", &Approvals::new()));
}

/// [`freezing_stops_every_way_to_run_a_plugin`] が子のプロセスとして動かす役（凍結は戻せず、ほかのテストに影響するため）。
#[gpui::test]
#[ignore = "freezing_stops_every_way_to_run_a_plugin から子のプロセスとして呼ぶ"]
fn freeze_child(cx: &mut TestAppContext) {
    let dir = plugin_dir("freeze", "com.example.freeze", COUNTER);
    let waiting = plugin_dir("freeze-waiting", "com.example.waiting", COUNTER);
    let root = plugin_dir("freeze-root", "com.example.root", COUNTER);
    let manifest = "id = \"com.example.packed\"\nname = \"P\"\nversion = \"1\"\napi = 1\n";
    let package = root.join("new.nyawplugin");
    let bytes = package::tests::zip(&[("plugin.toml", manifest), ("init.luau", COUNTER)]);
    fs::write(&package, bytes).unwrap();
    cx.update(|cx| {
        load_now(&dir, Source::Dev, cx);
        load_now(&waiting, Source::Installed, cx);
        assert_eq!(list(cx)[0].page.as_deref(), Some("Counter"));
        let before = list(cx);

        freeze();
        // 動いていたものは、もう呼べず、つなげない。
        let plugins = cx.global::<Plugins>();
        let plugin = &plugins.list[0];
        let vm = plugin.vm.as_ref().unwrap();
        let render = vm.page().unwrap().render;
        let error = vm.call::<Value>(&render, (), "en").unwrap_err();
        assert!(error.to_string().contains("frozen"), "{error}");
        // 時間の上限を通さずに呼んでも、割り込みで打ち切る。
        assert!(render.call::<Value>(()).is_err());
        assert!(!may_connect(plugin, plugins));
        // 新しく読み込んだり、有効にしたり、インストールしたりもできない。
        assert!(Vm::start("x", &[], "en", &[], Default::default()).is_err());
        assert!(read(&dir).is_err());
        assert!(install(&package, &root).is_err());
        let target = Target {
            key: "com.example.waiting",
            dir: &waiting,
        };
        enable(target, &[], cx);
        assert!(cx.global::<Plugins>().approvals.is_empty());
        load_bundled(cx);
        load_now(&root, Source::Dev, cx);
        assert_eq!(list(cx), before, "何も増えない");
    });
    for dir in [&dir, &waiting, &root] {
        let _ = fs::remove_dir_all(dir);
    }
}

/// 凍結すると、動いていたプラグインも含めて、コードの実行、通信、読み込み、許可、インストールのどれもできない。
#[test]
fn freezing_stops_every_way_to_run_a_plugin() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "tests::freeze_child"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains("1 passed"),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// 権限を変えずに内容だけを変更したバージョンは、再有効化するまで動かさない。確認中に変更された内容も有効にしない。
#[gpui::test]
fn changed_contents_need_another_approval(cx: &mut TestAppContext) {
    let key = "com.example.contents";
    let dir = plugin_dir("contents", key, COUNTER);
    let target = || Target { key, dir: &dir };
    cx.update(|cx| {
        load_now(&dir, Source::Installed, cx);
        let shown = list(cx)[0].fingerprint.clone();
        enable(target(), &[], cx);
        load_now(&dir, Source::Installed, cx);
        assert!(!list(cx)[0].disabled);
        fs::write(dir.join("init.luau"), format!("{COUNTER}\n-- changed")).unwrap();
        load_now(&dir, Source::Installed, cx);
        assert!(list(cx)[0].disabled, "替わった中身は動かさない");
        assert_eq!(list(cx)[0].page, None);
        enable_shown(target(), &[], &shown, cx);
        assert_eq!(notices(cx)[0].key, "plugins.changed");
        load_now(&dir, Source::Installed, cx);
        assert!(list(cx)[0].disabled, "見せた中身と違えば有効にしない");
        enable(target(), &[], cx);
        load_now(&dir, Source::Installed, cx);
        assert!(!list(cx)[0].disabled);
    });
    let _ = fs::remove_dir_all(&dir);
}

/// 許可ファイルを読めずに確認できなかった確定では有効にしない（その間に他の nyaw が無効化していても分からない）。
#[gpui::test]
fn an_unreadable_approval_file_does_not_approve(cx: &mut TestAppContext) {
    let key = "com.example.unreadable";
    let dir = plugin_dir("unreadable", key, COUNTER);
    let target = || Target { key, dir: &dir };
    cx.update(|cx| {
        load_now(&dir, Source::Installed, cx);
        let shown = list(cx)[0].fingerprint.clone();
        let current = read(&dir).ok().map(|files| fingerprint(&files));
        let started = Started {
            revoked: revoked_count(&dir, cx),
            before: None,
            on_file: OnFile::Unreadable("broken".into()),
        };
        enable_read(target(), &[], &shown, current.as_deref(), started, cx);
        assert_eq!(notices(cx)[0].key, "plugins.enable_unchecked");
        load_now(&dir, Source::Installed, cx);
        assert!(list(cx)[0].disabled);
    });
    let _ = fs::remove_dir_all(&dir);
}

/// 監視がリロードする前に変更された内容も、確定時に（別スレッドで現在の内容を読んで）検出し有効にしない。
#[gpui::test]
fn contents_changed_before_the_next_scan_are_not_approved(cx: &mut TestAppContext) {
    let key = "com.example.unscanned";
    let dir = plugin_dir("unscanned", key, COUNTER);
    let target = || Target { key, dir: &dir };
    let shown = cx.update(|cx| {
        load_now(&dir, Source::Installed, cx);
        list(cx)[0].fingerprint.clone()
    });
    fs::write(dir.join("init.luau"), format!("{COUNTER}\n-- changed")).unwrap();
    cx.update(|cx| super::enable(target(), &[], &shown, cx));
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(notices(cx)[0].key, "plugins.changed");
        assert!(
            cx.global::<Plugins>().approvals.is_empty(),
            "見せた後に替わった中身は有効にしない"
        );
        load_now(&dir, Source::Installed, cx);
        assert!(list(cx)[0].disabled);
    });
    let shown = cx.update(|cx| list(cx)[0].fingerprint.clone());
    cx.update(|cx| super::enable(target(), &[], &shown, cx));
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(notices(cx).iter().all(|n| n.key != "plugins.changed"));
        load_now(&dir, Source::Installed, cx);
        assert!(!list(cx)[0].disabled);
    });
    let _ = fs::remove_dir_all(&dir);
}

/// 有効化の確定が現在の内容を読んでいる間に無効化したら、遅延完了した確定では有効にしない。
#[gpui::test]
fn disabling_while_an_approval_is_reading_wins(cx: &mut TestAppContext) {
    let key = "com.example.late";
    let dir = plugin_dir("late", key, COUNTER);
    let target = || Target { key, dir: &dir };
    cx.update(|cx| {
        load_now(&dir, Source::Installed, cx);
        let shown = list(cx)[0].fingerprint.clone();
        super::enable(target(), &[], &shown, cx);
        super::enable(target(), &[], &shown, cx);
        disable(target(), cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(
            cx.global::<Plugins>().approvals.is_empty(),
            "無効にしたものを戻さない"
        );
        load_now(&dir, Source::Installed, cx);
        assert!(list(cx)[0].disabled);
    });
    let _ = fs::remove_dir_all(&dir);
}

/// 指紋を記録しない版の nyaw が書いた許可では動かさない（何を許可したのか分からないため）。
#[test]
fn approvals_without_a_fingerprint_match_nothing() {
    let file: ApprovalFile =
        toml::from_str("[enabled.\"com.example.old\"]\ndir = \"plugins/old\"\npermissions = []\n")
            .unwrap();
    let manifest = Manifest::parse(
        "id = \"com.example.old\"\nname = \"P\"\nversion = \"1\"\napi = 1\n",
        false,
    )
    .unwrap();
    let print = fingerprint(&[("init.luau".into(), b"x".to_vec())]);
    assert!(!approved(
        &manifest,
        Path::new("plugins/old"),
        &print,
        &file.enabled
    ));
}

/// 宣言が壊れたまま再起動しても、削除するとそのディレクトリーへの許可を消す（許可にディレクトリーを記録してある）。起動時に
/// 許可ファイルを読めず、許可がファイルにしか無くても消す。
#[gpui::test]
fn removing_an_unreadable_plugin_after_a_restart_revokes_its_grant(cx: &mut TestAppContext) {
    let dir = plugin_dir("restart", "com.example.restart", COUNTER);
    fs::write(dir.join("plugin.toml"), "broken").unwrap();
    let grant = || Grant {
        dir: dir.clone(),
        fingerprint: String::new(),
        permissions: Vec::new(),
    };
    let path = dir.parent().unwrap().join("restart-approvals.toml");
    let kept = Grant {
        dir: dir.with_file_name("kept"),
        fingerprint: String::new(),
        permissions: Vec::new(),
    };
    let file = ApprovalFile {
        enabled: Approvals::from([
            ("com.example.restart".to_string(), grant()),
            ("com.example.kept".to_string(), kept),
        ]),
    };
    fs::write(&path, toml::to_string(&file).unwrap()).unwrap();
    for memory in [
        Approvals::from([("com.example.restart".to_string(), grant())]),
        Approvals::new(),
    ] {
        cx.update(|cx| {
            // 再起動直後: このディレクトリーの宣言は読めない。
            cx.set_global(Plugins {
                approvals: memory,
                store: Store::File(path.clone()),
                ..Plugins::default()
            });
            load_now(&dir, Source::Installed, cx);
            let key = list(cx)[0].key.clone();
            remove(
                Target {
                    key: &key,
                    dir: &dir,
                },
                cx,
            );
            assert!(cx.global::<Plugins>().approvals.is_empty());
        });
        cx.run_until_parked();
        assert!(!dir.exists());
        let ids: Vec<_> = read_approvals(&path).unwrap().into_keys().collect();
        assert_eq!(
            ids,
            ["com.example.kept"],
            "ファイルからも消し、ほかのフォルダーへの許可は残す"
        );
        // 次の回のために戻す。
        let dir = plugin_dir("restart", "com.example.restart", COUNTER);
        fs::write(dir.join("plugin.toml"), "broken").unwrap();
        fs::write(&path, toml::to_string(&file).unwrap()).unwrap();
    }
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(path.with_extension("lock"));
    let _ = fs::remove_dir_all(&dir);
}

/// ほかの操作が成功しても、関係のない失敗の通知は消さない。保存の失敗は、それより後の保存が成功したら消す。
#[gpui::test]
fn a_failure_stays_until_it_is_resolved(cx: &mut TestAppContext) {
    let dir = PathBuf::from("plugins/a");
    let unsaved = || Err(Notice::new("plugins.disable_unsaved", "denied"));
    cx.update(|cx| {
        cx.set_global(Plugins::default());
        // 削除（保存1）の途中で無効化の保存2が失敗し、その後で削除が終わる。
        finished(2, unsaved(), None, None, cx);
        finished(1, Ok(1), Some(dir.clone()), Some(Ok(())), cx);
        assert_eq!(notices(cx).len(), 1, "先の保存の成功では消さない");
        finished(3, Ok(3), None, None, cx);
        assert!(
            notices(cx).is_empty(),
            "後の保存が成功したら、失敗した変更も書かれている"
        );
        // 結果が逆順に届いても同じ（後の保存8の成功の後に、先の保存7の失敗が届く）。
        finished(8, Ok(8), None, None, cx);
        finished(7, unsaved(), None, None, cx);
        assert!(notices(cx).is_empty(), "もう解けている失敗は知らせない");
        // 削除をやめた失敗（許可を保存できなかった）は、後の保存が成功しても、フォルダーを消すまで残す。
        finished(12, unsaved(), Some(dir.clone()), None, cx);
        finished(13, Ok(13), None, None, cx);
        assert_eq!(notices(cx).len(), 1);
        finished(14, Ok(14), Some(dir.clone()), Some(Ok(())), cx);
        assert!(notices(cx).is_empty());
        // 削除の失敗は、そのフォルダーの削除が成功するまで残す。
        let failed = Some(Err(Notice::new("plugins.remove_failed", "busy")));
        finished(9, Ok(9), Some(dir.clone()), failed, cx);
        finished(10, Ok(10), None, None, cx);
        assert_eq!(notices(cx).len(), 1);
        finished(11, Ok(11), Some(dir), Some(Ok(())), cx);
        assert!(notices(cx).is_empty());
    });
}

/// 許可はファイルに保存され、再起動すると読み戻せる。他の nyaw が変えた許可は書き戻さず、読めないファイルは上書きしない。
#[gpui::test]
fn approvals_are_saved_and_read_back(cx: &mut TestAppContext) {
    let dir = plugin_dir("saved", "com.example.saved", COUNTER);
    let path = dir.parent().unwrap().join("saved-approvals.toml");
    let _ = fs::remove_file(&path);
    let target = || Target {
        key: "com.example.saved",
        dir: &dir,
    };
    cx.update(|cx| {
        cx.set_global(Plugins {
            store: Store::File(path.clone()),
            ..Plugins::default()
        });
        load_now(&dir, Source::Installed, cx);
        enable(target(), &[], cx);
    });
    cx.run_until_parked();
    let saved = read_approvals(&path).unwrap();
    cx.update(|cx| assert_eq!(saved, cx.global::<Plugins>().approvals));
    assert_eq!(saved["com.example.saved"].dir, dir);

    // ほかの nyaw が、このプラグインを無効にし、別のプラグインを有効にした。
    let grant = Grant {
        dir: "elsewhere".into(),
        fingerprint: String::new(),
        permissions: Vec::new(),
    };
    let other = Approvals::from([("com.example.other".to_string(), grant)]);
    let text = toml::to_string(&ApprovalFile { enabled: other }).unwrap();
    fs::write(&path, text).unwrap();
    // この nyaw で別のプラグインを有効にしても、書けた変更は書き直さないので、取り消された許可は戻らない。
    let second = plugin_dir("saved-second", "com.example.second", COUNTER);
    cx.update(|cx| {
        load_now(&second, Source::Installed, cx);
        let target = Target {
            key: "com.example.second",
            dir: &second,
        };
        enable(target, &[], cx);
    });
    cx.run_until_parked();
    let file: ApprovalFile = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let ids: Vec<_> = file.enabled.keys().map(String::as_str).collect();
    assert_eq!(ids, ["com.example.other", "com.example.second"]);
    cx.update(|cx| assert!(notices(cx).is_empty()));

    // 読めないファイルは上書きせず、保存の失敗を通知する。
    fs::write(&path, "broken").unwrap();
    cx.update(|cx| enable(target(), &[], cx));
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "broken");
    cx.update(|cx| assert_eq!(notices(cx)[0].key, "plugins.enable_unsaved"));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(path.with_extension("lock"));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&second);
}

/// 設定ディレクトリーが不明なら保存の失敗として通知する（再起動すると戻るため）。
#[gpui::test]
fn an_unknown_config_folder_is_a_save_failure(cx: &mut TestAppContext) {
    let dir = plugin_dir("unknown", "com.example.unknown", COUNTER);
    cx.update(|cx| {
        cx.set_global(Plugins {
            store: Store::Unknown,
            ..Plugins::default()
        });
        load_now(&dir, Source::Installed, cx);
        let target = Target {
            key: "com.example.unknown",
            dir: &dir,
        };
        enable(target, &[], cx);
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(notices(cx)[0].key, "plugins.enable_unsaved"));
    let _ = fs::remove_dir_all(&dir);
}

/// 削除完了後、監視が行を外す前に有効にしても、消したディレクトリーへの許可は作らない。
#[gpui::test]
fn a_removed_folder_cannot_be_enabled(cx: &mut TestAppContext) {
    let dir = plugin_dir("removed", "com.example.removed", COUNTER);
    let target = || Target {
        key: "com.example.removed",
        dir: &dir,
    };
    cx.update(|cx| {
        cx.set_global(Plugins::default());
        load_now(&dir, Source::Installed, cx);
        remove(target(), cx);
    });
    cx.run_until_parked();
    assert!(!dir.exists());
    cx.update(|cx| {
        assert_eq!(list(cx).len(), 1, "見張りが動くまで、行は残る");
        enable(target(), &[], cx);
        assert!(cx.global::<Plugins>().approvals.is_empty());
        assert_eq!(notices(cx)[0].key, "plugins.changed");
    });
}

/// 変更は、名指ししたフォルダーへの許可だけを変える。無くなったフォルダーへの許可は書かない。
#[test]
fn edits_touch_only_the_folders_they_name() {
    let here = plugin_dir("edits", "com.example.edits", COUNTER);
    let grant = |dir: &Path| Grant {
        dir: dir.into(),
        fingerprint: String::new(),
        permissions: Vec::new(),
    };
    let mut enabled = Approvals::from([("com.example.a".to_string(), grant(Path::new("other")))]);
    let mut pending = Pending::default();
    // 見せたのとは別のフォルダーへの許可は、無効にしても残る。
    pending.push(Edit::Revoke("com.example.a".into(), here.clone()));
    // 消えたフォルダーへの許可は書かない。
    pending.push(Edit::Grant(
        "com.example.b".into(),
        grant(&here.join("nyaw-gone")),
    ));
    pending.push(Edit::Grant("com.example.c".into(), grant(&here)));
    let gone = pending.apply(&mut enabled);
    assert_eq!(gone, ["com.example.b"], "書かなかった有効を知らせる");
    let ids: Vec<_> = enabled.keys().map(String::as_str).collect();
    assert_eq!(ids, ["com.example.a", "com.example.c"]);
    // 確定を読んでいる間に、ほかの nyaw が替えた許可は書かない（替わっていなければ書く）。
    let newer = Grant {
        fingerprint: "newer".into(),
        ..grant(&here)
    };
    let mut checked = Pending::default();
    checked.push(Edit::GrantIf(
        "com.example.c".into(),
        newer.clone(),
        Some(grant(Path::new("before"))),
    ));
    checked.push(Edit::GrantIf("com.example.d".into(), grant(&here), None));
    let mut file = enabled.clone();
    let (_, dropped) = checked.write_to(&mut file);
    assert_eq!(
        dropped,
        [(1, "com.example.c".to_string(), newer.clone())],
        "書かなかった有効を知らせる"
    );
    assert_eq!(file.get("com.example.c"), enabled.get("com.example.c"));
    assert_eq!(file.get("com.example.d"), Some(&grant(&here)));
    let mut view = enabled.clone();
    checked.apply(&mut view);
    assert_eq!(view.get("com.example.c"), Some(&newer), "表示には当てる");
    pending.push(Edit::Removed(here.clone()));
    let written = pending.clone();
    pending.push(Edit::Revoke("com.example.a".into(), "other".into()));
    pending.forget(&written);
    assert_eq!(pending.changes.len(), 1, "書いている間に増えた変更は残す");
    let _ = fs::remove_dir_all(&here);
}

/// 削除の取り消しをほかの保存が先に書き、その後でほかの nyaw がそのフォルダーへの許可を書いても、削除はその許可を消して
/// からフォルダーを消す。削除の後で、ほかの nyaw が古い一覧から有効にしても、消したフォルダーへの許可は書かれない。
#[test]
fn a_removal_revokes_its_folder_in_either_save_order() {
    let dir = plugin_dir("race", "com.example.race", COUNTER);
    let path = dir.parent().unwrap().join("race-approvals.toml");
    let _ = fs::remove_file(&path);
    let store = Store::File(path.clone());
    let grant = Grant {
        dir: dir.clone(),
        fingerprint: String::new(),
        permissions: Vec::new(),
    };
    let mut x = Plugins {
        store: store.clone(),
        ..Plugins::default()
    };
    lock(&x.pending).push(Edit::Removed(dir.clone()));
    let shown = content_fingerprint(&dir).unwrap();
    let (_, removal) = x.save(Some((dir.clone(), shown)));
    let (_, other) = x.save(None);
    assert!(other().0.is_ok(), "取り消しを先に書いて、列から外す");
    // フォルダーが残っている間に、ほかの nyaw が有効にした。
    let mut y = Plugins {
        store: store.clone(),
        ..Plugins::default()
    };
    y.grant("com.example.race", grant.clone());
    assert!(y.save(None).1().0.is_ok());
    assert_eq!(read_approvals(&path).unwrap().len(), 1);

    let (written, removed, _) = removal();
    assert!(written.is_ok());
    assert!(matches!(removed, Some(Ok(()))));
    assert!(
        read_approvals(&path).unwrap().is_empty(),
        "削除が許可を消す"
    );
    assert!(!dir.exists());

    // 削除の後で、ほかの nyaw が古い一覧から有効にした。
    y.grant("com.example.race", grant);
    assert!(y.save(None).1().0.is_ok());
    assert!(
        read_approvals(&path).unwrap().is_empty(),
        "消したフォルダーへの許可は書かない"
    );
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(path.with_extension("lock"));
}

/// [`approvals_survive_racing_processes`] が子のプロセスとして動かす役。環境変数で役と、許可のファイルとフォルダーを受け取る。
#[test]
#[ignore = "approvals_survive_racing_processes から子のプロセスとして呼ぶ"]
fn race_child() {
    let var = |name: &str| std::env::var(name).unwrap();
    let path = PathBuf::from(var("NYAW_RACE_FILE"));
    let dir = PathBuf::from(var("NYAW_RACE_DIR"));
    let id = var("NYAW_RACE_ID");
    let mut plugins = Plugins {
        store: Store::File(path),
        ..Plugins::default()
    };
    let save = |plugins: &mut Plugins, remove: Option<(PathBuf, String)>| {
        let (written, removed, _) = plugins.save(remove).1();
        written.unwrap();
        if let Some(removed) = removed {
            removed.unwrap();
        }
    };
    let grant = || Grant {
        dir: dir.clone(),
        fingerprint: String::new(),
        permissions: Vec::new(),
    };
    match var("NYAW_RACE_ROLE").as_str() {
        // 有効と無効を繰り返し、無効で終わる。
        "toggle" => {
            for _ in 0..RACE_ROUNDS {
                plugins.grant(&id, grant());
                save(&mut plugins, None);
                plugins.revoke(&id, dir.clone());
                save(&mut plugins, None);
            }
        }
        // 無効と有効を繰り返し、有効で終わる。
        "keep" => {
            for _ in 0..RACE_ROUNDS {
                plugins.revoke(&id, dir.clone());
                save(&mut plugins, None);
                plugins.grant(&id, grant());
                save(&mut plugins, None);
            }
        }
        // ほかの役が動いている間に、フォルダーを削除する。
        "remove" => {
            std::thread::sleep(Duration::from_millis(50));
            lock(&plugins.pending).push(Edit::Removed(dir.clone()));
            let shown = content_fingerprint(&dir).unwrap();
            save(&mut plugins, Some((dir, shown)));
        }
        // 削除と重なるように、同じフォルダーを有効にし続ける（古い一覧から有効にする）。
        "enable" => {
            for _ in 0..RACE_ROUNDS * 2 {
                plugins.grant(&id, grant());
                save(&mut plugins, None);
            }
        }
        role => panic!("unknown role {role}"),
    }
}

const RACE_ROUNDS: usize = 40;

/// 4つの nyaw（プロセス）が同じ許可ファイルに同時に保存しても、取り消した許可は戻らず、削除したディレクトリーへの許可は
/// 残らない。
#[test]
fn approvals_survive_racing_processes() {
    let toggle = plugin_dir("race-toggle", "com.example.toggle", COUNTER);
    let keep = plugin_dir("race-keep", "com.example.keep", COUNTER);
    let removed = plugin_dir("race-removed", "com.example.removed", COUNTER);
    let path = toggle.parent().unwrap().join("race-processes.toml");
    let _ = fs::remove_file(&path);
    let roles = [
        ("toggle", &toggle, "com.example.toggle"),
        ("keep", &keep, "com.example.keep"),
        ("remove", &removed, "com.example.removed"),
        ("enable", &removed, "com.example.removed"),
    ];
    let exe = std::env::current_exe().unwrap();
    let children: Vec<_> = roles
        .iter()
        .map(|(role, dir, id)| {
            std::process::Command::new(&exe)
                .args(["--ignored", "--exact", "tests::race_child", "--quiet"])
                .env("NYAW_RACE_ROLE", role)
                .env("NYAW_RACE_FILE", &path)
                .env("NYAW_RACE_DIR", dir)
                .env("NYAW_RACE_ID", id)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    for (mut child, (role, ..)) in children.into_iter().zip(roles) {
        assert!(child.wait().unwrap().success(), "{role} が失敗した");
    }
    let file: ApprovalFile = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let ids: Vec<_> = file.enabled.keys().map(String::as_str).collect();
    assert_eq!(
        ids,
        ["com.example.keep"],
        "取り消した許可も、削除したフォルダーへの許可も残らない"
    );
    assert_eq!(file.enabled["com.example.keep"].dir, keep);
    assert!(!removed.exists());
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(path.with_extension("lock"));
    let _ = fs::remove_dir_all(&toggle);
    let _ = fs::remove_dir_all(&keep);
}

/// 他の nyaw が許可ファイルを変えたらリロードして反映する。未書き込みのこの nyaw の変更は保ち、許可が変わった
/// プラグインはリロードする。
#[gpui::test]
fn another_instances_changes_are_picked_up(cx: &mut TestAppContext) {
    let dir = plugin_dir("refresh", "com.example.refresh", COUNTER);
    let grant = |dir: &Path| Grant {
        dir: dir.into(),
        fingerprint: String::new(),
        permissions: Vec::new(),
    };
    cx.update(|cx| {
        let mut allowed = grant(&dir);
        allowed.fingerprint = fingerprint(&os::read_tree(&dir, SIZE_LIMIT).unwrap());
        let approvals = Approvals::from([("com.example.refresh".to_string(), allowed)]);
        cx.set_global(Plugins {
            on_disk: Some(approvals.clone()),
            approvals,
            ..Plugins::default()
        });
        load_now(&dir, Source::Installed, cx);
        assert!(!list(cx)[0].disabled);
        // この nyaw で、まだ書けていない有効がある。
        cx.update_global::<Plugins, _>(|p, _| p.grant("com.example.mine", grant(&dir)));
        // ほかの nyaw が取り消した（このフォルダーを無効にした回数に数え、読み取り中の確定を止める）。
        let revoked = revoked_count(&dir, cx);
        refresh_approvals(Approvals::new(), 0, cx);
        assert_eq!(revoked_count(&dir, cx), revoked + 1);
        let plugins = cx.global::<Plugins>();
        let ids: Vec<_> = plugins.approvals.keys().map(String::as_str).collect();
        assert_eq!(ids, ["com.example.mine"]);
        assert_eq!(
            plugins.list[0].stamp, RELOAD,
            "取り消されたプラグインは読み直す"
        );
    });
    let _ = fs::remove_dir_all(&dir);
}

/// 監視が許可ファイルを読んだ後に取り消しの保存が終わっても、読んだ古い内容で許可を戻さない。
#[gpui::test]
fn a_stale_read_does_not_restore_a_revoked_approval(cx: &mut TestAppContext) {
    let dir = plugin_dir("stale", "com.example.stale", COUNTER);
    let id = "com.example.stale";
    cx.update(|cx| {
        cx.set_global(Plugins::default());
        let revoke = cx.update_global::<Plugins, _>(|p, _| {
            let grant = Grant {
                dir: dir.clone(),
                fingerprint: content_fingerprint(&dir).unwrap(),
                permissions: Vec::new(),
            };
            p.grant(id, grant);
            assert!(p.save(None).1().0.is_ok());
            p.revoke(id, dir.clone());
            p.save(None).1
        });
        // 監視が読んだのは、取り消しを書く前のファイル。
        let read = cx.global::<Plugins>().pending.clone();
        let saved = lock(&read).saved;
        let stale = Approvals::from([(
            id.to_string(),
            Grant {
                dir: dir.clone(),
                fingerprint: content_fingerprint(&dir).unwrap(),
                permissions: Vec::new(),
            },
        )]);
        assert!(revoke().0.is_ok());
        refresh_approvals(stale, saved, cx);
        assert!(cx.global::<Plugins>().approvals.is_empty());
        load_now(&dir, Source::Installed, cx);
        assert!(list(cx)[0].disabled, "取り消したプラグインを動かさない");
    });
    let _ = fs::remove_dir_all(&dir);
}

/// 削除要求後に内容が新しいバージョンへ置き換わったら削除しない。
#[test]
fn a_replaced_plugin_is_not_removed() {
    let dir = plugin_dir("replaced", "com.example.replaced", COUNTER);
    let shown = content_fingerprint(&dir).unwrap();
    let mut plugins = Plugins::default();
    lock(&plugins.pending).push(Edit::Removed(dir.clone()));
    let (_, removal) = plugins.save(Some((dir.clone(), shown)));
    fs::write(dir.join("init.luau"), "-- newer").unwrap();
    let (written, removed, _) = removal();
    assert!(written.is_ok());
    assert!(matches!(removed, Some(Err(_))));
    assert!(dir.exists(), "新しい版は残す");
    let shown = content_fingerprint(&dir).unwrap();
    assert!(matches!(
        plugins.save(Some((dir.clone(), shown))).1().1,
        Some(Ok(()))
    ));
    assert!(!dir.exists());
}

/// 知らないアイコンの名前は、読み込みの失敗にする。
#[gpui::test]
fn an_unknown_page_icon_fails_the_load(cx: &mut TestAppContext) {
    let code = r#"nyaw.page { title = "X", icon = "nope", render = function() return nyaw.ui.column {} end }"#;
    let dir = plugin_dir("bad-icon", "com.example.bad-icon", code);
    cx.update(|cx| {
        cx.set_global(Plugins::default());
        load_now(&dir, Source::Dev, cx);
        let error = list(cx)[0].error.clone().unwrap_or_default();
        assert!(error.contains("unknown icon"), "{error}");
    });
    let _ = fs::remove_dir_all(&dir);
}

/// バーには、固定した順に、ページのあるプラグインだけを並べる。固定はファイルに書き、読み戻せる。
#[gpui::test]
fn pinned_plugins_line_up_on_the_bar(cx: &mut TestAppContext) {
    let first = plugin_dir("pin-first", "com.example.first", COUNTER);
    let second = plugin_dir("pin-second", "com.example.second", COUNTER);
    let pageless = plugin_dir("pin-pageless", "com.example.pageless", "local x = 1");
    let path = first.parent().unwrap().join("pins.toml");
    let _ = fs::remove_file(&path);
    cx.update(|cx| {
        cx.set_global(Plugins {
            pins: SavedList::stored_in(ListStore::File(path.clone())),
            ..Plugins::default()
        });
        for dir in [&first, &second, &pageless] {
            load_now(dir, Source::Dev, cx);
        }
        assert!(bar(cx).is_empty(), "固定するまでは並べない");
        pin("com.example.second", true, cx);
        pin("com.example.first", true, cx);
        pin("com.example.pageless", true, cx);
        let keys: Vec<_> = bar(cx).into_iter().map(|p| p.key).collect();
        assert_eq!(keys, ["com.example.second", "com.example.first"]);
        pin("com.example.second", false, cx);
        let keys: Vec<_> = bar(cx).into_iter().map(|p| p.key).collect();
        assert_eq!(keys, ["com.example.first"]);
    });
    cx.run_until_parked();
    assert_eq!(
        read_list(ListKind::Pins, &path).unwrap(),
        ["com.example.first", "com.example.pageless"]
    );
    for dir in [&first, &second, &pageless] {
        let _ = fs::remove_dir_all(dir);
    }
    let _ = fs::remove_file(&path);
}

/// 固定を書けなければ設定の画面で知らせ（固定のたびに重ねない）、後の保存が書けたら消す。
#[gpui::test]
fn an_unsaved_pin_is_reported_until_a_later_save_succeeds(cx: &mut TestAppContext) {
    let path = std::env::temp_dir().join(format!("nyaw-pins-{}.toml", std::process::id()));
    let _ = fs::remove_file(&path);
    let unsaved = |cx: &mut App| {
        (notices(cx).iter())
            .filter(|n| n.key == "plugins.pin_unsaved")
            .count()
    };
    cx.update(|cx| {
        cx.set_global(Plugins {
            pins: SavedList::stored_in(ListStore::Broken("the config folder is unknown".into())),
            ..Plugins::default()
        });
        pin("com.example.a", true, cx);
        pin("com.example.b", true, cx);
        assert_eq!(unsaved(cx), 1);
        cx.global_mut::<Plugins>().pins.store = ListStore::File(path.clone());
        pin("com.example.a", false, cx);
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(unsaved(cx), 0));
    assert_eq!(read_list(ListKind::Pins, &path).unwrap(), ["com.example.b"]);
    let _ = fs::remove_file(&path);
}

/// 読めない固定のファイルは、空から始めた固定で上書きしない。
#[test]
fn a_broken_pin_file_is_an_error() {
    let path = std::env::temp_dir().join(format!("nyaw-pins-broken-{}.toml", std::process::id()));
    fs::write(&path, "pinned = 3").unwrap();
    assert!(read_list(ListKind::Pins, &path).is_err());
    let _ = fs::remove_file(&path);
    assert_eq!(
        read_list(ListKind::Pins, &path),
        Ok(Vec::new()),
        "無いのは、何も固定していないこと"
    );
}

/// 同梱プラグインは停止・有効化できる。停止したことはファイルに書き、再起動しても停止のままにする。
#[gpui::test]
fn bundled_plugins_can_be_switched_off(cx: &mut TestAppContext) {
    let path = std::env::temp_dir().join(format!("nyaw-bundled-{}.toml", std::process::id()));
    let _ = fs::remove_file(&path);
    let summary = |cx: &mut App| {
        list(cx)
            .into_iter()
            .find(|p| p.key == BUNDLED_SAMPLE)
            .unwrap()
    };
    cx.update(|cx| {
        cx.set_global(Plugins {
            off: SavedList::stored_in(ListStore::File(path.clone())),
            ..Plugins::default()
        });
        load_bundled(cx);
        assert!(!summary(cx).disabled, "最初から動かす");
        set_bundled(BUNDLED_SAMPLE, false, cx);
        assert!(summary(cx).disabled);
        assert_eq!(summary(cx).page, None, "止めたらすぐ止める");
        assert!(
            !bar(cx).iter().any(|p| p.key == BUNDLED_SAMPLE),
            "止めたものはバーに出さない"
        );
    });
    cx.run_until_parked();
    assert_eq!(read_list(ListKind::Off, &path).unwrap(), [BUNDLED_SAMPLE]);
    // 再起動したときも停止のままにする。
    cx.update(|cx| {
        cx.set_global(Plugins {
            off: SavedList {
                ids: vec![BUNDLED_SAMPLE.to_string()],
                ..SavedList::stored_in(ListStore::File(path.clone()))
            },
            ..Plugins::default()
        });
        load_bundled(cx);
        assert!(summary(cx).disabled);
        set_bundled(BUNDLED_SAMPLE, true, cx);
        assert!(!summary(cx).disabled);
        assert!(summary(cx).page.is_some(), "動かしたらすぐ読み込み直す");
    });
    cx.run_until_parked();
    assert_eq!(
        read_list(ListKind::Off, &path).unwrap(),
        Vec::<String>::new()
    );
    let _ = fs::remove_file(&path);
}

/// 止める同梱プラグインの並びを読めなければ、同梱のものをすべて止めて始め、ファイルは上書きしない。無ければ（初めての
/// 起動）、どれも動かす。
#[gpui::test]
fn an_unreadable_bundled_list_keeps_bundled_plugins_off(cx: &mut TestAppContext) {
    let path =
        std::env::temp_dir().join(format!("nyaw-bundled-broken-{}.toml", std::process::id()));
    let _ = fs::remove_file(&path);
    let missing = SavedList::read_from(ListKind::Off, Some(path.clone()));
    assert!(missing.ids.is_empty());
    assert!(matches!(missing.store, ListStore::File(_)));
    fs::write(&path, "disabled = [").unwrap();
    let broken = SavedList::read_from(ListKind::Off, Some(path.clone()));
    assert!(matches!(broken.store, ListStore::Broken(_)));
    let ids = broken.ids.clone();
    assert_eq!(ids, bundled_ids(), "同梱のものをすべて止める");
    assert!(ids.iter().any(|id| id == BUNDLED_SAMPLE));
    cx.update(|cx| {
        cx.set_global(Plugins {
            off: broken,
            ..Plugins::default()
        });
        load_bundled(cx);
        assert!(
            list(cx).iter().all(|p| p.disabled),
            "どれを止めたか分からないので、動かさない"
        );
        set_bundled(BUNDLED_SAMPLE, true, cx);
        assert!(
            list(cx)
                .iter()
                .any(|p| p.key == BUNDLED_SAMPLE && !p.disabled)
        );
    });
    cx.run_until_parked();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "disabled = [",
        "読めなかったファイルは上書きしない"
    );
    let _ = fs::remove_file(&path);
}

/// 停止したまま起動した同梱プラグインも、起動時に読んだ値を保持する。再起動後、保存値を渡して書ける。
#[gpui::test]
fn a_bundled_plugin_started_off_keeps_its_stored_values(cx: &mut TestAppContext) {
    let id = BUNDLED_SAMPLE;
    let data = std::env::temp_dir().join(format!("nyaw-bundled-data-{}", std::process::id()));
    let _ = fs::remove_dir_all(&data);
    fs::create_dir_all(&data).unwrap();
    let values = storage::Values::from([("kept".to_string(), "1".to_string())]);
    cx.update(|cx| {
        cx.set_global(Plugins {
            data_dir: Some(data.clone()),
            off: SavedList {
                ids: vec![id.to_string()],
                ..SavedList::default()
            },
            ..Plugins::default()
        });
        let mut changes = bundled(Some(&bundled_dir("sample")));
        for change in &mut changes {
            if let Change::Read { disk, .. } = change {
                *disk = Some((id.to_string(), Ok(values.clone())));
            }
        }
        apply(changes, cx);
        assert!(list(cx).iter().any(|p| p.key == id && p.disabled));
        set_bundled(id, true, cx);
        assert!(list(cx).iter().any(|p| p.key == id && !p.disabled));
        let kept = &cx.global::<Plugins>().stored[id];
        assert_eq!(kept.values.get("kept").map(String::as_str), Some("1"));
        assert!(kept.writable, "読めた値なので、動かし直した後も書く");
    });
    cx.run_until_parked();
    let _ = fs::remove_dir_all(&data);
}

/// リロードや、有効・無効の切り替え（同梱のものも）で一覧の並びを変えない。
#[gpui::test]
fn reloading_or_toggling_keeps_the_list_order(cx: &mut TestAppContext) {
    let names = ["order-a", "order-b", "order-c"];
    let dirs: Vec<_> = (names.iter())
        .map(|n| plugin_dir(n, &format!("com.example.{n}"), COUNTER))
        .collect();
    cx.update(|cx| {
        load_bundled(cx);
        for dir in &dirs {
            load_now(dir, Source::Installed, cx);
        }
        let order = |cx: &mut App| -> Vec<String> { list(cx).into_iter().map(|p| p.key).collect() };
        let before = order(cx);
        let key = |i: usize| format!("com.example.{}", names[i]);
        for i in [0, 1] {
            let k = key(i);
            enable(
                Target {
                    key: &k,
                    dir: &dirs[i],
                },
                &[],
                cx,
            );
            load_now(&dirs[i], Source::Installed, cx);
            assert!(!list(cx).iter().find(|p| p.key == k).unwrap().disabled);
            assert_eq!(order(cx), before, "有効にしても並びを変えない");
        }
        let k = key(0);
        disable(
            Target {
                key: &k,
                dir: &dirs[0],
            },
            cx,
        );
        assert_eq!(order(cx), before, "無効にしても並びを変えない");
        reload(&key(1), cx);
        load_now(&dirs[1], Source::Installed, cx);
        assert_eq!(order(cx), before, "読み直しても並びを変えない");
        set_bundled(BUNDLED_SAMPLE, false, cx);
        set_bundled(BUNDLED_SAMPLE, true, cx);
        assert_eq!(
            order(cx),
            before,
            "同梱のものを止めて動かしても並びを変えない"
        );
    });
    for dir in &dirs {
        let _ = fs::remove_dir_all(dir);
    }
}

/// `media` の権限を宣言したプラグインのフォルダー。
fn media_plugin(name: &str, code: &str) -> PathBuf {
    let dir = plugin_dir(name, &format!("com.example.{name}"), code);
    let manifest = format!(
        "id = \"com.example.{name}\"\nname = \"Test\"\nversion = \"1.0.0\"\napi = 1\npermissions = [\"media\"]\n"
    );
    fs::write(dir.join("plugin.toml"), manifest).unwrap();
    dir
}

fn playing(raise: bool) -> std::sync::Arc<kernel::subsystems::media::NowPlaying> {
    use kernel::subsystems::media;
    std::sync::Arc::new(media::NowPlaying {
        title: "Song".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        playing: false,
        position: Duration::from_secs(65),
        duration: Some(Duration::from_secs(200)),
        at: std::time::Instant::now(),
        app: media::App {
            id: "Player.exe".into(),
            name: "Player".into(),
            icon: None,
            exe: None,
        },
        art: None,
        backdrop: None,
        light: Some(true),
        controls: media::Controls {
            play_pause: true,
            next: true,
            previous: false,
            seek: true,
            raise,
        },
        session: Default::default(),
        sessions: 2,
    })
}

const PLAYER: &str = r#"
local ui = nyaw.ui
nyaw.page { title = "Player", render = function()
    local m = nyaw.media.current()
    -- 描画の中で頼んだ操作は捨てる。
    nyaw.media.next()
    if not m then
        return ui.text("nothing", { id = "nothing" })
    end
    return ui.layers { theme = m.light and "light" or "dark",
        ui.image("media:backdrop", { dim = true }),
        ui.column { align = "center", justify = "center", fill = true,
            ui.text(m.title .. " " .. m.app.name .. " " .. m.position .. "/" .. m.duration, { id = "title" }),
            ui.progress { id = "seek", value = m.position / m.duration, on_seek = function(at)
                nyaw.media.seek(at * m.duration)
            end },
            ui.button { id = "play", icon = "play", tooltip = "Play", on_press = nyaw.media.play_pause },
            ui.button { id = "switch", icon = "skip-forward", on_press = function() nyaw.media.switch(true) end },
            ui.button { id = "app", image = "media:app-icon", icon = "x", variant = "glass",
                disabled = not m.app.can_open, on_press = nyaw.media.open_app },
        },
    }
end }
"#;

fn requests(cx: &mut VisualTestContext) -> Vec<kernel::Request> {
    cx.update(|_, cx| std::mem::take(&mut cx.default_global::<ui::PanelControl>().requests))
}

/// `media` 権限があれば再生中のメディアを読んで描画し、ハンドラーから要求した操作をホストが行う。描画中に要求した操作は破棄する。
#[gpui::test]
fn a_media_page_shows_the_song_and_sends_commands(cx: &mut TestAppContext) {
    use kernel::subsystems::media::Command;
    let dir = media_plugin("player", PLAYER);
    cx.update(|cx| cx.default_global::<ui::PanelControl>().media = Some(playing(true)));
    let cx = open(cx, &dir, "com.example.player");
    assert_eq!(cx.update(|_, cx| list(cx)[0].error.clone()), None);
    assert!(cx.debug_bounds("title").is_some());
    assert_eq!(requests(cx), [], "描画の中の next は捨てる");
    click(cx, "play");
    click(cx, "switch");
    assert_eq!(
        requests(cx),
        [
            kernel::Request::Media(Default::default(), Command::PlayPause),
            kernel::Request::Media(Default::default(), Command::Switch(true)),
        ]
    );
    // 右端の近くを押すと、曲の終わりの近くへ。
    let bar = cx.debug_bounds("seek").unwrap();
    assert_eq!(
        bar.size.height,
        gpui::px(32.0),
        "縦に並べても、残りの高さまで広げない"
    );
    cx.simulate_click(
        gpui::point(bar.right() - gpui::px(1.0), bar.center().y),
        Modifiers::none(),
    );
    cx.run_until_parked();
    let last = requests(cx).pop();
    assert!(
        matches!(last, Some(kernel::Request::Media(_, Command::Seek(d))) if d > Duration::from_secs(190)),
        "{last:?}"
    );
    // ウィンドウを探す処理が無ければ、プレイヤーに前面化を要求する。
    click(cx, "app");
    assert_eq!(
        requests(cx),
        [kernel::Request::Media(Default::default(), Command::Raise)]
    );
    // 何も再生していなければ nil。
    cx.update(|_, cx| cx.default_global::<ui::PanelControl>().media = None);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("nothing").is_some());
    let _ = fs::remove_dir_all(&dir);
}

/// アプリのウィンドウを開く処理は、ダッシュボードが入れたものを、押したページのパネルで呼ぶ。
#[gpui::test]
fn opening_the_app_goes_to_the_dashboard(cx: &mut TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;
    #[derive(Clone, Default)]
    struct Apps(Rc<RefCell<Vec<Option<PanelId>>>>);
    impl MediaApps for Apps {
        fn window(
            &self,
            app: &kernel::subsystems::media::App,
            _: bool,
            _: &mut App,
        ) -> Option<AppWindow> {
            (app.name == "Player").then_some(AppWindow { icon: None })
        }
        fn open(&self, from: Option<PanelId>, _: &mut App) {
            self.0.borrow_mut().push(from);
        }
    }
    let apps = Apps::default();
    let dir = media_plugin("opener", PLAYER);
    let host = apps.clone();
    cx.update(move |cx| {
        // 前面化はできなくても、ウィンドウがあれば開ける。
        cx.default_global::<ui::PanelControl>().media = Some(playing(false));
        set_media_apps(host, cx);
    });
    let cx = open(cx, &dir, "com.example.opener");
    click(cx, "app");
    assert_eq!(*apps.0.borrow(), [Some(2)]);
    assert_eq!(requests(cx), []);
    let _ = fs::remove_dir_all(&dir);
}

/// 再生中のメディアが変わると `nyaw.media.on_change` の関数を呼ぶ（読み込んだ直後にも1回）。再生に伴って位置が進むだけでは
/// 呼ばず、シークでは呼ぶ。ここから要求した操作は行わない。
#[gpui::test]
fn media_changes_are_told(cx: &mut TestAppContext) {
    let code = r#"
        local n = 0
        nyaw.page { title = "0", render = function() return nyaw.ui.text(tostring(n), { id = "n-" .. n }) end }
        nyaw.media.on_change(function()
            n += 1
            nyaw.media.next()
            nyaw.bar.visible(nyaw.media.current() ~= nil)
        end)
    "#;
    let dir = media_plugin("told", code);
    let cx = open(cx, &dir, "com.example.told");
    let set = |change: &dyn Fn(&mut kernel::subsystems::media::NowPlaying),
               cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let control = cx.default_global::<ui::PanelControl>();
            let mut m = (*control.media.clone().unwrap_or_else(|| playing(false))).clone();
            change(&mut m);
            control.media = Some(m.into());
        });
        cx.run_until_parked();
    };
    let shown = |cx: &mut VisualTestContext| cx.update(|_, cx| bar(cx).len());
    assert!(cx.debug_bounds("n-1").is_some(), "読み込んだ直後");
    assert_eq!(shown(cx), 0);
    set(&|_| {}, cx);
    assert!(cx.debug_bounds("n-2").is_some(), "再生が始まった");
    assert_eq!(shown(cx), 1);
    set(&|m| m.position += Duration::from_millis(500), cx);
    assert!(cx.debug_bounds("n-2").is_some(), "位置が少しずれただけ");
    set(&|m| m.position += Duration::from_secs(30), cx);
    assert!(cx.debug_bounds("n-3").is_some(), "シーク");
    set(&|m| m.title = "Next".into(), cx);
    assert!(cx.debug_bounds("n-4").is_some(), "次の曲");
    cx.update(|_, cx| cx.default_global::<ui::PanelControl>().media = None);
    cx.run_until_parked();
    assert!(cx.debug_bounds("n-5").is_some(), "再生が終わった");
    assert_eq!(shown(cx), 0);
    assert_eq!(requests(cx), []);
    let _ = fs::remove_dir_all(&dir);
}

/// 操作は、画面を描いたときの再生元に送る。描いた後に再生元が替わっていれば、見せていない再生元を操作しないよう、送らない。
#[gpui::test]
fn media_actions_go_to_the_shown_session(cx: &mut TestAppContext) {
    use kernel::subsystems::media::Command;
    let dir = media_plugin("shown", PLAYER);
    cx.update(|cx| {
        cx.default_global::<ui::PanelControl>().media = Some(playing(true));
        load_now(&dir, Source::Dev, cx);
        let drawn = render("com.example.shown", &dir, cx).unwrap();
        let origin = Origin {
            panel: 2,
            media: drawn.media,
        };
        let press = |cx: &mut App| {
            let calls = vec![
                media::Call::Command(Command::PlayPause),
                media::Call::OpenApp,
            ];
            media::dispatch(calls, Some(&origin), cx);
            std::mem::take(&mut cx.default_global::<ui::PanelControl>().requests)
        };
        let send = |command| kernel::Request::Media(Default::default(), command);
        assert_eq!(press(cx), [send(Command::PlayPause), send(Command::Raise)]);
        let mut other = (*playing(true)).clone();
        other.session = ("other".into(), 0);
        cx.default_global::<ui::PanelControl>().media = Some(other.into());
        assert_eq!(press(cx), []);
    });
    let _ = fs::remove_dir_all(&dir);
}

/// 手首の画面は、並べると決めたものだけが一覧に入り、大きさを決めたボタンと図形を描ける。横へ動かす部品は使えない。
#[gpui::test]
fn wrist_screens_are_listed_while_visible(cx: &mut TestAppContext) {
    const CODE: &str = r##"
        local ui, watch = nyaw.ui, nyaw.watch
        watch.screen({ id = "main", visible = false, render = function()
            return ui.layers({
                ui.arc({ to = 0.5, color = "#ffffff" }),
                ui.button({ id = "press", icon = "play", variant = "glass", size = 80, tooltip = "Play", on_press = function()
                    watch.visible("bad", true)
                end }),
            })
        end })
        watch.screen({ id = "bad", visible = false, render = function()
            return ui.progress({ id = "bar", value = 0.5 })
        end })
        nyaw.timer.after(1, function() watch.visible("main", true) end)
    "##;
    struct Screen(&'static str);
    impl Render for Screen {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            screen(self.0, 7, FACE_SIZE, cx).unwrap_or_else(|e| e.into_any_element())
        }
    }
    let heard = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = heard.clone();
    cx.update(|cx| {
        on_faces_changed(cx, move |_| count.set(count.get() + 1));
        load_source("com.example.wrist", CODE, cx);
        assert_eq!(list(cx)[0].error, None);
        assert!(screens(cx).is_empty());
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| screens(cx)), ["com.example.wrist/main"]);
    assert_eq!(heard.get(), 1, "並ぶものが変わったら知らせる");
    let (_, cx) = cx.add_window_view(|_, _| Screen("com.example.wrist/main"));
    cx.run_until_parked();
    let button = cx.debug_bounds("press").unwrap();
    assert_eq!(button.size, gpui::size(gpui::px(80.0), gpui::px(80.0)));
    click(cx, "press");
    let names = cx.update(|_, cx| screens(cx));
    assert_eq!(names, ["com.example.wrist/main", "com.example.wrist/bad"]);
    cx.update(|_, cx| {
        let error = screen("com.example.wrist/bad", 7, FACE_SIZE, cx).err();
        assert_eq!(
            error.as_deref(),
            Some("progress cannot be used in a watch screen")
        );
        assert!(screens(cx).is_empty(), "止まったら並べない");
    });
}

/// `media` の権限を宣言していなければ、`nyaw.media` は無い。
#[gpui::test]
fn the_media_api_needs_the_permission(cx: &mut TestAppContext) {
    let dir = plugin_dir(
        "no-media",
        "com.example.no-media",
        "assert(nyaw.media == nil)",
    );
    cx.update(|cx| {
        load_now(&dir, Source::Dev, cx);
        assert_eq!(list(cx)[0].error, None);
    });
    let _ = fs::remove_dir_all(&dir);
}

/// タイマーとエラーで終わったハンドラーが要求した操作は行わない。1回に要求できる操作数には上限がある。
#[gpui::test]
fn media_actions_need_a_handler_that_succeeds(cx: &mut TestAppContext) {
    let dir = media_plugin(
        "guarded",
        r#"
nyaw.media.next() -- 読み込みの中
local ui = nyaw.ui
nyaw.page { title = "Guarded", render = function()
    return ui.column {
        ui.button { id = "timer", label = "t", on_press = function()
            nyaw.timer.after(0.1, function() nyaw.media.next() end)
        end },
        ui.button { id = "many", label = "m", on_press = function()
            for i = 1, 9 do nyaw.media.play_pause() end
        end },
    }
end }
"#,
    );
    cx.update(|cx| cx.default_global::<ui::PanelControl>().media = Some(playing(true)));
    let cx = open(cx, &dir, "com.example.guarded");
    click(cx, "timer");
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(requests(cx), [], "読み込みとタイマーの操作は行わない");
    click(cx, "many");
    assert_eq!(
        requests(cx),
        [],
        "上限を超えたらエラーで、頼んだ分も行わない"
    );
    let error = cx.update(|_, cx| list(cx)[0].error.clone()).unwrap();
    assert!(error.contains("more than 8 nyaw.media actions"), "{error}");
    let _ = fs::remove_dir_all(&dir);
}

/// プレイヤーが受け付けない操作は送らず、シークは曲の長さに収める。
#[gpui::test]
fn media_actions_follow_the_player_controls(cx: &mut TestAppContext) {
    use kernel::subsystems::media::Command;
    let dir = media_plugin(
        "bounded",
        r#"
nyaw.page { title = "Bounded", render = function()
    return nyaw.ui.button { id = "go", label = "go", on_press = function()
        nyaw.media.previous()
        nyaw.media.seek(1e12)
        nyaw.media.next()
    end }
end }
"#,
    );
    cx.update(|cx| cx.default_global::<ui::PanelControl>().media = Some(playing(true)));
    let cx = open(cx, &dir, "com.example.bounded");
    click(cx, "go");
    assert_eq!(
        requests(cx),
        [
            kernel::Request::Media(Default::default(), Command::Seek(Duration::from_secs(200))),
            kernel::Request::Media(Default::default(), Command::Next),
        ],
        "previous は受け付けない"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// 同梱プラグインは許可を求めずに動き、その ID はユーザーのプラグインに使わせない。リロードを要求すると、埋め込んだ
/// ファイルからリロードする。
#[gpui::test]
fn bundled_plugins_run_and_keep_their_id(cx: &mut TestAppContext) {
    let dir = plugin_dir(
        "impostor",
        BUNDLED_SAMPLE,
        "nyaw.page { title = 'x', render = function() return nyaw.ui.text('x') end }",
    );
    cx.update(|cx| {
        load_bundled(cx);
        // 同梱のプラグインは、どれも止まらずに動き、ページを持つ。
        let all = list(cx);
        assert!(all.iter().any(|p| p.key == BUNDLED_SAMPLE));
        for bundled in &all {
            assert_eq!(bundled.source, Source::Bundled);
            assert_eq!(
                (bundled.error.clone(), bundled.disabled),
                (None, false),
                "{}",
                bundled.key
            );
            assert!(bundled.page.is_some(), "{}", bundled.key);
        }
        load_now(&dir, Source::Dev, cx);
        let impostor = list(cx)
            .into_iter()
            .find(|p| p.source == Source::Dev)
            .unwrap();
        assert!(
            impostor
                .error
                .as_ref()
                .is_some_and(|e| e.contains("reserved")),
            "{impostor:?}"
        );
        let bundled = |cx: &App| {
            let p = cx
                .global::<Plugins>()
                .list
                .iter()
                .find(|p| p.key() == BUNDLED_SAMPLE);
            p.map(|p| (p.generation, p.error.clone())).unwrap()
        };
        let before = bundled(cx).0;
        reload(BUNDLED_SAMPLE, cx);
        reload_bundled(cx);
        let (after, error) = bundled(cx);
        assert_ne!(after, before);
        assert_eq!(error, None);
    });
    let _ = fs::remove_dir_all(&dir);
}

/// 再生中の画面（`extras/now-playing`）は、ページ全体に広げる背景の画像をページ（`card_panel`）の角に合わせて丸める。丸めないと、
/// 画像の四角い角がパネルの角丸からはみ出す。
#[gpui::test]
fn the_now_playing_backdrop_follows_the_page_corners(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.default_global::<ui::PanelControl>().media = Some(playing(true));
        let dir = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../plugins/extras/now-playing"
        ));
        load_now(dir, Source::Bundled, cx);
        let node = render(NOW_PLAYING, dir, cx).unwrap().node;
        let Node::Layers { children, .. } = node else {
            panic!("{node:?}")
        };
        assert!(
            matches!(
                children[0],
                Node::Image {
                    src: tree::ImageSource::Backdrop,
                    size: None,
                    rounded: true,
                    ..
                }
            ),
            "{:?}",
            children[0]
        );
    });
}

/// パッケージのまま置いたプラグインも、フォルダーと同じく一覧に出て、有効にするまで動かさない。有効にすると展開せずに
/// 動き、削除するとパッケージのファイルを消す。
#[gpui::test]
fn a_package_runs_without_unpacking(cx: &mut TestAppContext) {
    let root = std::env::temp_dir()
        .join(format!("nyaw-plugins-{}", std::process::id()))
        .join("packages");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let manifest = "id = \"com.example.packed\"\nname = \"Packed\"\nversion = \"1.0.0\"\napi = 1\n";
    let file = root.join("com.example.packed.nyawplugin");
    let bytes = package::tests::zip(&[
        ("packed/plugin.toml", manifest),
        ("packed/init.luau", COUNTER),
    ]);
    fs::write(&file, bytes).unwrap();
    let mut watch = Watch::default();
    let changes = scan(&[(root.clone(), Source::Installed)], Vec::new(), &mut watch);
    let target = || Target {
        key: "com.example.packed",
        dir: &file,
    };
    cx.update(|cx| {
        cx.set_global(Plugins {
            installed_root: Some(root.clone()),
            ..Plugins::default()
        });
        apply(changes, cx);
        assert!(list(cx)[0].disabled, "インストールしただけでは動かさない");
        enable(target(), &[], cx);
        load_now(&file, Source::Installed, cx);
        assert!(!list(cx)[0].disabled);
        assert_eq!(list(cx)[0].page.as_deref(), Some("Counter"));
        remove(target(), cx);
    });
    cx.run_until_parked();
    assert!(!file.exists(), "パッケージを消す");
    assert!(
        fs::read_dir(&root).unwrap().next().is_none(),
        "展開したものは無い"
    );
    let _ = fs::remove_dir_all(&root);
}

/// 拡張子がパッケージのものでも、フォルダーならフォルダーとして読む。
#[gpui::test]
fn a_folder_with_the_package_extension_is_a_folder(cx: &mut TestAppContext) {
    let dir = plugin_dir("folder.nyawplugin", "com.example.folder", COUNTER);
    cx.update(|cx| {
        load_now(&dir, Source::Dev, cx);
        assert_eq!(list(cx)[0].page.as_deref(), Some("Counter"));
    });
    assert!(exists(&dir));
}

const FACES: &str = r#"
nyaw.watch.face { id = "big", name = "Big", render = function(t)
    if t.awake < 1 then
        return nyaw.ui.text(string.format("%02d:%02d", t.hour, t.minute), { id = "aod", size = 96 })
    end
    return nyaw.ui.column {
        nyaw.ui.text(t.date, { id = "face-date" }),
        nyaw.ui.text(string.format("%02d:%02d:%02d", t.hour, t.minute, t.second), { id = "face-time", size = 96 }),
    }
end }
nyaw.watch.face { id = "broken", name = "Broken", render = function() error("bad face") end }
"#;

/// 文字盤をウィンドウに出す入れ物（`d` は一辺）。
struct FaceHost(&'static str, FaceTime, f32);

impl Render for FaceHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = design::Theme::current(cx);
        match face(self.0, &self.1, &theme, self.2, cx) {
            Ok(face) => face,
            Err(e) => gpui::div()
                .debug_selector(move || format!("error: {e}"))
                .into_any_element(),
        }
    }
}

fn at(awake: f32) -> FaceTime {
    use chrono::TimeZone;
    FaceTime {
        now: (chrono::Local.with_ymd_and_hms(2026, 12, 10, 10, 9, 36)).unwrap(),
        clock_hour: 10,
        period: None,
        date: "12/10".into(),
        date_short: "12/10".into(),
        awake,
        leaving: false,
        turns: [0.3, 0.16, 0.6],
    }
}

/// プラグインが登録した文字盤を一覧に出し、時刻と AOD の度合いを渡して描く。大きさは文字盤の大きさに合わせて縮める。
#[gpui::test]
fn plugin_watch_faces_draw_the_time(cx: &mut TestAppContext) {
    let dir = plugin_dir("faces", "com.example.faces", FACES);
    let (_, cx) = cx.add_window_view(|_, cx| {
        load_now(&dir, Source::Dev, cx);
        FaceHost("com.example.faces/big", at(1.0), FACE_SIZE / 2.0)
    });
    cx.run_until_parked();
    let names = cx.update(|_, cx| faces(cx));
    assert_eq!(
        names,
        [
            FaceInfo {
                name: "com.example.faces/big".into(),
                title: "Big".into(),
                kind: None,
                bundled: false,
            },
            FaceInfo {
                name: "com.example.faces/broken".into(),
                title: "Broken".into(),
                kind: None,
                bundled: false,
            },
        ]
    );
    assert!(cx.debug_bounds("face-date").is_some());
    assert!(cx.debug_bounds("face-time").is_some());
    // AOD では、プラグインが AOD の見た目を描く。
    cx.update(|window, cx| {
        let host = window.root::<FaceHost>().flatten().unwrap();
        host.update(cx, |h, cx| {
            h.1 = at(0.0);
            cx.notify();
        });
    });
    cx.run_until_parked();
    let aod = cx.debug_bounds("aod").unwrap();
    // 96px の文字を、半分の大きさの文字盤では半分の大きさで描く。
    assert!(aod.size.height < gpui::px(96.0), "{aod:?}");
}

/// 同梱の文字盤のプラグイン（`BUNDLED` はテスト用のものに替わるので、ディレクトリーから読む）。
fn load_watch_faces(cx: &mut App) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/extras/watch");
    load_now(Path::new(dir), Source::Bundled, cx);
    assert_eq!(list(cx)[0].error, None);
    assert_eq!(faces(cx).len(), 10);
}

/// 同梱の文字盤 `id` を `at` で描いた図形。
fn drawings(id: &str, at: &FaceTime, cx: &mut App) -> Vec<tree::Drawing> {
    let call = |vm: &Vm, _, lang| vm.render_face(id, at, lang);
    let node = run(
        preferences::WATCH_FACES,
        None,
        cx,
        "missing",
        Node::parse_face,
        call,
    );
    let node = node.unwrap_or_else(|e| panic!("{id}: {e}")).node;
    let Node::Layers { children, .. } = node else {
        panic!("{id}: not layers");
    };
    let shapes = children.into_iter().map(|c| match c {
        Node::Shape(d) => d,
        other => panic!("{id}: {other:?}"),
    });
    shapes.collect()
}

/// `hour` 時 `minute` 分 `second` 秒に、`awake` まで移った時点。
fn moment([hour, minute, second]: [u32; 3], awake: f32) -> FaceTime {
    use chrono::TimeZone;
    let day = chrono::Local.with_ymd_and_hms(2026, 12, 10, hour, minute, second);
    FaceTime {
        now: day.unwrap(),
        clock_hour: hour,
        ..at(awake)
    }
}

/// 同梱の文字盤はどの時刻のどの段階でも描け、AOD にはアクセントカラーを出さない。種類があり、名前はどの言語にもある。
#[gpui::test]
fn the_bundled_faces_draw_at_any_time(cx: &mut TestAppContext) {
    cx.update(|cx| {
        load_watch_faces(cx);
        let accent = 0x12_34_56_ff;
        let theme = design::Theme {
            accent_solid: accent,
            ..design::Theme::DARK
        };
        for face in faces(cx) {
            assert!(face.kind.is_some() && face.bundled, "{face:?}");
            let (_, id) = face.name.split_once('/').unwrap();
            for time in [[0, 0, 0], [5, 20, 1], [12, 34, 56], [23, 59, 59]] {
                for awake in [0.0, 0.2, 0.5, 0.8, 1.0] {
                    for leaving in [false, true] {
                        let at = FaceTime {
                            leaving,
                            ..moment(time, awake)
                        };
                        let shapes = drawings(id, &at, cx);
                        let seen = shapes.iter().filter(|d| d.opacity > 0.0);
                        let tinted = seen.filter(|d| d.ink.of(&theme) == accent).count();
                        assert!(awake > 0.0 || tinted == 0, "{id}: accent in the AOD");
                    }
                }
            }
        }
        let vm = cx.global::<Plugins>().list[0].vm.as_ref().unwrap();
        for lang in i18n::Lang::ALL {
            let named = vm.faces(lang.code()).into_iter();
            let missing = named.filter(|f| f.name == f.id && f.id != "2024");
            assert_eq!(missing.count(), 0, "{}", lang.code());
        }
    });
}

/// スカイは1日のどの時刻でも、最も下にある秒の下端の空が、白い大きな文字を読める暗さ（コントラスト比3以上）で、日付が変わっても
/// 色が飛ばない。
#[gpui::test]
fn the_sky_keeps_white_digits_readable_all_day(cx: &mut TestAppContext) {
    let sky = |hour, minute, cx: &mut App| {
        let shapes = drawings("sky", &moment([hour, minute, 0], 1.0), cx);
        let tree::Shape::Backdrop(colors) = shapes[0].shape else {
            panic!("{:?}", shapes[0]);
        };
        (
            colors.map(|c| c.of(&design::Theme::DARK) >> 8),
            shapes.len(),
        )
    };
    cx.update(|cx| {
        load_watch_faces(cx);
        for minute in 0..24 * 60 {
            let ([_, middle, bottom], _) = sky(minute / 60, minute % 60, cx);
            let ground = design::dial::mix(middle, bottom, 0.45 + 22.0 / FACE_SIZE);
            let linear = |shift: u32| {
                let c = (ground >> shift & 0xff) as f32 / 255.0;
                ((c + 0.055) / 1.055).powf(2.4)
            };
            let light = 0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0);
            let contrast = 1.05 / (light + 0.05);
            assert!(contrast >= 3.0, "{minute}: {contrast}");
        }
        let (midnight, night) = sky(0, 0, cx);
        let (before, _) = sky(23, 59, cx);
        for (a, b) in midnight.into_iter().zip(before) {
            let near = |shift: u32| (a >> shift & 0xff).abs_diff(b >> shift & 0xff) <= 1;
            assert!([16, 8, 0].into_iter().all(near), "{a:06x} {b:06x}");
        }
        assert_eq!((night, sky(12, 0, cx).1), (74, 4), "星は夜だけ");
    });
}

/// 縁まで届く図形は、文字盤の円からはみ出さない: テープの面と、ズームの数字（どの数字をどの場所に置いても、縁の近くまで届く）。
#[gpui::test]
fn shapes_that_reach_the_rim_stay_on_the_dial(cx: &mut TestAppContext) {
    cx.update(|cx| {
        load_watch_faces(cx);
        for awake in [0.1, 0.4, 0.7, 1.0] {
            for shape in drawings("tape", &moment([10, 9, 36], awake), cx) {
                let tree::Shape::Path(contours) = shape.shape else {
                    continue;
                };
                for (x, y) in contours.into_iter().flatten() {
                    assert!(x.hypot(y) <= 1.0 + 1e-5, "{x} {y}");
                }
            }
        }
        let reach = |awake, cx: &mut App| {
            let shapes = drawings("zoom", &moment([10, 9, 36], awake), cx);
            let far = shapes.into_iter().flat_map(|d| match d.shape {
                tree::Shape::Digit { at, height, .. } => {
                    (0..10).map(move |n| design::dial::digit_reach(n, at, height))
                }
                other => panic!("{other:?}"),
            });
            far.fold(0.0, f32::max)
        };
        assert!(reach(0.0, cx) < 0.75);
        let awake = reach(1.0, cx);
        assert!((0.95..0.98).contains(&awake), "{awake}");
    });
}

/// アンティークの針の要素は同じ向きに回り（重なりが抜けない）、時針のリングと分針のひし形の穴だけ逆に回る。
#[gpui::test]
fn only_the_holes_of_the_antique_hands_wind_backwards(cx: &mut TestAppContext) {
    // 符号付き面積（右と下が正の座標では、時計回りが正）。
    let area = |c: &Vec<(f32, f32)>| {
        let next = c.iter().cycle().skip(1);
        let cross = c.iter().zip(next).map(|(a, b)| a.0 * b.1 - b.0 * a.1);
        cross.sum::<f32>()
    };
    cx.update(|cx| {
        load_watch_faces(cx);
        let shapes = drawings("antique", &moment([3, 40, 0], 0.0), cx);
        let hands = shapes.iter().filter_map(|d| match &d.shape {
            tree::Shape::Path(contours) => Some(contours.iter().map(|c| area(c) > 0.0)),
            _ => None,
        });
        let hands: Vec<Vec<bool>> = hands.map(Iterator::collect).collect();
        assert_eq!(hands, [vec![true, false, true, true], vec![true, false]]);
    });
}

/// 描けない文字盤は理由を返してプラグインを止める（止めたプラグインの文字盤は一覧から外す）。無い文字盤も理由を返す。
#[gpui::test]
fn a_failing_watch_face_stops_the_plugin(cx: &mut TestAppContext) {
    let dir = plugin_dir("broken-face", "com.example.broken-face", FACES);
    let (_, cx) = cx.add_window_view(|_, cx| {
        load_now(&dir, Source::Dev, cx);
        FaceHost("com.example.broken-face/missing", at(1.0), FACE_SIZE)
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("error: no watch face \"com.example.broken-face/missing\"")
            .is_some()
    );
    assert_eq!(
        cx.update(|_, cx| faces(cx).len()),
        2,
        "無い文字盤ではプラグインを止めない"
    );
    let error = cx.update(|_, cx| {
        let theme = design::Theme::current(cx);
        face(
            "com.example.broken-face/broken",
            &at(1.0),
            &theme,
            FACE_SIZE,
            cx,
        )
        .err()
    });
    assert!(error.unwrap().contains("bad face"));
    assert_eq!(cx.update(|_, cx| faces(cx)), []);
    assert!(cx.update(|_, cx| list(cx)[0].error.clone()).is_some());
}

/// 文字盤の ID は英小文字、数字、ハイフンだけで、同じ ID は2回登録できない（どちらも読み込みのエラー）。
#[gpui::test]
fn bad_watch_face_ids_fail_the_load(cx: &mut TestAppContext) {
    for (name, code) in [
        (
            "face-upper",
            r#"nyaw.watch.face { id = "Big", name = "x", render = function() end }"#,
        ),
        (
            "face-slash",
            r#"nyaw.watch.face { id = "a/b", name = "x", render = function() end }"#,
        ),
        (
            "face-twice",
            r#"for _ = 1, 2 do nyaw.watch.face { id = "a", name = "x", render = function() end } end"#,
        ),
    ] {
        let dir = plugin_dir(name, &format!("com.example.{name}"), code);
        cx.update(|cx| load_now(&dir, Source::Dev, cx));
        let error = cx.update(|cx| list(cx).into_iter().find(|p| p.dir == dir).unwrap().error);
        assert!(error.is_some_and(|e| e.contains("watch face")), "{name}");
    }
}

/// ページの無いプラグインのページを開いても（リロードしてページを外したときなど）、理由を出すだけで、プラグインは停止しない
/// （文字盤は動き続ける）。
#[gpui::test]
fn a_page_without_a_page_does_not_stop_the_plugin(cx: &mut TestAppContext) {
    let dir = plugin_dir("face-only", "com.example.face-only", FACES);
    let cx = open(cx, &dir, "com.example.face-only");
    assert!(cx.debug_bounds("plugin-error").is_some());
    assert_eq!(cx.update(|_, cx| list(cx)[0].error.clone()), None);
    assert_eq!(cx.update(|_, cx| faces(cx).len()), 2);
}

/// 文字盤には、操作を受け付ける部品と進み具合のバーを置けない（置けばプラグインを止める）。
#[gpui::test]
fn watch_faces_cannot_hold_controls(cx: &mut TestAppContext) {
    let code = r#"nyaw.watch.face { id = "slider", name = "Slider", render = function()
        return nyaw.ui.column { nyaw.ui.slider { id = "s", value = 0.5 } }
    end }"#;
    let dir = plugin_dir("face-slider", "com.example.face-slider", code);
    let error = cx.update(|cx| {
        load_now(&dir, Source::Dev, cx);
        let theme = design::Theme::current(cx);
        face(
            "com.example.face-slider/slider",
            &at(1.0),
            &theme,
            FACE_SIZE,
            cx,
        )
        .err()
    });
    assert!(
        error
            .unwrap()
            .contains("slider cannot be used in a watch face")
    );
    assert_eq!(cx.update(|cx| faces(cx)), []);
}

/// 文字盤の一覧が変わったら（プラグインが停止したときも）、登録されたコールバックを呼ぶ。変わらなければ呼ばない。
#[gpui::test]
fn face_listeners_hear_when_the_faces_change(cx: &mut TestAppContext) {
    let dir = plugin_dir("face-listen", "com.example.face-listen", FACES);
    let heard = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = heard.clone();
    cx.update(|cx| {
        on_faces_changed(cx, move |_| count.set(count.get() + 1));
        load_now(&dir, Source::Dev, cx);
        notify("com.example.face-listen", cx);
    });
    assert_eq!(heard.get(), 1, "文字盤が増えた");
    cx.update(|cx| notify("com.example.face-listen", cx));
    assert_eq!(heard.get(), 1, "変わっていなければ呼ばない");
    cx.update(|cx| {
        let theme = design::Theme::current(cx);
        let _ = face(
            "com.example.face-listen/broken",
            &at(1.0),
            &theme,
            FACE_SIZE,
            cx,
        );
    });
    assert_eq!(heard.get(), 2, "止まって文字盤が消えた");
}

/// 文字盤の名前は1〜256バイト（読み込みのエラー）。
#[gpui::test]
fn watch_face_names_are_bounded(cx: &mut TestAppContext) {
    let code = format!(
        r#"nyaw.watch.face {{ id = "a", name = "{}", render = function() end }}"#,
        "x".repeat(257)
    );
    let dir = plugin_dir("face-name", "com.example.face-name", &code);
    cx.update(|cx| load_now(&dir, Source::Dev, cx));
    let error = cx.update(|cx| list(cx).into_iter().find(|p| p.dir == dir).unwrap().error);
    assert!(error.is_some_and(|e| e.contains("watch face name")));
}

/// 文字盤は読み込み（`init.luau`）の間だけ登録できる（後から増やすと、選ぶ画面と腕時計が知らないままになるため）。
#[gpui::test]
fn watch_faces_are_registered_only_while_loading(cx: &mut TestAppContext) {
    let code = r#"nyaw.page { title = "Late", render = function()
        nyaw.watch.face { id = "late", name = "Late", render = function() end }
        return nyaw.ui.text("x")
    end }"#;
    let dir = plugin_dir("face-late", "com.example.face-late", code);
    let cx = open(cx, &dir, "com.example.face-late");
    let error = cx.update(|_, cx| list(cx)[0].error.clone());
    assert!(error.is_some_and(|e| e.contains("only be registered while init.luau runs")));
    assert_eq!(cx.update(|_, cx| faces(cx)), []);
}

/// 読み込みを始める前に文字盤の変化の監視を登録しても、読み込みは始まる（[`start`] は [`Plugins`] があれば何もしない）。
#[gpui::test]
fn listening_before_start_does_not_block_loading(cx: &mut TestAppContext) {
    cx.update(|cx| {
        on_faces_changed(cx, |_| {});
        assert!(!cx.has_global::<Plugins>());
    });
}

/// 埋め込みプラグインを先に読み込んでも、設定のテーマの変化を監視する（どの入口でも1回だけ登録する）。
#[gpui::test]
fn the_theme_is_followed_whichever_loads_first(cx: &mut TestAppContext) {
    let dir = plugin_dir("themed-first", "com.example.themed-first", "");
    fs::create_dir_all(dir.join("themes")).unwrap();
    fs::write(
        dir.join("themes/ocean.toml"),
        "name = \"Ocean\"\nmode = \"dark\"\n[colors]\nbackground = \"#0a1420\"\n",
    )
    .unwrap();
    cx.update(|cx| {
        load_bundled(cx);
        load_now(&dir, Source::Dev, cx);
        let choice = preferences::ThemeChoice::plugin("com.example.themed-first/ocean").unwrap();
        cx.default_global::<preferences::State>().current.theme = choice;
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| design::Theme::current(cx).background),
        0x0a1420ff
    );
}

/// プラグインのテーマを設定で選ぶと、今のテーマになる。組み込みに戻すと、組み込みの色に戻る。テーマはプラグインの
/// コードが止まっても残り、無効にしたプラグインのものは出さない。
#[gpui::test]
fn a_chosen_plugin_theme_becomes_the_current_theme(cx: &mut TestAppContext) {
    let dir = plugin_dir(
        "themed",
        "com.example.themed",
        "nyaw.page { title = \"x\", render = function() error(\"boom\") end }",
    );
    fs::create_dir_all(dir.join("themes")).unwrap();
    fs::write(
        dir.join("themes/ocean.toml"),
        "name = \"Ocean\"\nmode = \"dark\"\n[colors]\nbackground = \"#0a1420\"\n",
    )
    .unwrap();
    let choose = |choice, cx: &mut TestAppContext| {
        cx.update(|cx| {
            cx.default_global::<preferences::State>().current.theme = choice;
            notify("com.example.themed", cx);
            design::Theme::current(cx).background
        })
    };
    cx.update(|cx| load_now(&dir, Source::Dev, cx));
    let names: Vec<_> = cx.update(|cx| {
        (themes(cx).into_iter())
            .map(|t| (t.name, t.title, t.plugin))
            .collect()
    });
    // どのプラグインのテーマかを選ぶ画面に出せるよう、プラグインの名前も持つ。
    let want = (
        "com.example.themed/ocean".into(),
        "Ocean".into(),
        "Test".into(),
    );
    assert_eq!(names, [want]);
    let ocean = preferences::ThemeChoice::plugin("com.example.themed/ocean").unwrap();
    assert_eq!(choose(ocean, cx), 0x0a1420ff);
    assert_eq!(
        choose(preferences::ThemeChoice::Midnight, cx),
        design::Theme::MIDNIGHT.background
    );
    // ページの描画のエラーでコードが止まっても、テーマは残る。
    cx.update(|cx| {
        let _ = render("com.example.themed", &dir, cx);
        assert!(list(cx)[0].error.is_some());
    });
    assert_eq!(choose(ocean, cx), 0x0a1420ff);
}

/// ユーザーがプラグインを無効にしたら、そのプラグインの色のテーマを選んでいたときだけ組み込みテーマに戻す。
#[gpui::test]
fn disabling_a_plugin_returns_its_theme_to_a_built_in_one(cx: &mut TestAppContext) {
    let key = "com.example.theme-off";
    let dir = plugin_dir("theme-off", key, "");
    fs::create_dir_all(dir.join("themes")).unwrap();
    fs::write(
        dir.join("themes/ocean.toml"),
        "name = \"Ocean\"\nmode = \"light\"\n[colors]\nbackground = \"#0a1420\"\n",
    )
    .unwrap();
    let target = || Target { key, dir: &dir };
    let choose = |name: &str, cx: &mut App| {
        let state = cx.default_global::<preferences::State>();
        state.current.theme = preferences::ThemeChoice::plugin(name).unwrap();
        state.changes.clear();
    };
    let changes = |cx: &mut App| cx.default_global::<preferences::State>().changes.clone();
    cx.update(|cx| {
        load_now(&dir, Source::Installed, cx);
        enable(target(), &[], cx);
        load_now(&dir, Source::Installed, cx);
        // ほかのプラグインのテーマ（ID が前に重なるものも）を選んでいたら、そのままにする。
        choose("com.example.theme-off-2/ocean", cx);
        disable(target(), cx);
        assert_eq!(changes(cx), []);
        enable(target(), &[], cx);
        load_now(&dir, Source::Installed, cx);
        choose("com.example.theme-off/ocean", cx);
        // 明るいテーマだったので、ライトに戻す。
        sync_theme(cx);
        disable(target(), cx);
        let light = preferences::ThemeChoice::Light;
        assert_eq!(changes(cx), [preferences::Preference::Theme(light)]);
    });
    let _ = fs::remove_dir_all(&dir);
}

/// プラグインのフォントを設定で選ぶと画面の本文フォントになる（無い文字は組み込みフォントで描画する）。組み込みに戻すと戻る。
#[gpui::test]
fn a_chosen_plugin_font_becomes_the_ui_font(cx: &mut TestAppContext) {
    let dir = plugin_dir("fonted", "com.example.fonted", "");
    fs::create_dir_all(dir.join("fonts/mono")).unwrap();
    let mono = include_bytes!("../../design/fonts/0xProto-Regular.ttf");
    fs::write(dir.join("fonts/mono/Regular.ttf"), mono).unwrap();
    let choose = |choice, cx: &mut TestAppContext| {
        cx.update(|cx| {
            cx.default_global::<preferences::State>()
                .current
                .plugin_font = choice;
            notify("com.example.fonted", cx);
            design::font::font()
        })
    };
    cx.update(|cx| load_now(&dir, Source::Dev, cx));
    let listed: Vec<_> =
        cx.update(|cx| fonts(cx).into_iter().map(|f| (f.name, f.family)).collect());
    assert_eq!(
        listed,
        [("com.example.fonted/mono".into(), "0xProto".into())]
    );
    let chosen = choose(
        preferences::FontChoice::plugin("com.example.fonted/mono").unwrap(),
        cx,
    );
    // 登録時は、名前表のフォント名をプラグインとフォントと内容で決まる名前に書き換える。
    assert!(chosen.family.starts_with("nyaw-"), "{}", chosen.family);
    assert!(chosen.fallbacks.is_some(), "無い文字は組み込みの書体で描く");
    let standard = choose(preferences::FontChoice::Standard, cx);
    assert_eq!(standard.family.as_ref(), design::font::FAMILY);
}

/// 同梱の打鍵音（`extras/key-sound`）を設定で選ぶとキーボードの音が替わる。プラグインを止めるか標準に戻すと、標準の音に戻る。
#[gpui::test]
fn a_chosen_key_sound_reaches_the_keyboard(cx: &mut TestAppContext) {
    use preferences::KeySoundChoice;
    use ui::keyboard::KeySounds;
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../plugins/extras/key-sound"
    );
    let id = "net.chanfoo.nyaw.extras.key-sound";
    let name = format!("{id}/membrane");
    let choose = |choice, cx: &mut App| {
        let state = cx.default_global::<preferences::State>();
        state.current.key_sound_kind = choice;
        sync_looks(cx);
        cx.global::<KeySounds>().clone()
    };
    cx.update(|cx| {
        load_now(Path::new(dir), Source::Bundled, cx);
        assert_eq!(list(cx)[0].error, None);
        for (lang, title) in [("ja", "メンブレン"), ("en", "Membrane")] {
            i18n::set_current(cx, i18n::Lang::from_code(lang).unwrap());
            let title = title.to_string();
            let name = name.clone();
            assert_eq!(key_sounds(cx), [KeySoundInfo { name, title }]);
        }
        let membrane = KeySoundChoice::plugin(&name).unwrap();
        let tap = include_bytes!("../../../plugins/extras/key-sound/key_sounds/membrane/tap.wav");
        let tap = kernel::audio::Sound::Shared(tap.as_slice().into());
        assert_eq!(choose(membrane, cx).tap, tap);
        assert_eq!(choose(KeySoundChoice::Standard, cx), KeySounds::default());
        assert_eq!(choose(membrane, cx).tap, tap);
        set_bundled(id, false, cx);
        assert_eq!(*cx.global::<KeySounds>(), KeySounds::default());
    });
}

/// 1回だけ `reply` を返すループバックの HTTP サーバー（オリジンと、受け取った要求の先頭）。
fn http_server(reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap();
        stream.write_all(reply.as_bytes()).unwrap();
        String::from_utf8_lossy(&buf[..n]).into_owned()
    });
    (origin, handle)
}

/// 宣言したつなぐ先へ HTTP の要求を送り、応答を渡して関数を呼ぶ。宣言していない先へは送らない（呼んだところでエラー）。
#[gpui::test]
fn http_requests_go_only_to_declared_origins(cx: &mut TestAppContext) {
    let (origin, server) = http_server("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi");
    let code = format!(
        r#"
local got = "none"
nyaw.page {{ title = "Net", render = function()
    return nyaw.ui.column {{
        nyaw.ui.text(got, {{ id = "got-" .. got }}),
        nyaw.ui.button {{ id = "fetch", label = "Fetch", on_press = function()
            nyaw.http.request({{ url = "{origin}/hello", headers = {{ ["X-Test"] = "1" }} }}, function(r)
                got = tostring(r.status) .. "-" .. r.body
            end)
        end }},
        nyaw.ui.button {{ id = "elsewhere", label = "Elsewhere", on_press = function()
            nyaw.http.request({{ url = "http://127.0.0.1:9/" }}, function() end)
        end }},
    }}
end }}
"#
    );
    let dir = plugin_dir("net", "com.example.net", &code);
    let manifest = format!(
        "id = \"com.example.net\"\nname = \"Test\"\nversion = \"1.0.0\"\napi = 1\nconnect = [\"{origin}\"]\n"
    );
    fs::write(dir.join("plugin.toml"), manifest).unwrap();
    let cx = open(cx, &dir, "com.example.net");
    assert!(cx.debug_bounds("got-none").is_some());
    click(cx, "fetch");
    let seen = server.join().unwrap();
    assert!(seen.starts_with("GET /hello HTTP/1.1"), "{seen}");
    for _ in 0..50 {
        cx.run_until_parked();
        if cx.debug_bounds("got-200-hi").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        cx.debug_bounds("got-200-hi").is_some(),
        "応答を渡して関数を呼ぶ"
    );
    click(cx, "elsewhere");
    let error = cx.update(|_, cx| list(cx)[0].error.clone());
    assert!(
        error.is_some_and(|e| e.contains("connect")),
        "宣言していない先は呼んだところでエラー"
    );
}

/// つなぐ先を宣言していないプラグインには、`nyaw.http` が無い。
#[gpui::test]
fn plugins_without_origins_have_no_http(cx: &mut TestAppContext) {
    let dir = plugin_dir("no-net", "com.example.no-net", "assert(nyaw.http == nil)");
    cx.update(|cx| load_now(&dir, Source::Dev, cx));
    assert_eq!(cx.update(|cx| list(cx)[0].error.clone()), None);
}

/// ループバックの WebSocket のサーバー: 受け取った文に `echo: ` を付けて返す（オリジン）。
fn ws_server() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("ws://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        while let Ok(message) = socket.read() {
            if let tungstenite::Message::Text(t) = message {
                let reply = tungstenite::Message::text(format!("echo: {t}"));
                if socket.send(reply).is_err() {
                    break;
                }
            }
        }
    });
    origin
}

/// 宣言したつなぐ先へ WebSocket を開き、つながったら送り、受け取った文で関数を呼ぶ。閉じると閉じた知らせを渡す。
#[gpui::test]
fn websockets_open_send_receive_and_close(cx: &mut TestAppContext) {
    let origin = ws_server();
    let code = format!(
        r#"
local got = "none"
local socket = nil
nyaw.page {{ title = "Ws", render = function()
    return nyaw.ui.column {{
        nyaw.ui.text(got, {{ id = "ws-" .. got }}),
        nyaw.ui.button {{ id = "open", label = "Open", on_press = function()
            socket = nyaw.ws.connect("{origin}", {{
                on_open = function() nyaw.ws.send(socket, "hi") end,
                on_message = function(text) got = text:gsub("[^%w]", "_"); nyaw.ws.close(socket) end,
                on_close = function() got = got .. "_closed" end,
            }})
        end }},
    }}
end }}
"#
    );
    let dir = plugin_dir("ws", "com.example.ws", &code);
    let manifest = format!(
        "id = \"com.example.ws\"\nname = \"Test\"\nversion = \"1.0.0\"\napi = 1\nconnect = [\"{origin}\"]\n"
    );
    fs::write(dir.join("plugin.toml"), manifest).unwrap();
    let cx = open(cx, &dir, "com.example.ws");
    click(cx, "open");
    for _ in 0..200 {
        cx.executor().advance_clock(Duration::from_millis(40));
        cx.run_until_parked();
        if cx.debug_bounds("ws-echo__hi_closed").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let error = cx.update(|_, cx| list(cx)[0].error.clone());
    assert!(cx.debug_bounds("ws-echo__hi_closed").is_some(), "{error:?}");
}

/// `[oscquery]` を書いたプラグインは、自分の OSCQuery のサーバーを開き、登録したアドレスの OSC を受け取る。宣言して
/// いないサービスへは送れない。読み込みの後には、アドレスを登録できない。
#[gpui::test]
fn oscquery_server_receives_registered_addresses(cx: &mut TestAppContext) {
    let code = r#"
local got = "none"
nyaw.osc.listen("/avatar/parameters/x", function(args)
    got = tostring(args[1]) .. "_" .. tostring(args[2])
end)
local empty = pcall(nyaw.osc.listen, "/a//b", function() end)
local refused = "no"
nyaw.page { title = "Osc", render = function()
    return nyaw.ui.column {
        nyaw.ui.text(got, { id = "got-" .. got }),
        nyaw.ui.text(refused, { id = "refused-" .. refused }),
        nyaw.ui.button { id = "try", label = "Try", on_press = function()
            local send = pcall(nyaw.osc.send, "other", "/x")
            local listen = pcall(nyaw.osc.listen, "/late", function() end)
            refused = if not send and not listen and not empty then "yes" else "no"
            nyaw.osc.send("nyaw-test-none-1", "/x", { 1 })
            local big = string.rep("a", 1024)
            local list = {}
            for i = 1, 16 do list[i] = big end
            local large = pcall(nyaw.osc.send, "nyaw-test-none-1", "/x", list)
            if large then refused = "no" end
            -- 8192 バイトちょうどのメッセージは送れる（アドレス 4、種類の並び 4、文字列 8184）。
            local exact = pcall(nyaw.osc.send, "nyaw-test-none-1", "/x", { string.rep("a", 8180) })
            if not exact then refused = "no" end
        end },
    }
end }
"#;
    // テストでは LAN に開かず、mDNS で見つけた実機へも送らない。
    net::oscquery::loopback_only();
    let dir = plugin_dir("osc", "com.example.osc", code);
    let manifest = "id = \"com.example.osc\"\nname = \"Test\"\nversion = \"1.0.0\"\napi = 1\n[oscquery]\nsend = [\"nyaw-test-none-*\"]\n";
    fs::write(dir.join("plugin.toml"), manifest).unwrap();
    let cx = open(cx, &dir, "com.example.osc");
    let port = cx.update(|_, cx| {
        let plugins = cx.global::<Plugins>();
        let (_, server) = plugins.osc_servers.values().next().expect("a server");
        let app = os::app().name;
        assert_eq!(server.name(), format!("{app} Test-{}", server.osc_port()));
        server.osc_port()
    });
    let packet = net::osc::encode(
        "/avatar/parameters/x",
        &[net::osc::Arg::Int(3), net::osc::Arg::Bool(true)],
    )
    .unwrap();
    let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    net::osc::send(addr, &[packet]).unwrap();
    for _ in 0..200 {
        cx.executor().advance_clock(Duration::from_millis(40));
        cx.run_until_parked();
        if cx.debug_bounds("got-3_true").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let error = cx.update(|_, cx| list(cx)[0].error.clone());
    assert!(cx.debug_bounds("got-3_true").is_some(), "{error:?}");
    click(cx, "try");
    cx.run_until_parked();
    assert!(cx.debug_bounds("refused-yes").is_some());
}

/// 入力欄: 押すと入力でき、打った文字で `on_change` を呼ぶ。伏せた欄は値を出さない。Enter で `on_submit` を呼ぶ。
/// `nyaw.storage` はリロードしても残り、`nyaw.bar.visible` でナビゲーションバーに出すかを決められる。
#[gpui::test]
fn inputs_storage_and_bar_visibility(cx: &mut TestAppContext) {
    let code = r#"
local name = nyaw.storage.get("name") or ""
local secret = ""
local sent = "none"
nyaw.page { title = "Form", render = function()
    return nyaw.ui.column {
        nyaw.ui.input { id = "name", value = name, placeholder = "Name", on_change = function(v)
            name = v
            nyaw.storage.set("name", v)
        end, on_submit = function(v) sent = v end },
        nyaw.ui.input { id = "secret", value = secret, secret = true, on_change = function(v) secret = v end },
        nyaw.ui.text(name, { id = "name-" .. name }),
        nyaw.ui.text(sent, { id = "sent-" .. sent }),
        nyaw.ui.text(secret, { id = "secret-" .. secret }),
        nyaw.ui.button { id = "hide", label = "Hide", on_press = function() nyaw.bar.visible(false) end },
        nyaw.ui.button { id = "show", label = "Show", on_press = function() nyaw.bar.visible(true) end },
        nyaw.ui.button { id = "forget", label = "Forget", on_press = function()
            nyaw.storage.set("name", nil)
            error("after forgetting")
        end },
    }
end }
"#;
    let dir = plugin_dir("form", "com.example.form", code);
    let cx = open(cx, &dir, "com.example.form");
    click(cx, "name");
    cx.simulate_input("ab");
    cx.simulate_keystrokes("backspace c enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("name-ac").is_some());
    assert!(cx.debug_bounds("sent-ac").is_some());
    click(cx, "secret");
    cx.simulate_input("pw");
    cx.run_until_parked();
    assert!(cx.debug_bounds("secret-pw").is_some());
    // リロードしても保存値を読める。
    cx.update(|_, cx| {
        let kept = &cx.global::<Plugins>().stored["com.example.form"];
        assert!(kept.writable);
        assert_eq!(kept.values.get("name").map(String::as_str), Some("ac"));
        load_now(&dir, Source::Dev, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("name-ac").is_some());
    // 呼んだ関数がエラーで止まっても、それまでに変えた値は残す。
    click(cx, "forget");
    cx.update(|_, cx| {
        let kept = &cx.global::<Plugins>().stored["com.example.form"];
        assert_eq!(kept.values.get("name"), None);
        assert!(list(cx)[0].error.is_some());
        load_now(&dir, Source::Dev, cx);
    });
    cx.run_until_parked();
    // 固定していなくても、プラグインが出すと決めればバーに出る。隠せば、固定していても出ない。
    assert!(cx.update(|_, cx| bar(cx).is_empty()));
    click(cx, "show");
    assert_eq!(cx.update(|_, cx| bar(cx).len()), 1);
    cx.update(|_, cx| pin("com.example.form", true, cx));
    click(cx, "hide");
    assert!(cx.update(|_, cx| bar(cx).is_empty()));
}

/// 残した値は、プラグインを動かす前に読み、`init.luau` から読める。読めないファイルは、変えても上書きしない。
#[gpui::test]
fn stored_values_are_read_before_init(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("nyaw-plugin-data-{}", std::process::id()));
    let _ = os::remove_tree(&data);
    os::replace_file(&data.join("com.example.kept.json"), r#"{"host":"custom"}"#).unwrap();
    os::replace_file(&data.join("com.example.broken.json"), "{").unwrap();
    let kept = plugin_dir(
        "kept",
        "com.example.kept",
        r#"
local host = nyaw.storage.get("host") or "none"
nyaw.page { title = "Kept", render = function()
    return nyaw.ui.column {
        nyaw.ui.text(host, { id = "host-" .. host }),
        nyaw.ui.button { id = "change", label = "Change", on_press = function()
            for i = 1, 5 do nyaw.storage.set("host", "new" .. i) end
        end },
    }
end }
"#,
    );
    let broken = plugin_dir(
        "broken",
        "com.example.broken",
        r#"nyaw.page { title = "B", render = function()
    return nyaw.ui.button { id = "set", label = "Set", on_press = function() nyaw.storage.set("k", "v") end }
end }"#,
    );
    cx.update(|cx| {
        cx.set_global(Plugins {
            data_dir: Some(data.clone()),
            ..Plugins::default()
        });
        load_now(&broken, Source::Dev, cx);
    });
    let cx = open(cx, &kept, "com.example.kept");
    assert!(cx.debug_bounds("host-custom").is_some());
    // 変えた値は、最後の値がファイルに書かれる。
    click(cx, "change");
    cx.run_until_parked();
    assert_eq!(
        os::read_text(&data.join("com.example.kept.json")).unwrap(),
        r#"{"host":"new5"}"#
    );
    // 読めなかったファイルは、変えても上書きしない。
    cx.update(|_, cx| {
        let stored = &cx.global::<Plugins>().stored;
        assert!(!stored["com.example.broken"].writable);
        assert!(stored["com.example.kept"].writable);
    });
    let _ = os::remove_tree(&data);
}

/// obs-websocket（v5）の代替サーバー: 認証を求め、名乗りの認証文字列を確認し、リクエストに答える。録画を切り替えたら
/// 状態の変化を通知する。受け取ったリクエストの種類を返す受け口に入れる。
fn fake_obs(password: &'static str) -> (u16, std::sync::mpsc::Receiver<String>) {
    use ::base64::Engine;
    use sha2::Digest;
    let b64 = |b: &[u8]| ::base64::engine::general_purpose::STANDARD.encode(b);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let send = |socket: &mut tungstenite::WebSocket<std::net::TcpStream>,
                    v: serde_json::Value| {
            socket
                .send(tungstenite::Message::text(v.to_string()))
                .unwrap();
        };
        send(
            &mut socket,
            serde_json::json!({ "op": 0, "d": { "rpcVersion": 1,
                "authentication": { "challenge": "chal", "salt": "salt" } } }),
        );
        let secret = b64(&sha2::Sha256::digest(format!("{password}salt")));
        let expected = b64(&sha2::Sha256::digest(format!("{secret}chal")));
        while let Ok(message) = socket.read() {
            let tungstenite::Message::Text(text) = message else {
                continue;
            };
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            let d = &v["d"];
            match v["op"].as_u64() {
                Some(1) => {
                    if d["authentication"] != expected {
                        let _ = socket.close(None);
                        break;
                    }
                    send(
                        &mut socket,
                        serde_json::json!({ "op": 2, "d": { "negotiatedRpcVersion": 1 } }),
                    );
                }
                Some(6) => {
                    let kind = d["requestType"].as_str().unwrap().to_string();
                    let (ok, data) = match kind.as_str() {
                        "GetRecordStatus" | "GetStreamStatus" => {
                            (true, serde_json::json!({ "outputActive": false }))
                        }
                        "GetSceneList" => (
                            true,
                            serde_json::json!({ "currentProgramSceneName": "Main",
                                "scenes": [{ "sceneName": "Break", "sceneIndex": 0 },
                                           { "sceneName": "Main", "sceneIndex": 1 }] }),
                        ),
                        // 1回の呼び出しで送れる数（16）より多い入力。
                        "GetInputList" => {
                            let inputs: Vec<_> = (1..=20)
                                .map(|i| serde_json::json!({ "inputName": format!("In{i}") }))
                                .collect();
                            (true, serde_json::json!({ "inputs": inputs }))
                        }
                        "GetInputMute" => (true, serde_json::json!({ "inputMuted": false })),
                        "StartRecord" | "SetCurrentProgramScene" | "SetInputMute" => {
                            (true, serde_json::Value::Null)
                        }
                        // リプレイバッファーは有効にしていない。
                        _ => (false, serde_json::Value::Null),
                    };
                    send(
                        &mut socket,
                        serde_json::json!({ "op": 7, "d": { "requestType": kind, "requestId": d["requestId"],
                            "requestStatus": { "result": ok, "code": if ok { 100 } else { 604 } },
                            "responseData": data } }),
                    );
                    if kind == "StartRecord" {
                        send(
                            &mut socket,
                            serde_json::json!({ "op": 5, "d": { "eventType": "RecordStateChanged",
                                "eventData": { "outputActive": true } } }),
                        );
                    }
                    let _ = tx.send(kind);
                }
                _ => {}
            }
        }
    });
    (port, rx)
}

/// 例の OBS のコントローラーは、残した接続先へつなぎ、認証してから状態を読み、つながっている間だけバーに出る。
/// シーンは OBS の画面と同じく上から並べ、録画ボタンで録画開始を要求する。
#[gpui::test]
fn the_obs_controller_connects_and_controls(cx: &mut TestAppContext) {
    let (port, requests) = fake_obs("secret");
    let id = "net.chanfoo.nyaw.example.obs";
    // 例のファイルをコピーし、接続先を代替サーバーにする（例は、この PC の4455だけを書いている）。
    let example = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../plugins/examples/obs"
    ));
    let code = fs::read_to_string(example.join("init.luau")).unwrap();
    let dir = plugin_dir("obs", id, &code);
    let manifest = format!(
        "id = \"{id}\"\nname = \"OBS\"\nversion = \"1.0.0\"\napi = 1\nconnect = [\"ws://127.0.0.1:{port}\"]\n"
    );
    fs::write(dir.join("plugin.toml"), manifest).unwrap();
    fs::create_dir_all(dir.join("locales")).unwrap();
    for lang in ["en", "ja"] {
        let file = format!("locales/{lang}.toml");
        fs::copy(example.join(&file), dir.join(&file)).unwrap();
    }
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let values = storage::Values::from([
            ("host".to_string(), "127.0.0.1".to_string()),
            ("port".to_string(), port.to_string()),
            ("password".to_string(), "secret".to_string()),
            ("auto".to_string(), "1".to_string()),
        ]);
        let mut plugins = Plugins::default();
        let kept = Stored {
            values,
            writable: true,
        };
        plugins.stored.insert(id.to_string(), kept);
        cx.set_global(plugins);
        load_now(&dir, Source::Dev, cx);
        Host(
            page_spec(1, id.to_string(), dir.clone(), "OBS".into(), |_, _| {}).build(2, window, cx),
        )
    });
    let wait = |cx: &mut VisualTestContext, selector: &'static str| {
        for _ in 0..300 {
            cx.executor().advance_clock(Duration::from_millis(40));
            cx.run_until_parked();
            if cx.debug_bounds(selector).is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    let error = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            list(cx)
                .iter()
                .find(|p| p.key == id)
                .and_then(|p| p.error.clone())
        })
    };
    assert!(wait(cx, "scene-2"), "{:?}", error(cx));
    assert!(wait(cx, "mute-20"), "{:?}", error(cx));
    assert!(cx.update(|_, cx| bar(cx).iter().any(|p| p.key == id)));
    click(cx, "record");
    let mut seen = Vec::new();
    while let Ok(kind) = requests.recv_timeout(Duration::from_secs(5)) {
        seen.push(kind.clone());
        if kind == "StartRecord" {
            break;
        }
    }
    assert!(seen.contains(&"StartRecord".to_string()), "{seen:?}");
    assert!(seen.contains(&"GetSceneList".to_string()), "{seen:?}");
}

/// 例の VRChat のチャットボックスは、読み込めて、送信先が見つからない間はそれを出して描画できる（mDNS では探さない）。
#[gpui::test]
fn the_vrchat_chatbox_example_loads(cx: &mut TestAppContext) {
    net::oscquery::loopback_only();
    let dir = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../plugins/tests/vrchat-chatbox"
    ));
    let cx = open(cx, &dir, "net.chanfoo.nyaw.test.vrchat-chatbox");
    let summary = cx.update(|_, cx| {
        list(cx)
            .into_iter()
            .find(|p| p.key == "net.chanfoo.nyaw.test.vrchat-chatbox")
    });
    let summary = summary.expect("loaded");
    assert_eq!(summary.error, None);
    assert!(summary.permissions.contains(&"oscquery".to_string()));
    assert!(cx.debug_bounds("message").is_some());
    assert!(cx.debug_bounds("send").is_some());
}

/// ダッシュボードの代わり。隠すよう要求された回数を数える。
#[derive(Default)]
struct Hidden(usize);

impl gpui::Global for Hidden {}

struct TestDesk;

impl DashboardHost for TestDesk {
    fn is_open(&self, cx: &App) -> bool {
        cx.global::<Hidden>().0 == 0
    }
    fn hide(&self, cx: &mut App) {
        cx.default_global::<Hidden>().0 += 1;
    }
    fn panel(&self) -> kernel::PanelId {
        1
    }
}

/// 画面を出したり URL を開いたりするのは、ユーザーの操作で呼んだ関数からだけできる。
#[gpui::test]
fn actions_need_a_press(cx: &mut TestAppContext) {
    const CODE: &str = r#"
        local function act()
            nyaw.dashboard.hide()
            nyaw.hud.open(function()
                return { key = "a", nyaw.ui.text("hello", { id = "hello" }) }
            end)
            nyaw.open_url("https://nyaw.example/")
        end
        assert(not pcall(act), "not while loading")
        assert(nyaw.frame == nil, "needs the permission")
        nyaw.bar.button({ title = "Act", icon = "plus", on_press = act })
        nyaw.timer.after(1, function()
            for _, f in {
                nyaw.dashboard.hide,
                function() nyaw.hud.open(function() return {} end) end,
                function() nyaw.open_url("https://nyaw.example/") end,
                function() nyaw.clipboard.copy("text") end,
            } do
                assert(not pcall(f), "only from a press")
            end
            nyaw.hud.close()
        end)
    "#;
    const KEY: &str = "com.example.act";
    let spawns = |cx: &mut App| cx.default_global::<ui::PanelControl>().spawns.len();
    cx.update(|cx| {
        cx.set_global(Hidden::default());
        set_dashboard(TestDesk, cx);
        load_source(KEY, CODE, cx);
        assert_eq!(list(cx)[0].error, None);
        assert_eq!(press(KEY, 1, cx), ["https://nyaw.example/"]);
        assert_eq!(cx.global::<Hidden>().0, 1);
        assert_eq!(spawns(cx), 1);
        assert!(hud::exists(KEY, cx));
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(list(cx)[0].error, None);
        assert_eq!((cx.global::<Hidden>().0, spawns(cx)), (1, 1));
        assert!(!hud::exists(KEY, cx), "閉じるのは、いつでもできる");
        // リロードしたプラグインの HUD は閉じる。
        press(KEY, 1, cx);
        assert!(hud::exists(KEY, cx));
        load_source(KEY, CODE, cx);
        assert!(!hud::exists(KEY, cx));
    });
}

/// 枠は、HUD を出している間だけ使え、放すごとに画像を1枚だけ渡す。後から始めたプラグインに替わる。
#[gpui::test]
fn a_frame_gives_one_image_while_the_hud_is_open(cx: &mut TestAppContext) {
    use kernel::Capture;
    const CODE: &str = r#"
        got = 0
        nyaw.bar.button({ title = "Frame", on_press = function()
            nyaw.hud.open(function() return { nyaw.ui.text(tostring(got)) } end)
            nyaw.frame.start({ on_image = function(captured)
                assert(captured.image.width == 2 and captured.image.height == 1)
                assert(captured.image.pixels == nil, "only a worker can read it")
                got += 1
                nyaw.hud.close()
            end })
        end })
    "#;
    let dirs = ["frame-a", "frame-b"].map(|name| {
        let dir = plugin_dir(name, &format!("com.example.{name}"), CODE);
        let manifest = fs::read_to_string(dir.join("plugin.toml")).unwrap();
        let manifest = manifest + "permissions = [\"capture\"]\n";
        fs::write(dir.join("plugin.toml"), manifest).unwrap();
        dir
    });
    let image = || {
        Capture::Image(kernel::vr::MirrorImage {
            width: 2,
            height: 1,
            rgba: vec![0; 8],
        })
    };
    cx.update(|cx| {
        cx.default_global::<ui::PanelControl>().capture_available = true;
        for dir in &dirs {
            load_now(dir, Source::Dev, cx);
        }
    });
    let on = |cx: &mut App| cx.default_global::<ui::FrameGesture>().on;
    let user = |cx: &mut App| cx.global::<Plugins>().frame.as_ref().map(|f| f.key.clone());
    let open = |cx: &mut TestAppContext, panel| {
        cx.add_empty_window().update(|window, cx| {
            let spec = cx.default_global::<ui::PanelControl>().spawns.pop();
            spec.expect("a HUD was asked for").build(panel, window, cx);
            cx.default_global::<ui::PanelControl>();
        });
        cx.run_until_parked();
    };
    cx.update(|cx| press("com.example.frame-a", 1, cx));
    assert!(!cx.update(on), "HUD が開くまでは、枠を出させない");
    open(cx, 2);
    assert!(cx.update(on));
    cx.update(|cx| press("com.example.frame-b", 1, cx));
    open(cx, 3);
    assert_eq!(cx.update(user).as_deref(), Some("com.example.frame-b"));
    cx.update(|cx| {
        let control = cx.default_global::<ui::PanelControl>();
        control.captures.extend([image(), image()]);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!((on(cx), user(cx)), (false, None), "1枚で終わる");
        assert!(cx.global::<ui::PanelControl>().captures.is_empty());
        assert!(list(cx).iter().all(|p| p.error.is_none()));
        assert!(!hud::exists("com.example.frame-b", cx));
    });
    for dir in dirs {
        let _ = fs::remove_dir_all(dir);
    }
}
