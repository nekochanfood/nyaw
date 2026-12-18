//! `panther-ime/` を作る（`../build.rs` が呼ぶ）。
//!
//! librime は配布されている DLL を使い、libhangul は `main.cc` と一緒にビルドする。Rime の辞書は、利用者の PC で初回に作ると
//! 変換できるまで待たせるので、ここで作る。

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::windows::{Result, copy};

/// 配布物の URL と SHA-256。版を上げるときは、両方と THIRDPARTY.txt を直す。
const RIME: (&str, &str) = (
    "https://github.com/rime/librime/releases/download/1.18.0/rime-1.18.0-Windows-msvc-x64.7z",
    "a10f0adabbe4aff889ce9555f9ebea9857d2ce565e25246efe9c9d878d3cbad7",
);
/// 簡体字と繁体字の変換の辞書（OpenCC）を使う。
const RIME_DEPS: (&str, &str) = (
    "https://github.com/rime/librime/releases/download/1.18.0/rime-deps-1.18.0-Windows-msvc-x64.7z",
    "902c07599443ac77b45247e8f08e336c4fb2fcad0f6705c894f717d9cdedd547",
);
const HANGUL: (&str, &str) = (
    "https://github.com/libhangul/libhangul/releases/download/libhangul-0.2.0/libhangul-0.2.0.tar.gz",
    "ea04e6a0cf4840a2a3b5641c1761068c78691036db839d0838f4e7a6553a5120",
);
/// Rime の入力方式と辞書のリポジトリ（`github.com/rime`）と、そのコミット。
const DATA: [(&str, &str); 8] = [
    ("rime-prelude", "f84155789a78912f7b7dada7549618a7146345b7"),
    ("rime-essay", "231c194e114d0cdd33cb8efb436d31faac55b8bc"),
    (
        "rime-pinyin-simp",
        "615f87326eb3a03bc529c1e0c63b2f6bd30fa456",
    ),
    ("rime-bopomofo", "03edcf12bc5bcabf79a876eefc849943e8323eda"),
    (
        "rime-terra-pinyin",
        "9883eb491ee51be286767c48999a47b6749fdba6",
    ),
    ("rime-cangjie", "09f8650c378229eeeb720f8e4a00eccb36175382"),
    // 拼音と筆画は、読みの分からない字を引くのに使う。
    (
        "rime-luna-pinyin",
        "f37b542c8cc41e79682e5e3040154ce6e3f17ff8",
    ),
    ("rime-stroke", "f82e1d854e8bed022a743e6bbdeb798b6193ce07"),
];

pub fn build(work: &Path, out: &Path) -> Result<()> {
    let sources = Path::new("engines");
    let rime = fetch(work, "rime.7z", RIME.0, Some(RIME.1))?.join("dist");
    let deps = fetch(work, "rime-deps.7z", RIME_DEPS.0, Some(RIME_DEPS.1))?;
    let hangul = fetch(work, "hangul.tar.gz", HANGUL.0, Some(HANGUL.1))?.join("libhangul-0.2.0");

    // 辞書のビルド。rime_deployer は、隣の rime.dll を使う。
    let shared = work.join("shared");
    fs::create_dir_all(&shared)?;
    for (name, commit) in DATA {
        // 内容はコミットで決まるので、ハッシュは確かめない。
        let url = format!("https://codeload.github.com/rime/{name}/tar.gz/{commit}");
        let data = fetch(work, &format!("{name}.tar.gz"), &url, None)?;
        for entry in fs::read_dir(data.join(format!("{name}-{commit}")))? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "yaml" || e == "txt") {
                fs::copy(&path, shared.join(path.file_name().ok_or("no file name")?))?;
            }
        }
    }
    for entry in fs::read_dir(sources)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "yaml") {
            fs::copy(&path, shared.join(path.file_name().ok_or("no file name")?))?;
        }
    }
    let deployer = rime.join("bin/rime_deployer.exe");
    fs::copy(rime.join("lib/rime.dll"), rime.join("bin/rime.dll"))?;
    let (user, built) = (work.join("user"), out.join("rime/build"));
    fs::create_dir_all(&user)?;
    run(Command::new(deployer)
        .arg("--build")
        .args([&user, &shared, &built]))?;
    for schema in [
        "pinyin_simp",
        "pinyin_simp_fuzzy",
        "pinyin_simp_t9",
        "pinyin_simp_fuzzy_t9",
        "bopomofo_tw",
        "cangjie5",
    ] {
        let file = built.join(format!("{schema}.prism.bin"));
        if !file.exists() {
            return Err(format!("{} was not built", file.display()).into());
        }
    }
    copy(&deps.join("share/opencc"), &out.join("rime/opencc"))?;

    let compiler = cc::Build::new()
        .cpp(true)
        .std("c++17")
        .static_crt(true)
        .opt_level(2)
        .debug(false)
        .cargo_output(false)
        .try_get_compiler()?;
    let c = [
        "hangulctype.c",
        "hangulinputcontext.c",
        "hangulkeyboard.c",
        "hanja.c",
    ];
    let option = |name: &str, path: &Path| format!("{name}{}", path.display());
    // 末尾の区切りは、出力先がディレクトリであることを示す。
    let objects = option("/Fo", &work.join(""));
    run(compiler
        .to_command()
        .args(["/nologo", "/utf-8"])
        .arg(option("/I", &rime.join("include")))
        .arg(option("/I", &hangul.join("hangul")))
        .arg(sources.join("main.cc"))
        .args(c.map(|file| hangul.join("hangul").join(file)))
        .arg(objects)
        .arg(option("/Fe", &out.join("panther-ime.exe")))
        .args(["/link", "/MANIFEST:EMBED"])
        .arg(option(
            "/MANIFESTINPUT:",
            &sources.join("panther-ime.manifest"),
        )))?;
    for (from, to) in [
        (rime.join("lib/rime.dll"), "rime.dll"),
        (hangul.join("data/hanja/hanja.txt"), "hanja.txt"),
        (sources.join("THIRDPARTY.txt"), "THIRDPARTY.txt"),
    ] {
        fs::copy(from, out.join(to))?;
    }
    // リンカーが作る、配布しないファイル。
    for extra in ["panther-ime.lib", "panther-ime.exp"] {
        let _ = fs::remove_file(out.join(extra));
    }
    Ok(())
}

/// 配布物を `work` にダウンロードし、展開したディレクトリを返す。前に展開していれば、それを使う。版を上げたら取り直すよう、
/// URL と SHA-256 ごとに分けて置く（失敗した作業ディレクトリを続きから使うときも、前の版を使わない）。
fn fetch(work: &Path, name: &str, url: &str, sha256: Option<&str>) -> Result<PathBuf> {
    let key = format!("{url} {}", sha256.unwrap_or_default())
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    let name = format!("{key:016x}-{name}");
    let (file, dir) = (work.join(&name), work.join(format!("{name}.d")));
    if dir.exists() {
        return Ok(dir);
    }
    // curl.exe、tar.exe（7z も読める bsdtar）、certutil.exe は、Windows 10 以降に入っている。Command は PATH より System32 を先に探す。
    run(Command::new("curl")
        .args(["-fsSL", "--retry", "3", "--connect-timeout", "30", "-o"])
        .arg(&file)
        .arg(url))?;
    if let Some(expected) = sha256 {
        let hash = run(Command::new("certutil")
            .arg("-hashfile")
            .arg(&file)
            .arg("SHA256"))?;
        if !hash.contains(expected) {
            return Err(format!("{url} does not match its SHA-256").into());
        }
    }
    let partial = work.join(format!("{name}.partial"));
    let _ = fs::remove_dir_all(&partial);
    fs::create_dir_all(&partial)?;
    run(Command::new("tar")
        .arg("-xf")
        .arg(&file)
        .arg("-C")
        .arg(&partial))?;
    fs::rename(&partial, &dir)?;
    Ok(dir)
}

/// 実行して、標準出力を返す。失敗したら、出力を添えた `Err` にする。
fn run(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|e| format!("{name}: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        let all = format!("{text}{errors}");
        // 警告は 1 行しか出せない。
        let last: Vec<_> = all.lines().rev().take(5).collect();
        let last: Vec<_> = last.into_iter().rev().collect();
        return Err(format!("{name}: {}: {}", output.status, last.join(" / ")).into());
    }
    Ok(text)
}
