//! Windows の変換エンジンを、実行ファイルの配置先（`target/<profile>`）に置く。`cargo build` だけで変換できるようになる。
//! Linux では、候補の字と説明を分けて通知する fcitx5 のアドオン（`fcitx/panther.cpp`）を作って置く（[`linux`]）。
//!
//! - `panther-mozc.exe`（日本語）: Mozc のソースからビルドする（`mozc/build.sh`。10〜20分）。`PANTHER_SKIP_MOZC` があれば作らない。
//! - `panther-ime/`（中国語と韓国語）: librime と libhangul から作る（`engines/build.rs`。数分）。`PANTHER_SKIP_IME` があれば作らない。
//!
//! - `panther-tsf/`（ほかのアプリの入力欄への出力）: `tsf/desktop.cpp` から作る（数秒）。フィーチャー `desktop` が無いか、
//!   `PANTHER_SKIP_TSF` があれば作らない。
//!
//! どれも、ソースのディレクトリーの内容ごとに1度だけ作り、`%LOCALAPPDATA%` に保持する（target・worktree ごとには作らない）。
//! 作れないか置けなくても `cargo build` は停止しない（前に置いたものがあればそれを使い、無ければその変換エンジンが一覧に出ない）。
//! 置けなかったとき（実行中で上書きできないなど）は、次の `cargo build` で置き直す。
//! 中間ファイルを分ける `build.build-dir`（`CARGO_BUILD_BUILD_DIR`）では置き場が分からないため、配置しない。
//! その場合は `%LOCALAPPDATA%` に保持したものを、手で実行ファイルの隣に置く。

#[cfg(windows)]
#[path = "engines/build.rs"]
mod engines;
#[cfg(windows)]
#[path = "tsf/build.rs"]
mod tsf;

#[cfg(windows)]
fn main() {
    use windows::{mozc, place};
    println!("cargo:rerun-if-changed=build.rs");
    place(
        "PANTHER_SKIP_MOZC",
        "mozc",
        "panther-mozc",
        "",
        &["panther-mozc.exe", "panther-mozc-THIRDPARTY.html"],
        mozc,
    );
    place(
        "PANTHER_SKIP_IME",
        "engines",
        "panther-ime",
        "panther-ime",
        &["panther-ime.exe", "rime.dll", "hanja.txt", "THIRDPARTY.txt"],
        engines::build,
    );
    if desktop() {
        place(
            "PANTHER_SKIP_TSF",
            "tsf",
            "panther-tsf",
            "panther-tsf",
            &["panther-tsf-x64.dll", "panther-tsf-x86.dll"],
            tsf::build,
        );
    }
}

/// ほかのアプリの入力欄への出力に使う部品を作るか（フィーチャー `desktop`）。
fn desktop() -> bool {
    std::env::var_os("CARGO_FEATURE_DESKTOP").is_some()
}

#[cfg(not(windows))]
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if let Err(e) = linux::addon() {
        println!(
            "cargo:warning=the fcitx5 addons were not built or placed ({e}). Candidate notes are shown together \
             with their text, and other apps' input fields cannot be reached. Install the fcitx5 development files (Fcitx5Core and Fcitx5Module), \
             or set PANTHER_SKIP_FCITX=1 to stop trying"
        );
    }
}

/// fcitx5 のアドオンを作り、実行ファイルの隣（`target/<profile>`）に置く。候補の説明を分ける `fcitx5-panther.so` と、
/// デスクトップの入力欄へ出す `fcitx5-panther-desktop.so`（フィーチャー `desktop` があるときだけ）の2つである。fcitx5 の開発ファイル（pkg-config の `Fcitx5Core` と
/// `Fcitx5Module`）が要る。`PANTHER_SKIP_FCITX` があれば作らない。作れなくても `cargo build` は停止しない（候補の説明は字と
/// 一緒に出て、デスクトップの入力欄へは出せなくなる）。候補の説明は fcitx5 5.1.9 からあるので、それより前のバージョンでは
/// `fcitx5-panther.so` を作らない（警告も出さない）。配布物には、作れたときだけ `installer/linux.sh` が入れる。
#[cfg(not(windows))]
mod linux {
    use std::{
        env,
        error::Error,
        fs, io,
        path::{Path, PathBuf},
        process::Command,
        time::SystemTime,
    };

    pub fn addon() -> Result<(), Box<dyn Error>> {
        println!("cargo:rerun-if-changed=fcitx");
        println!("cargo:rerun-if-env-changed=PANTHER_SKIP_FCITX");
        println!("cargo:rerun-if-env-changed=CXX");
        println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");
        let linux = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux");
        if !linux {
            return Ok(());
        }
        let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?);
        // 作らなかったときも作れなかったときも、前に置いたものを残さない（残すと配布物に入る）。
        let bin = bin(&out);
        if let Ok(bin) = &bin {
            watch_switch(bin)?;
            for name in [NOTES, DESKTOP] {
                match fs::remove_file(bin.join(format!("{name}.so"))) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
            }
        }
        // 置き終えたときと、作らないと決めたときだけマーカーファイルを作る。無ければ（作れなかったら）、次の `cargo build` で
        // また試す（開発ファイルを入れた後など）。
        let done = out.join("fcitx5-panther.done");
        let _ = fs::remove_file(&done);
        println!("cargo:rerun-if-changed={}", done.display());
        if env::var_os("PANTHER_SKIP_FCITX").is_some() {
            return mark(&done);
        }
        let flags = Command::new("pkg-config")
            .args(["--cflags", "--libs", "Fcitx5Core", "Fcitx5Module"])
            .output()?;
        if !flags.status.success() {
            return Err(String::from_utf8_lossy(&flags.stderr).trim().into());
        }
        let flags = String::from_utf8(flags.stdout)?;
        // fcitx5 を入れ替えたら再生成する。
        let dir = Command::new("pkg-config")
            .args(["--variable=pcfiledir", "Fcitx5Core"])
            .output()?;
        let dir = String::from_utf8(dir.stdout)?;
        println!("cargo:rerun-if-changed={}/Fcitx5Core.pc", dir.trim());
        let at_least = |version: &str| {
            Command::new("pkg-config")
                .args([&format!("--atleast-version={version}"), "Fcitx5Core"])
                .status()
                .is_ok_and(|s| s.success())
        };
        let bin = bin?;
        let build = |name: &str, source: &str, define: Option<&str>| {
            let built = out.join(format!("{name}.so"));
            // fcitx5 5.1 のヘッダーは C++20を使う。
            let status = Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()))
                .args(["-std=c++20", "-O2", "-Wall", "-Wextra", "-fPIC", "-shared"])
                .args([source, "-o"])
                .arg(&built)
                .args(define)
                .args(flags.split_whitespace())
                .status()?;
            if !status.success() {
                return Err(format!("the compiler failed for {source} ({status})").into());
            }
            // 動いている fcitx5 が読み込んだファイルを書き換えないよう、写してから名前を変える。
            let partial = bin.join(format!("{name}.so.partial"));
            fs::copy(&built, &partial)?;
            let placed = bin.join(format!("{name}.so"));
            fs::rename(&partial, &placed)?;
            // フィーチャーを変えたビルドが消したら、戻したときに置き直す。毎回実行し直さないよう、日時は `mark` と同じにする。
            fs::File::options()
                .write(true)
                .open(&placed)?
                .set_modified(SystemTime::UNIX_EPOCH)?;
            println!("cargo:rerun-if-changed={}", placed.display());
            Ok::<_, Box<dyn Error>>(())
        };
        if super::desktop() {
            build(DESKTOP, "fcitx/desktop.cpp", None)?;
        }
        if at_least("5.1.9") {
            let space = at_least("5.1.20").then_some("-DPANTHER_SPACE_BETWEEN_COMMENT");
            build(NOTES, "fcitx/panther.cpp", space)?;
        }
        mark(&done)
    }

    /// フィーチャー `desktop` を切り替えて戻すと、Cargo は戻した側の構成で前に動いた結果を再利用し、この処理を走らせない。
    /// そのままでは、もう一方の構成が置いた（または消した）アドオンが残る。そこで構成ごとのマーカーを置き、自分のマーカーは今の日時に
    /// 更新し、もう一方の構成のマーカーを見張る（もう一方が動いたら、こちらも次のビルドで走り直す）。
    fn watch_switch(bin: &Path) -> Result<(), Box<dyn Error>> {
        let stamp = |desktop: bool| bin.join(format!("fcitx5-panther.desktop-{desktop}.stamp"));
        let other = stamp(!super::desktop());
        // 見張るファイルが無いと毎回走り直すので、まだ無ければ古い日時で作る。
        if !other.exists() {
            fs::File::create(&other)?.set_modified(SystemTime::UNIX_EPOCH)?;
        }
        println!("cargo:rerun-if-changed={}", other.display());
        fs::File::create(stamp(super::desktop()))?.set_modified(SystemTime::now())?;
        Ok(())
    }

    const NOTES: &str = "fcitx5-panther";
    const DESKTOP: &str = "fcitx5-panther-desktop";

    /// 実行ファイルの置き場（`target/<profile>`）。
    fn bin(out: &Path) -> Result<PathBuf, Box<dyn Error>> {
        // build.build-dir を分けると、OUT_DIR は中間ファイルの側にあり、実行ファイルの置き場が分からない
        if env::var_os("CARGO_BUILD_BUILD_DIR").is_some() {
            return Err(
                "build.build-dir is not supported; copy fcitx5-panther.so next to the executable"
                    .into(),
            );
        }
        // OUT_DIR は target/<profile>/build/ime-<hash>/out（Rust 1.100 からは build/ime/<hash>/out）。build の親が配置先
        let bin = out
            .ancestors()
            .find(|p| p.file_name().is_some_and(|n| n == "build"))
            .and_then(Path::parent)
            .ok_or("OUT_DIR is not under target/<profile>/build")?;
        Ok(bin.into())
    }

    /// マーカー `done` を作る。cargo はビルドスクリプトの実行より新しいファイルを変更とみなすので、毎回実行し直さないよう古い日時にする
    fn mark(done: &Path) -> Result<(), Box<dyn Error>> {
        fs::File::create(done)?.set_modified(SystemTime::UNIX_EPOCH)?;
        Ok(())
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        env,
        error::Error,
        fs,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        time::SystemTime,
    };

    pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

    /// `sources` から `build`（作業ディレクトリーと出力先を受け取る）で作った変換エンジン `name` を、配置先の `to` に置く。
    /// `files` は、作ったものに必ずあるファイル。これか、作ったときにあったファイルのどれかが欠けていれば再生成する。
    pub fn place(
        skip: &str,
        sources: &str,
        name: &str,
        to: &str,
        files: &[&str],
        build: fn(&Path, &Path) -> Result<()>,
    ) {
        println!("cargo:rerun-if-changed={sources}");
        println!("cargo:rerun-if-env-changed={skip}");
        let windows = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
        if !windows || env::var_os(skip).is_some() {
            return;
        }
        let placed = || {
            // OUT_DIR は target/<profile>/build/ime-<hash>/out（Rust 1.100 からは build/ime/<hash>/out）。build の親が配置先
            let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?);
            let bin = out
                .ancestors()
                .find(|p| p.file_name().is_some_and(|n| n == "build"))
                .and_then(Path::parent)
                .ok_or("OUT_DIR is not under target/<profile>/build")?;
            let built = built(sources, name, files, build)?;
            // build.build-dir を分けると、OUT_DIR は中間ファイルの側にあり、実行ファイルの置き場が分からない
            if env::var_os("CARGO_BUILD_BUILD_DIR").is_some() {
                return Err(format!(
                    "build.build-dir is not supported; copy {} next to the executable",
                    built.display()
                )
                .into());
            }
            // 置き終えたときだけ作る。置けなければ（実行中で上書きできないなど）無いままなので、次のビルドで置き直す
            let placed = out.join(format!("{name}.placed"));
            let _ = fs::remove_file(&placed);
            println!("cargo:rerun-if-changed={}", placed.display());
            let newest = copy(&built, &bin.join(to))?;
            // cargo は、ビルドスクリプトの実行より新しいファイルを変更とみなす。毎回実行し直さないよう、置いたものの日時にする
            fs::File::create(&placed)?.set_modified(newest)?;
            Ok::<_, Box<dyn Error>>(())
        };
        if let Err(e) = placed() {
            println!(
                "cargo:warning=the input engine {name} was not built or placed ({e}). An older one next to the \
                 executable is still used; without one, its languages are unavailable. \
                 Retry with `cargo clean -p ime`, or set {skip}=1 to stop trying"
            );
        }
    }

    /// 作った変換エンジンのあるディレクトリー。まだ無ければ作る。
    fn built(
        sources: &str,
        name: &str,
        files: &[&str],
        build: fn(&Path, &Path) -> Result<()>,
    ) -> Result<PathBuf> {
        let store =
            PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?).join(name);
        let built = store.join(format!("{:016x}", source_hash(sources)?));
        // 作ったときのファイルの一覧。必ずあるファイルだけでは、辞書の一部などが消えても気づかないので、すべて確認する。
        let manifest = built.with_extension("files");
        let complete = || {
            files.iter().all(|file| built.join(file).is_file())
                && fs::read_to_string(&manifest)
                    .is_ok_and(|listed| listed.lines().all(|file| built.join(file).is_file()))
        };
        if complete() {
            return Ok(built);
        }
        fs::create_dir_all(&store)?;
        // ほかの target のビルドが同時に始めたら、終わるのを待ってその結果を使う
        let lock = fs::File::create(store.join("lock"))?;
        lock.lock()?;
        if complete() {
            return Ok(built);
        }
        // 一部が消えたものは再生成する
        let _ = fs::remove_file(&manifest);
        if built.exists() {
            fs::remove_dir_all(&built)?;
        }
        // 中間ファイルは数 GB になることがあるので、成功したら消す。失敗したときは残し、次に続きから始める。丸ごと消すので、
        // このスクリプトだけが使う所に置く（target の中だと、別の `--target-dir` の出力と重なることがある）。
        let work = store.join("work");
        let out = work.join("out");
        fs::create_dir_all(&out)?;
        build(&work, &out)?;
        // 途中で止まっても不完全なものを残さないよう、揃えてから名前を変える
        let partial = built.with_extension("partial");
        copy(&out, &partial)?;
        fs::rename(&partial, &built)?;
        // 一覧は最後に書く。書く前に止まれば、次のビルドで再生成する。
        let mut listed = Vec::new();
        list(&built, Path::new(""), &mut listed)?;
        fs::write(&manifest, listed.join("\n"))?;
        if let Err(e) = fs::remove_dir_all(&work) {
            println!("cargo:warning=cannot delete {}: {e}", work.display());
        }
        Ok(built)
    }

    /// ディレクトリーの内容を写し、写したものの最も新しい更新日時を返す。実行中のアプリが使っているファイルは上書きできないので、
    /// 同じものは写さない（更新日時は保たれる）。
    pub fn copy(from: &Path, to: &Path) -> Result<SystemTime> {
        fs::create_dir_all(to)?;
        let mut newest = SystemTime::UNIX_EPOCH;
        for entry in fs::read_dir(from)? {
            let (from, to) = (entry?.path(), to);
            let to = to.join(from.file_name().ok_or("no file name")?);
            if from.is_dir() {
                newest = newest.max(copy(&from, &to)?);
                continue;
            }
            let modified = fs::metadata(&from).and_then(|m| m.modified())?;
            newest = newest.max(modified);
            if fs::metadata(&to).and_then(|m| m.modified()).ok() != Some(modified) {
                fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
            }
            // 削除されたら再コピーする
            println!("cargo:rerun-if-changed={}", to.display());
        }
        Ok(newest)
    }

    /// `dir` の下のファイルを、`dir` からの相対パスで `files` に足す。
    fn list(dir: &Path, relative: &Path, files: &mut Vec<String>) -> Result<()> {
        for entry in fs::read_dir(dir.join(relative))? {
            let entry = entry?;
            let path = relative.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                list(dir, &path, files)?;
            } else {
                files.push(path.to_str().ok_or("the path is not UTF-8")?.into());
            }
        }
        Ok(())
    }

    /// ディレクトリーの内容のハッシュ（FNV-1a）。Rust のバージョンが変わっても同じ値になるよう、標準ライブラリーのものは使わない。
    fn source_hash(dir: &str) -> Result<u64> {
        let mut files: Vec<_> = fs::read_dir(dir)?
            .map(|e| e.map(|e| e.path()))
            .collect::<std::result::Result<_, _>>()?;
        files.sort();
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for file in files {
            for byte in fs::read(file)? {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        Ok(hash)
    }

    pub fn mozc(work: &Path, out: &Path) -> Result<()> {
        let log = work.join("build.log");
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
            .args([work, out])
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output)
            .status()?;
        if !status.success() {
            return Err(format!("{status}, see {}", log.display()).into());
        }
        Ok(())
    }

    /// Git for Windows の bash。PATH の `bash` は WSL のものかもしれないので、git の場所から探す。
    fn git_bash() -> Result<PathBuf> {
        let git = Command::new("git").arg("--exec-path").output()?;
        let path = String::from_utf8(git.stdout)?;
        Path::new(path.trim())
            .ancestors()
            .map(|p| p.join("bin/bash.exe"))
            .find(|p| p.exists())
            .ok_or_else(|| "Git for Windows (bash.exe) was not found".into())
    }
}
