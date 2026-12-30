use super::*;
use std::time::Instant;

fn job(code: &str, input: Data) -> Job {
    Job {
        id: 1,
        name: "job.luau".into(),
        code: code.as_bytes().into(),
        input,
    }
}

fn run(code: &str, input: Data) -> Result<Data, String> {
    compute("com.example.test", job(code, input), &Mutex::default())
}

fn text(s: &str) -> Data {
    Data::String(s.into())
}

/// 入れ子のテーブルと `buffer` を渡し、計算した値を受け取る。
#[test]
fn values_go_in_and_out() {
    let input = Data::Table(vec![
        (text("image"), Data::Buffer(vec![1, 2, 3])),
        (text("scale"), Data::Number(2.0)),
    ]);
    let out = run(
        r#"
        return function(input)
            local sum = 0
            for i = 0, buffer.len(input.image) - 1 do sum += buffer.readu8(input.image, i) end
            return { sum * input.scale, nyaw.json.encode({ true }) }
        end
        "#,
        input,
    );
    let expected = Data::Table(vec![
        (Data::Number(1.0), Data::Number(12.0)),
        (Data::Number(2.0), text("[true]")),
    ]);
    assert_eq!(out, Ok(expected));
}

/// 失敗は理由になる。画面や通信の API は無く、別の VM で使えない値と、自分を含むテーブルは渡せない。
#[test]
fn failures_are_reported() {
    for (code, reason) in [
        ("return function() error('boom') end", "boom"),
        ("return function() nyaw.page({}) end", "nil"),
        ("return function() return print end", "function"),
        (
            "return function() local t = {} t[1] = t return t end",
            "deep",
        ),
        (
            "return function() local t = {} for i = 1, 100000 do t[i] = i end return t end",
            "items",
        ),
        (
            "return function() return buffer.create(100000000) end",
            "bytes",
        ),
        ("return 1", "function"),
        ("this is not luau", "job.luau:1"),
    ] {
        let error = run(code, Data::Nil).unwrap_err();
        assert!(error.contains(reason), "{code}: {error}");
    }
    let bytecode = mlua::chunk::Compiler::new()
        .compile("return function() end")
        .unwrap();
    let mut binary = job("", Data::Nil);
    binary.code = bytecode.into();
    let error = compute("com.example.test", binary, &Mutex::default()).unwrap_err();
    assert!(error.contains("binary chunk"), "{error}");
}

/// 結果を受け取る VM のメモリーが足りなければ、VM を止めるエラーではなく、計算の失敗として渡す。回収できるメモリーがあれば、
/// 回収して渡す。長い理由は切り詰める。
#[test]
fn results_that_do_not_fit_are_failures() {
    let start = |keep: &str| {
        let code = format!("{keep} = buffer.create(100 * 1024 * 1024)");
        let files = [("init.luau".to_string(), code.into_bytes())];
        let vm = Vm::start("com.example.test", &files, "en", &[], Default::default()).unwrap();
        let f = vm.function("return 1");
        vm.shared.worker.waiting.borrow_mut().insert(1, f);
        vm
    };
    let done = |vm: &Vm, result| match vm.job_done(1, result).unwrap() {
        Some((_, Value::Table(t))) => t,
        other => panic!("{other:?}"),
    };
    let large = || Ok(Data::Buffer(vec![0; MAX_BYTES]));
    let error: String = done(
        &start("local kept; function _() return kept end kept"),
        large(),
    )
    .get("error")
    .unwrap();
    assert!(error.contains("memory"), "{error}");
    let value: Value = done(&start("local dropped"), large()).get("value").unwrap();
    assert!(value.is_buffer());

    let error = run(
        "return function() error(string.rep('あ', 9999)) end",
        Data::Nil,
    )
    .unwrap_err();
    assert!(error.len() <= MAX_ERROR && error.contains('あ'));
}

/// 終わらない計算は、取り消すか、スレッドを落とすと止まる。取り消した後も、次の計算は行える。
#[test]
fn endless_jobs_can_be_stopped() {
    let worker = Worker::start("com.example.test").unwrap();
    let send = |id: u64, code: &str| {
        let (reply, result) = mpsc::channel();
        let job = Job {
            id,
            ..job(code, Data::Nil)
        };
        assert!(worker.jobs.send((job, reply)).is_ok());
        result
    };
    let endless = "return function() while true do pcall(function() while true do end end) end end";
    let begin = Instant::now();
    let (first, second, third) = (
        send(1, endless),
        send(2, endless),
        send(3, "return function() return 3 end"),
    );
    // 始める前のものと、実行中のもの。
    worker.cancel(2);
    while lock(&worker.stop).current.is_none() {
        std::thread::yield_now();
    }
    worker.cancel(1);
    for result in [first, second] {
        let error = result.recv().unwrap().unwrap_err();
        assert!(error.contains("cancelled"), "{error}");
    }
    assert_eq!(third.recv().unwrap(), Ok(Data::Number(3.0)));
    assert!(lock(&worker.stop).jobs.is_empty());

    let last = send(4, endless);
    while lock(&worker.stop).current.is_none() {
        std::thread::yield_now();
    }
    drop(worker);
    assert!(last.recv().unwrap().is_err());
    assert!(begin.elapsed() < JOB_BUDGET, "時間の上限より先に止まる");
}
