//! `studio`: ウェブサイトなどに載せる UI の画像と動画を、nyaw を起動してシナリオ（`apps/web/studio/*.toml`）のとおりに操作して
//! 撮る。書き方は `apps/web/studio/README.md`。
//!
//! ```text
//! cargo run -p studio                    # すべてのシナリオのすべての撮影を撮る
//! cargo run -p studio -- about/hero   # <シナリオ名>/<撮影名> の先頭で絞る
//! cargo run -p studio -- --list          # 撮る回を並べる（撮らない）
//! cargo run -p studio -- --check         # シナリオを検査するだけ（撮らない。nyaw も起動しない）
//! ```
//!
//! 撮る回（撮影ごと。見た目ごとに撮り直す撮影は、見た目ごと）に、このコマンドが自分を子プロセスとして再起動する
//! （GPUI のアプリは1プロセスで1回しか起動できない）。子は novr のエミュレーターで nyaw を起動し（[`stage`]）、
//! シナリオの手順を実行する（[`session`]）。描画倍率を変えられる Windows でのみ撮れる。`ffmpeg` を `PATH` に置く。

mod session;
mod stage;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use studio::script;

/// 撮る1回（シナリオファイル、撮影の番号、見た目の番号か `all`）を子プロセスに渡す環境変数。
const RUN: &str = "NYAW_STUDIO_RUN";
/// シナリオのディレクトリー。
const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../web/studio");

fn main() -> ExitCode {
    if let Ok(run) = std::env::var(RUN) {
        return stage::run(&run);
    }
    let (mut filter, mut list, mut check) = (String::new(), false, false);
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--list" => list = true,
            "--check" => check = true,
            "-h" | "--help" => {
                println!("usage: studio [--list | --check] [<script>/<shot> prefix]");
                return ExitCode::SUCCESS;
            }
            option if option.starts_with('-') => {
                eprintln!("studio: unknown option {option}");
                return ExitCode::from(2);
            }
            prefix => filter = prefix.into(),
        }
    }
    let scripts = match load(Path::new(SCRIPTS)) {
        Ok(scripts) => scripts,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if check {
        println!("studio: {} scripts are valid", scripts.len());
        return ExitCode::SUCCESS;
    }
    let runs: Vec<(PathBuf, script::Run)> = scripts
        .iter()
        .flat_map(|(path, s)| {
            let stem = path.file_stem().unwrap().to_string_lossy();
            s.runs(&stem, &filter)
                .into_iter()
                .map(|run| (path.clone(), run))
        })
        .collect();
    if list {
        runs.iter().for_each(|(_, run)| println!("{}", run.name));
        return ExitCode::SUCCESS;
    }
    if runs.is_empty() {
        eprintln!("studio: no shot starts with {filter:?}");
        return ExitCode::FAILURE;
    }
    // 描画の倍率を変えられるのは Windows の GPUI だけ。他では2倍のピクセルのパネルが得られない。
    if cfg!(not(windows)) {
        eprintln!("studio: shooting needs Windows (the render scale can be changed only there)");
        return ExitCode::FAILURE;
    }
    let exe = std::env::current_exe().expect("cannot find the studio binary");
    let mut failed = Vec::new();
    for (i, (path, run)) in runs.into_iter().enumerate() {
        println!("studio: {}", run.name);
        let look = run.look.map_or("all".into(), |l| l.to_string());
        let isolated = std::env::temp_dir().join(format!("nyaw-studio-{}-{i}", std::process::id()));
        let _ = std::fs::remove_dir_all(&isolated);
        std::fs::create_dir_all(&isolated).expect("cannot create the isolated data folder");
        let status = Command::new(&exe)
            .env(RUN, format!("{}|{}|{look}", path.display(), run.shot))
            .env("LOCALAPPDATA", &isolated)
            .env("XDG_DATA_HOME", &isolated)
            .env("XDG_CONFIG_HOME", &isolated)
            .status()
            .expect("cannot start the shot");
        let _ = std::fs::remove_dir_all(&isolated);
        if !status.success() {
            failed.push(run.name);
        }
    }
    if failed.is_empty() {
        println!("studio: ok");
        ExitCode::SUCCESS
    } else {
        println!("studio: FAILED {failed:?}");
        ExitCode::FAILURE
    }
}

/// すべてのシナリオを読み込み、検査する。エラーはすべてまとめて返す。
fn load(dir: &Path) -> Result<Vec<(PathBuf, script::Script)>, String> {
    let mut scripts = Vec::new();
    let mut errors = Vec::new();
    for path in script::scripts(dir)? {
        match script::load(&path) {
            Ok(s) => scripts.push((path, s)),
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() {
        Ok(scripts)
    } else {
        Err(errors.join("\n"))
    }
}
