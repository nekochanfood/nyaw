//! Windows の変換エンジンを、実行ファイルの配置先（`target/<profile>`）に置く。`cargo build` だけで変換できるようになる。
//!
//! - `panther-mozc.exe`（日本語）: mozc のソースからビルドする（`mozc/build.sh`。10〜20 分）。`PANTHER_SKIP_MOZC` があれば作らない。
//! - `panther-ime/`（中国語と韓国語）: librime と libhangul から作る（`engines/build.rs`。数分）。`PANTHER_SKIP_IME` があれば作らない。
//!
//! どちらも、ソースのディレクトリの内容ごとに 1 度だけ作り、`%LOCALAPPDATA%` に保持する（target・worktree ごとには作らない）。
//! 作れなくても `cargo build` は停止しない（その変換エンジンが一覧に出ない）。

#[cfg(windows)]
#[path = "engines/build.rs"]
mod engines;

#[cfg(windows)]
fn main() {
    use windows::{mozc, place};
    println!("cargo:rerun-if-changed=build.rs");
    place("PANTHER_SKIP_MOZC", "mozc", "panther-mozc", "", mozc);
    place(
        "PANTHER_SKIP_IME",
        "engines",
        "panther-ime",
        "panther-ime",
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
    };

    pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

    /// `sources` から `build`（作業ディレクトリと出力先を受け取る）で作った変換エンジン `name` を、配置先の `to` に置く。
    pub fn place(
        skip: &str,
        sources: &str,
        name: &str,
        to: &str,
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
            let target = bin.parent().ok_or("no target directory")?;
            copy(&built(target, sources, name, build)?, &bin.join(to))
        };
        if let Err(e) = placed() {
            println!(
                "cargo:warning=the input engine {name} was not built ({e}); its languages are unavailable. \
                 Retry with `cargo clean -p ime`, or set {skip}=1 to stop trying"
            );
        }
    }

    /// 作った変換エンジンのあるディレクトリ。まだ無ければ作る。
    fn built(
        target: &Path,
        sources: &str,
        name: &str,
        build: fn(&Path, &Path) -> Result<()>,
    ) -> Result<PathBuf> {
        let store =
            PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?).join(name);
        let built = store.join(format!("{:016x}", source_hash(sources)?));
        if built.exists() {
            return Ok(built);
        }
        fs::create_dir_all(&store)?;
        // ほかの target のビルドが同時に始めたら、終わるのを待ってその結果を使う
        let lock = fs::File::create(store.join("lock"))?;
        lock.lock()?;
        if built.exists() {
            return Ok(built);
        }
        // 中間ファイルは数 GB になることがあるので、target に置き、成功したら消す。失敗したときは残し、次に続きから始める。
        let work = target.join(sources);
        let out = work.join("out");
        fs::create_dir_all(&out)?;
        build(&work, &out)?;
        // 途中で止まっても不完全なものを残さないよう、揃えてから名前を変える
        let partial = built.with_extension("partial");
        copy(&out, &partial)?;
        fs::rename(&partial, &built)?;
        if let Err(e) = fs::remove_dir_all(&work) {
            println!("cargo:warning=cannot delete {}: {e}", work.display());
        }
        Ok(built)
    }

    /// ディレクトリの中身を写す。実行中のアプリが使っているファイルは上書きできないので、同じものは写さない（更新日時は保たれる）。
    pub fn copy(from: &Path, to: &Path) -> Result<()> {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let (from, to) = (entry?.path(), to);
            let to = to.join(from.file_name().ok_or("no file name")?);
            if from.is_dir() {
                copy(&from, &to)?;
                continue;
            }
            let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
            if modified(&from) != modified(&to) {
                fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
            }
            // 削除されたら再コピーする
            println!("cargo:rerun-if-changed={}", to.display());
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
