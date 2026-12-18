//! Windows の変換エンジンを、実行ファイルの配置先（`target/<profile>`）に置く。`cargo build` だけで変換できるようになる。
//!
//! - `panther-mozc.exe`（日本語）: mozc のソースからビルドする（`mozc/build.sh`。10〜20 分）。`PANTHER_SKIP_MOZC` があれば作らない。
//! - `panther-ime/`（中国語と韓国語）: librime と libhangul から作る（`engines/build.rs`。数分）。`PANTHER_SKIP_IME` があれば作らない。
//!
//! どちらも、ソースのディレクトリの内容ごとに 1 度だけ作り、`%LOCALAPPDATA%` に保持する（target・worktree ごとには作らない）。
//! 作れないか置けなくても `cargo build` は停止しない（前に置いたものがあればそれを使い、無ければその変換エンジンが一覧に出ない）。
//! 置けなかったとき（実行中で上書きできないなど）は、次の `cargo build` で置き直す。
//! 中間ファイルを分ける `build.build-dir`（`CARGO_BUILD_BUILD_DIR`）では置き場が分からないため、配置しない。
//! その場合は `%LOCALAPPDATA%` に保持したものを、手で実行ファイルの隣に置く。

#[cfg(windows)]
#[path = "engines/build.rs"]
mod engines;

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
}

#[cfg(not(windows))]
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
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

    /// `sources` から `build`（作業ディレクトリと出力先を受け取る）で作った変換エンジン `name` を、配置先の `to` に置く。
    /// `files` は、作ったものに必ずあるファイル。これか、作ったときにあったファイルのどれかが欠けていれば作り直す。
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

    /// 作った変換エンジンのあるディレクトリ。まだ無ければ作る。
    fn built(
        sources: &str,
        name: &str,
        files: &[&str],
        build: fn(&Path, &Path) -> Result<()>,
    ) -> Result<PathBuf> {
        let store =
            PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?).join(name);
        let built = store.join(format!("{:016x}", source_hash(sources)?));
        // 作ったときのファイルの一覧。必ずあるファイルだけでは、辞書の一部などが消えても気づかないので、すべて確かめる。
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
        // 一部が消えたものは作り直す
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
        // 一覧は最後に書く。書く前に止まれば、次のビルドで作り直す。
        let mut listed = Vec::new();
        list(&built, Path::new(""), &mut listed)?;
        fs::write(&manifest, listed.join("\n"))?;
        if let Err(e) = fs::remove_dir_all(&work) {
            println!("cargo:warning=cannot delete {}: {e}", work.display());
        }
        Ok(built)
    }

    /// ディレクトリの中身を写し、写したものの最も新しい更新日時を返す。実行中のアプリが使っているファイルは上書きできないので、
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

    /// ディレクトリの内容のハッシュ（FNV-1a）。Rust の版が変わっても同じ値になるよう、標準ライブラリのものは使わない。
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
