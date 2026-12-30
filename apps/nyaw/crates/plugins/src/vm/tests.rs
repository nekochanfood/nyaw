// テストはプラグインのディレクトリーを一時ディレクトリーに作って読む。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use super::*;

fn files(code: &str) -> Vec<(String, Vec<u8>)> {
    vec![("init.luau".into(), code.as_bytes().to_vec())]
}

fn start(code: &str) -> Result<Vm, String> {
    Vm::start(
        "com.example.test",
        &files(code),
        "en",
        &[],
        Default::default(),
    )
}

#[test]
fn registers_a_page_and_renders_it() {
    let vm = start(
        r#"
        local count = 0
        nyaw.page { title = "Counter", render = function()
            count += 1
            return nyaw.ui.text(tostring(count), { size = "lg" })
        end }
        "#,
    )
    .unwrap();
    let page = vm.page().expect("page is registered");
    assert_eq!(page.title, "Counter");
    let node: Table = vm.call(&page.render, (), "en").unwrap();
    assert_eq!(node.get::<String>("kind").unwrap(), "text");
    assert_eq!(node.get::<String>("text").unwrap(), "1");
    assert_eq!(node.get::<String>("size").unwrap(), "lg");
}

/// 無限ループは時間の上限で打ち切る。
#[test]
fn stops_code_that_runs_too_long() {
    let err = start("while true do end").err().unwrap();
    assert!(err.contains("time limit exceeded"), "{err}");
    let vm =
        start("function spin() while true do end end nyaw.page { title = 'x', render = spin }")
            .unwrap();
    let render = vm.page().unwrap().render;
    let started = Instant::now();
    let err = vm.call::<()>(&render, (), "en").unwrap_err();
    assert!(err.to_string().contains("time limit exceeded"), "{err}");
    assert!(started.elapsed() < CALL_BUDGET * 10);
    // pcall で受け止めても、外側のループで止まる。
    let vm = start(
        "nyaw.page { title = 'x', render = function() while true do pcall(function() while true do end end) end end }",
    )
    .unwrap();
    assert!(vm.call::<()>(&vm.page().unwrap().render, (), "en").is_err());
    // 打ち切った呼び出しの割り込みは、次の呼び出しに残らない。
    let ok = vm.function("local n = 0 for i = 1, 1000 do n += i end return n");
    assert_eq!(vm.call::<f64>(&ok, (), "en").unwrap(), 500500.0);
}

#[test]
fn limits_memory() {
    // 16 MiB ずつ確保して、時間の上限より先にメモリーの上限に当てる。
    let err = start("local t = {} for i = 1, 100 do t[i] = buffer.create(16777216) end")
        .err()
        .unwrap();
    assert!(err.to_lowercase().contains("memory"), "{err}");
}

/// グローバルと `nyaw` の API は書き換えられず、OS に触れるライブラリーは無い。
#[test]
fn the_sandbox_has_no_os_access() {
    let vm = start("x = 1").unwrap();
    assert!(vm.lua.used_memory() > 0);
    for code in [
        "nyaw.page = nil",
        "nyaw.ui.text = nil",
        "string.rep = nil",
        "io.open('x')",
        "os.execute('x')",
        "require('x')",
    ] {
        assert!(start(code).is_err(), "{code}");
    }
    assert!(start("local t = os.time() local c = os.clock()").is_ok());
}

/// `Host` ヘッダーは、大文字と小文字のどちらで書いても指定できない。
#[test]
fn the_host_header_cannot_be_set() {
    let request = |header: &str| {
        let code = format!(
            "nyaw.http.request({{ url = 'https://example.com/', headers = {{ ['{header}'] = 'x' }} }}, function() end)"
        );
        let permissions = ["connect:https://example.com:443".to_string()];
        Vm::start(
            "com.example.test",
            &files(&code),
            "en",
            &permissions,
            Default::default(),
        )
    };
    assert!(request("X-Test").is_ok());
    for header in ["Host", "host"] {
        assert!(request(header).err().unwrap().contains("Host header"));
    }
}

/// バイトコードの `init.luau` は、正しいものでも実行しない（Luau はバイトコードを検証しない）。
#[test]
fn bytecode_is_refused() {
    let code = mlua::chunk::Compiler::new()
        .compile("nyaw.page { title = 'x', render = function() end }")
        .unwrap();
    let files = [("init.luau".to_string(), code)];
    let err = Vm::start("com.example.test", &files, "en", &[], Default::default())
        .err()
        .expect("bytecode must not run");
    assert!(err.contains("binary chunk"), "{err}");
    // インストールの前の検査も、同じものをバイトコードとみなす（ソースは、タブで始まっていてもソース）。
    assert!(super::is_bytecode(&files[0].1));
    assert!(!super::is_bytecode(b"\tnyaw.page {}") && !super::is_bytecode(b""));
}

#[test]
fn translates_with_the_plugin_locales() {
    let mut files = files(
        "nyaw.page { title = nyaw.t('title'), render = function() return nyaw.ui.text(nyaw.t('greeting.hello')) end }",
    );
    files.push((
        "locales/en.toml".into(),
        b"title = 'Clock'\n[greeting]\nhello = 'Hello'".to_vec(),
    ));
    files.push((
        "locales/ja.toml".into(),
        b"[greeting]\nhello = 'Konnichiwa'".to_vec(),
    ));
    let vm = Vm::start("com.example.test", &files, "en", &[], Default::default()).unwrap();
    let page = vm.page().unwrap();
    assert_eq!(page.title, "Clock", "読み込みでは渡した言語");
    let text = |lang| {
        let node: Table = vm.call(&page.render, (), lang).unwrap();
        node.get::<String>("text").unwrap()
    };
    assert_eq!(text("ja"), "Konnichiwa");
    assert_eq!(text("en"), "Hello");
    assert_eq!(text("fr"), "Hello", "無い言語は英語");
    let missing = Vm::start(
        "a.b.c",
        &self::files("assert(nyaw.t('nope') == 'nope')"),
        "en",
        &[],
        Default::default(),
    );
    assert!(missing.is_ok(), "無いキーはキーそのもの");
}

#[test]
fn json_round_trips() {
    start(
        r#"
        local v = nyaw.json.decode('{"a":[1,2,3],"b":"x","c":true}')
        assert(v.a[3] == 3 and v.b == "x" and v.c == true)
        local s = nyaw.json.encode({ n = 1.5 })
        assert(s == '{"n":1.5}', s)
        "#,
    )
    .unwrap();
    assert!(start("nyaw.json.decode('{')").is_err());
}

/// 秒数が大きすぎるタイマーと、数の上限を超えるタイマーは、登録せずにエラーにする。
#[test]
fn rejects_timers_beyond_the_limits() {
    let err = start("nyaw.timer.after(1e300, function() end)")
        .err()
        .unwrap();
    assert!(err.contains("seconds is too large"), "{err}");
    let err = start("for i = 1, 300 do nyaw.timer.after(1, function() end) end")
        .err()
        .unwrap();
    assert!(err.contains("more than 256 timers"), "{err}");
    // 止めたタイマーは、ホストに渡す分からも除く（登録と停止を繰り返しても、渡す分は増えない）。
    let vm = start("for i = 1, 1000 do nyaw.timer.cancel(nyaw.timer.after(1, function() end)) end")
        .unwrap();
    assert!(vm.take_started().is_empty());
}

/// `print` は1回の呼び出しで100行まで（ログはメインスレッドで書くため）。次の呼び出しでまた書ける。
#[test]
fn print_output_is_bounded() {
    let vm = start(
        "nyaw.page { title = 'x', render = function() print('once') return nyaw.ui.text('x') end }
         for i = 1, 1000 do print(i) end",
    )
    .unwrap();
    assert_eq!(vm.printed.get(), MAX_PRINTS);
    let render = vm.page().unwrap().render;
    vm.call::<Value>(&render, (), "en").unwrap();
    assert_eq!(vm.printed.get(), 1, "呼び出しごとに数え直す");
}

#[test]
fn timers_start_fire_and_stop() {
    let vm = start(
        r#"
        fired = 0
        once = nyaw.timer.after(0.5, function() fired += 1 end)
        tick = nyaw.timer.every(0, function() fired += 10 end)
        "#,
    )
    .unwrap();
    let started = vm.take_started();
    assert_eq!(started.len(), 2);
    assert_eq!(started[0].after, Duration::from_millis(500));
    assert!(!started[0].repeat);
    assert!(started[1].repeat);
    assert_eq!(
        started[1].after,
        Duration::from_secs_f64(MIN_INTERVAL),
        "繰り返しは最短の間隔まで広げる"
    );
    assert!(vm.take_started().is_empty());
    let once = vm.timer(started[0].id).unwrap();
    vm.call::<()>(&once, (), "en").unwrap();
    assert!(vm.timer(started[0].id).is_none(), "1 回限り");
    assert!(vm.timer(started[1].id).is_some());
    assert!(vm.timer(started[1].id).is_some(), "繰り返しは残る");
    let cancel = vm
        .lua
        .load("nyaw.timer.cancel(tick)")
        .into_function()
        .unwrap();
    vm.call::<()>(&cancel, (), "en").unwrap();
    assert!(vm.timer(started[1].id).is_none(), "止めたら呼ばない");
    assert!(start("nyaw.timer.after(-1, function() end)").is_err());
    assert!(start("nyaw.timer.after(0/0, function() end)").is_err());
}

#[test]
fn reports_errors_with_the_file_and_line() {
    let err = start("local x = 1\nerror('boom')").err().unwrap();
    assert!(err.contains("init.luau:2"), "{err}");
    // `init.luau` が無ければ、何も実行せずに動く（テーマだけのプラグインなど）。
    let vm = Vm::start("a.b.c", &[], "en", &[], Default::default()).unwrap();
    assert!(vm.page().is_none() && vm.faces("en").is_empty());
    // コードが無くても、文言のファイルの形は検査する。
    let broken = [("locales/en.toml".to_string(), b"= x".to_vec())];
    assert!(
        Vm::start("a.b.c", &broken, "en", &[], Default::default())
            .err()
            .unwrap()
            .starts_with("locales/en.toml: ")
    );
}

/// 型定義（`nyaw.d.luau`）に、nyaw の API の名前とアイコンの名前がすべて書かれている。
#[test]
fn the_type_definitions_cover_the_api() {
    let defs = include_str!("../../../../plugins/nyaw.d.luau");
    let vm = Vm::start(
        "a.b.c",
        &files(""),
        "en",
        &["media".into()],
        Default::default(),
    )
    .unwrap();
    let nyaw: Table = vm.lua.globals().get("nyaw").unwrap();
    let mut names = Vec::new();
    for pair in nyaw.pairs::<String, Value>() {
        let (name, value) = pair.unwrap();
        if let Value::Table(inner) = value {
            for pair in inner.pairs::<String, Value>() {
                names.push(pair.unwrap().0);
            }
        }
        names.push(name);
    }
    assert!(names.len() > 10, "{names:?}");
    for name in names {
        assert!(
            defs.contains(&format!("\t{name}:")),
            "nyaw.d.luau に {name} が無い"
        );
    }
    for (icon, _) in crate::tree::ICONS {
        assert!(
            defs.contains(&format!("\"{icon}\"")),
            "nyaw.d.luau に {icon} が無い"
        );
    }
}

/// 例のプラグイン（文書と CI の型検査が使う）が読み込めて、UI ツリーが正しい。
#[test]
fn the_example_plugin_runs() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../plugins/examples/counter"
    );
    let read = |name: &str| std::fs::read(format!("{dir}/{name}")).unwrap();
    let files = vec![
        ("init.luau".to_string(), read("init.luau")),
        ("locales/ja.toml".to_string(), read("locales/ja.toml")),
    ];
    let vm = Vm::start(
        "net.chanfoo.nyaw.example.counter",
        &files,
        "ja",
        &[],
        Default::default(),
    )
    .unwrap();
    let page = vm.page().unwrap();
    assert_eq!(page.title, "カウンター");
    let tree = vm.call::<Value>(&page.render, (), "ja").unwrap();
    crate::tree::Node::parse(tree).unwrap();
}

/// 計測: 200個の要素（数字と目盛りの並ぶ計器ほど）を作って検査する1回の時間。記録に残す長さ（`SLOW_CALL`）との差を見る。
/// `cargo test -p plugins --release -- --ignored --nocapture render_cost`
#[test]
#[ignore = "計測"]
fn render_cost() {
    let vm = start(
        r#"
        nyaw.page { title = "Gauge", render = function()
            local rows = {}
            for i = 1, 40 do
                rows[i] = nyaw.ui.row {
                    nyaw.ui.icon("timer"),
                    nyaw.ui.text(string.format("%d: %.2f", i, os.clock()), { size = "sm" }),
                    nyaw.ui.slider { id = "s" .. i, value = (i % 10) / 10 },
                    nyaw.ui.switch { id = "w" .. i, on = i % 2 == 0 },
                }
            end
            return nyaw.ui.column(rows)
        end }
        "#,
    )
    .unwrap();
    let page = vm.page().unwrap();
    let runs = 1000;
    let begin = std::time::Instant::now();
    for _ in 0..runs {
        let tree = vm.call::<Value>(&page.render, (), "en").unwrap();
        crate::tree::Node::parse(tree).unwrap();
    }
    println!("render + parse: {:?} / call", begin.elapsed() / runs);
}

/// 描画中は、値の保存とナビゲーションバーの表示可否の変更ができない（描画完了時に書き出さないため）。それ以外のときは書け、
/// 変更を一度だけ通知する。
#[test]
fn storage_and_bar_are_refused_while_rendering() {
    let vm = start("").unwrap();
    let set: Function = vm
        .lua
        .load("return function() nyaw.storage.set('k', 'v'); nyaw.bar.visible(true) end")
        .eval()
        .unwrap();
    vm.set_rendering(true);
    assert!(vm.call::<()>(&set, (), "en").is_err());
    assert_eq!(vm.take_storage(), None);
    vm.set_rendering(false);
    vm.call::<()>(&set, (), "en").unwrap();
    let stored = vm.take_storage().unwrap();
    assert_eq!(stored.get("k").map(String::as_str), Some("v"));
    assert_eq!(vm.take_storage(), None);
    assert!(vm.take_bar_changed());
    assert_eq!(vm.bar(), Some(true));
    // 書けなかったら、次にもう一度書かせる。
    vm.retry_storage();
    assert!(vm.take_storage().is_some());
}

/// `nyaw.hash.sha256` と `nyaw.base64` は、obs-websocket の認証の手順の値を作れる。
#[test]
fn hash_and_base64() {
    let vm = start("").unwrap();
    let encoded: String = vm
        .lua
        .load("return nyaw.base64.encode(nyaw.hash.sha256('abc'))")
        .eval()
        .unwrap();
    assert_eq!(encoded, "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=");
    let back: String = vm
        .lua
        .load("return nyaw.base64.decode(nyaw.base64.encode('hi'))")
        .eval()
        .unwrap();
    assert_eq!(back, "hi");
    let bad: Value = vm
        .lua
        .load("return nyaw.base64.decode('!!')")
        .eval()
        .unwrap();
    assert_eq!(bad, Value::Nil);
    // ネイティブの処理は止められないので、大きすぎるものは受け付けない。
    let large = vm
        .lua
        .load("return nyaw.hash.sha256(string.rep('a', 2 * 1024 * 1024))")
        .eval::<Value>();
    assert!(large.is_err());
}
