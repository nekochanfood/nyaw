//! Windows の変換エンジン（`panther-mozc.exe`）を、実行ファイルの配置先（`target/<profile>`）に置く。`cargo build` だけで
//! 日本語に変換できるようになる。mozc のソースからのビルドは 20 分ほどかかるため、`mozc/` の内容ごとに 1 度だけ行い、
//! `%LOCALAPPDATA%\panther-mozc` に保持する（target・worktree ごとにはビルドしない）。
//! ビルドや配置ができなくても `cargo build` は停止しない（前に置いた変換エンジンがあればそれを使い、無ければ一覧が空になる）。
//! 置けなかったとき（実行中で上書きできないなど）は、次の `cargo build` で置き直す。`PANTHER_SKIP_MOZC` があれば何も行わない（CI）。
//! 中間ファイルを分ける `build.build-dir`（`CARGO_BUILD_BUILD_DIR`）では置き場が分からないため、配置しない。
//! その場合は `%LOCALAPPDATA%\panther-mozc\<ハッシュ>` の中身を、手で実行ファイルの隣に置く。

use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const FILES: [&str; 2] = ["panther-mozc.exe", "panther-mozc-THIRDPARTY.html"];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=mozc");
    println!("cargo:rerun-if-env-changed=PANTHER_SKIP_MOZC");
    let windows = cfg!(windows) && env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    if !windows || env::var_os("PANTHER_SKIP_MOZC").is_some() {
        return;
    }
    if let Err(e) = place() {
        println!(
            "cargo:warning=the Japanese input engine (mozc) was not built or placed ({e}). An older panther-mozc.exe \
             next to the executable is still used; without one, Japanese conversion is unavailable. \
             Retry with `cargo clean -p ime`, or set PANTHER_SKIP_MOZC=1 to stop trying"
        );
    }
}

fn place() -> Result<(), Box<dyn Error>> {
    // OUT_DIR は target/<profile>/build/ime-<hash>/out（Rust 1.100 からは build/ime/<hash>/out）。build の親が実行ファイルの置き場
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?);
    let bin = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(Path::parent)
        .ok_or("OUT_DIR is not under target/<profile>/build")?;
    let store = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?)
        .join("panther-mozc");
    let built = store.join(format!("{:016x}", source_hash()?));
    let complete = |dir: &Path| FILES.iter().all(|file| dir.join(file).is_file());
    if !complete(&built) {
        fs::create_dir_all(&store)?;
        // ほかの target のビルドが同時に始めたら、終わるのを待ってその結果を使う
        let lock = fs::File::create(store.join("lock"))?;
        lock.lock()?;
        if !complete(&built) {
            // 一部が消えたものは作り直す
            if built.exists() {
                fs::remove_dir_all(&built)?;
            }
            // 作業先は、このスクリプトだけが使う所にする（成功したら丸ごと消すので、target の中だと、別の
            // `--target-dir` の出力と重なることがある）。
            build(&store.join("work"), &built)?;
        }
    }
    // build.build-dir を分けると、OUT_DIR は中間ファイルの側にあり、実行ファイルの置き場が分からない
    if env::var_os("CARGO_BUILD_BUILD_DIR").is_some() {
        return Err(format!(
            "build.build-dir is not supported; copy the files in {} next to the executable",
            built.display()
        )
        .into());
    }
    // 置き終えたときだけ作る。置けなければ（実行中で上書きできないなど）無いままなので、次のビルドで置き直す
    let placed = out.join("placed");
    let _ = fs::remove_file(&placed);
    println!("cargo:rerun-if-changed={}", placed.display());
    let mut newest = std::time::SystemTime::UNIX_EPOCH;
    for file in FILES {
        let (from, to) = (built.join(file), bin.join(file));
        let modified = fs::metadata(&from).and_then(|m| m.modified())?;
        newest = newest.max(modified);
        // 実行中のアプリが起動している変換エンジンは上書きできない。同じものならコピーしない（コピーは更新日時を保つ）
        if fs::metadata(&to).and_then(|m| m.modified()).ok() != Some(modified) {
            fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
        // 削除されたら再コピーする
        println!("cargo:rerun-if-changed={}", to.display());
    }
    // cargo は、ビルドスクリプトの実行より新しいファイルを変更とみなす。毎回実行し直さないよう、置いたものの日時にする
    fs::File::create(&placed)?.set_modified(newest)?;
    Ok(())
}

/// `mozc/` の内容のハッシュ（FNV-1a）。Rust の版が変わっても同じ値になるよう、標準ライブラリのものは使わない。
fn source_hash() -> Result<u64, Box<dyn Error>> {
    let mut files: Vec<_> = fs::read_dir("mozc")?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<_, _>>()?;
    files.sort();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for file in files {
        for byte in fs::read(file)? {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    Ok(hash)
}

/// mozc をビルドし、[`FILES`] を `built` に置く。中間ファイルは数 GB になるので `work` に置き、成功したら消す。失敗したときは
/// 残し、次に続きから始める。
fn build(work: &Path, built: &Path) -> Result<(), Box<dyn Error>> {
    let (out, log) = (work.join("out"), work.join("build.log"));
    fs::create_dir_all(&out)?;
    // cargo はビルドスクリプトの出力を終わるまで出さないので、待つ理由を端末へ直接書く
    if let Ok(mut console) = fs::OpenOptions::new().write(true).open("CONOUT$") {
        let _ = std::io::Write::write_fmt(
            &mut console,
            format_args!(
                "\r\nBuilding the Japanese input engine (mozc). This happens once and takes about 20 minutes.\r\n\
                 Log: {}\r\n",
                log.display()
            ),
        );
    }
    let output = fs::File::create(&log)?;
    let status = Command::new(git_bash()?)
        .arg("mozc/build.sh")
        .args([work, &out])
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output)
        .status()?;
    if !status.success() {
        return Err(format!("{status}, see {}", log.display()).into());
    }
    // 途中で止まっても不完全なものを残さないよう、揃えてから名前を変える
    let partial = built.with_extension("partial");
    fs::create_dir_all(&partial)?;
    for file in FILES {
        fs::copy(out.join(file), partial.join(file))?;
    }
    fs::rename(&partial, built)?;
    if let Err(e) = fs::remove_dir_all(work) {
        println!("cargo:warning=cannot delete {}: {e}", work.display());
    }
    Ok(())
}

/// Git for Windows の bash。PATH の `bash` は WSL のものかもしれないので、git の場所から探す。
fn git_bash() -> Result<PathBuf, Box<dyn Error>> {
    let git = Command::new("git").arg("--exec-path").output()?;
    let path = String::from_utf8(git.stdout)?;
    Path::new(path.trim())
        .ancestors()
        .map(|p| p.join("bin/bash.exe"))
        .find(|p| p.exists())
        .ok_or_else(|| "Git for Windows (bash.exe) was not found".into())
}
