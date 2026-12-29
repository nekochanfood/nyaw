//! `cargo nyaw <cargo の引数>`: cargo をそのまま呼ぶ。次の2つの指定だけは、cargo に渡す前に置き換える。
//!
//! - `--features-exclude="A;B"`: nyaw の `default` のフィーチャーから A と B を外したものを指定して呼ぶ（cargo には、既定の
//!   フィーチャーを一部だけ外す指定が無い）。
//! - `--bundle-plugins="A;B"`: 同梱するプラグインのパスを、環境変数で `plugins` のビルドスクリプトに渡す。

use std::path::Path;
use std::process::{Command, ExitCode};

use serde_json::Value;

const FLAG: &str = "--features-exclude=";
const BUNDLE: &str = "--bundle-plugins=";
/// 同梱するプラグインの絶対パス（`;` 区切り）を渡す環境変数。`plugins` の `build.rs` が読む。
const BUNDLE_VAR: &str = "NYAW_BUNDLED_PLUGINS";

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect();
    match run(args) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<u8, String> {
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    let (args, bundle) = bundled(args, &here)?;
    let mut cargo = cargo();
    cargo.args(expand(args, features)?);
    if let Some(paths) = bundle {
        cargo.env(BUNDLE_VAR, paths);
    }
    let status = cargo.status().map_err(|e| e.to_string())?;
    Ok(status.code().map_or(1, |code| code as u8))
}

fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// nyaw の `[features]`（名前から、有効にするものの一覧を引く）。
fn features() -> Result<Value, String> {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../Cargo.toml");
    let output = cargo()
        .args(["metadata", "--no-deps", "--format-version=1"])
        .args(["--manifest-path", manifest])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().into());
    }
    let metadata: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    metadata["packages"]
        .as_array()
        .and_then(|all| all.iter().find(|p| p["name"] == "nyaw"))
        .map(|p| p["features"].clone())
        .ok_or_else(|| "the package nyaw was not found".into())
}

/// 引数から [`BUNDLE`] を抜き出し、残りの引数と、[`BUNDLE_VAR`] の値を返す（指定が無ければ `None`。値が空なら、何も同梱しない）。
/// パスは `here` から読んで絶対パスにする。`--` の後ろは、起動するアプリの引数なので見ない。
fn bundled(args: Vec<String>, here: &Path) -> Result<(Vec<String>, Option<String>), String> {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let (own, rest) = args.split_at(end);
    let (flags, mut own): (Vec<_>, Vec<_>) =
        own.iter().cloned().partition(|a| a.starts_with(BUNDLE));
    own.extend_from_slice(rest);
    if flags.is_empty() {
        return Ok((own, None));
    }
    let paths = flags.iter().flat_map(|f| f[BUNDLE.len()..].split(';'));
    let paths = paths.map(str::trim).filter(|p| !p.is_empty());
    let paths = paths.map(|p| {
        let full = std::path::absolute(here.join(p)).map_err(|e| format!("`{p}`: {e}"))?;
        if !full.is_dir() {
            return Err(format!("`{p}` is not a folder ({})", full.display()));
        }
        let full = full.to_str().ok_or_else(|| format!("`{p}` is not UTF-8"))?;
        Ok(full.to_string())
    });
    Ok((
        own,
        Some(paths.collect::<Result<Vec<_>, String>>()?.join(";")),
    ))
}

/// 引数の中の [`FLAG`] を、cargo の引数に置き換える。`--` の後ろは、起動するアプリの引数なので見ない。
fn expand(
    args: Vec<String>,
    features: impl FnOnce() -> Result<Value, String>,
) -> Result<Vec<String>, String> {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let (own, rest) = args.split_at(end);
    let (flags, mut own): (Vec<_>, Vec<_>) = own.iter().cloned().partition(|a| a.starts_with(FLAG));
    if !flags.is_empty() {
        // cargo は明示した `--features` を `--no-default-features` があっても有効にするので、外したものが戻りうる。
        if let Some(enabling) = own.iter().find(|a| enables_features(a)) {
            return Err(format!(
                "`{enabling}` cannot be combined with `--features-exclude` (it could enable an excluded feature)"
            ));
        }
        let excluded: Vec<&str> = flags
            .iter()
            .flat_map(|flag| flag[FLAG.len()..].split(';'))
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .collect();
        let features = features()?;
        let kept = keep(&features, &excluded)?;
        own.push("--no-default-features".into());
        if !kept.is_empty() {
            own.push(format!("--features={}", kept.join(",")));
        }
    }
    own.extend_from_slice(rest);
    Ok(own)
}

/// cargo のフィーチャーを有効にする指定（`--features`、`-F`、`--all-features`）。
fn enables_features(arg: &str) -> bool {
    arg == "--all-features"
        || arg == "--features"
        || arg.starts_with("--features=")
        || arg.starts_with("-F")
}

/// `default` から `excluded` を外した残り。外したはずの機能が配布物に入らないよう、`default` に無い名前（書き間違い）と、
/// 残りのフィーチャーが有効にしてしまうものは、エラーにする。
fn keep<'a>(features: &'a Value, excluded: &[&str]) -> Result<Vec<&'a str>, String> {
    let enables = |name: &str| -> Vec<&'a str> {
        let list = features[name].as_array();
        list.into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    };
    let default = enables("default");
    if let Some(unknown) = excluded.iter().find(|name| !default.contains(name)) {
        return Err(format!(
            "`{unknown}` is not in the default features of nyaw ({})",
            default.join(", ")
        ));
    }
    let kept: Vec<&str> = default
        .into_iter()
        .filter(|name| !excluded.contains(name))
        .collect();
    let mut enabled = kept.clone();
    let mut next = 0;
    while let Some(&name) = enabled.get(next) {
        next += 1;
        for other in enables(name) {
            if excluded.contains(&other) {
                return Err(format!("`{other}` is still enabled by `{name}`"));
            }
            if !enabled.contains(&other) {
                enabled.push(other);
            }
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expanded(args: &[&str]) -> Result<Vec<String>, String> {
        let features = serde_json::json!({
            "default": ["a", "b", "c", "all"],
            "a": ["kernel/a"],
            "b": [],
            "c": [],
            "all": ["group"],
            "group": ["c"],
        });
        expand(args.iter().map(|a| a.to_string()).collect(), || {
            Ok(features)
        })
    }

    #[test]
    fn excluded_features_are_left_out() {
        assert_eq!(
            expanded(&["build", "--features-exclude=a; b;", "--release"]).unwrap(),
            [
                "build",
                "--release",
                "--no-default-features",
                "--features=c,all"
            ]
        );
        assert_eq!(
            expanded(&["run", "--features-exclude=a;b;c;all", "--", "--novr"]).unwrap(),
            ["run", "--no-default-features", "--", "--novr"]
        );
    }

    /// 指定が無ければ、引数を変えない。`--` の後ろはアプリの引数なので触らない。
    #[test]
    fn other_arguments_are_passed_through() {
        let args = ["run", "--release", "--", "--features-exclude=a"];
        assert_eq!(expanded(&args).unwrap(), args);
    }

    /// 同梱するプラグインのパスは、呼んだ場所から読んだ絶対パスにして渡し、cargo の引数からは除く。無いフォルダーはエラーにする。
    #[test]
    fn bundled_plugins_are_passed_as_absolute_paths() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let run = |args: &[&str]| bundled(args.iter().map(|a| a.to_string()).collect(), here);
        let (args, paths) = run(&["run", "--bundle-plugins=src; ../studio;", "--", "-x"]).unwrap();
        assert_eq!(args, ["run", "--", "-x"]);
        let paths = paths.unwrap();
        let paths: Vec<_> = paths.split(';').map(Path::new).collect();
        assert_eq!(paths.len(), 2);
        assert!(paths.iter().all(|p| p.is_absolute() && p.is_dir()));
        assert!(paths[0].ends_with("features/src"), "{paths:?}");

        assert_eq!(
            run(&["build", "--bundle-plugins="]).unwrap().1,
            Some(String::new())
        );
        let rest = ["run", "--", "--bundle-plugins=src"];
        assert_eq!(run(&rest).unwrap(), (rest.map(String::from).to_vec(), None));
        assert!(
            run(&["build", "--bundle-plugins=typo"])
                .unwrap_err()
                .contains("typo")
        );
    }

    /// 書き間違いと、ほかのフィーチャーから有効になるものは、外れたことにしない。
    #[test]
    fn features_that_would_stay_are_rejected() {
        assert!(expanded(&["build", "--features-exclude=typo"]).is_err());
        let error = expanded(&["build", "--features-exclude=c"]).unwrap_err();
        assert!(error.contains("enabled by `group`"), "{error}");
    }

    /// cargo は明示したフィーチャーを `--no-default-features` でも有効にするので、外す指定とは一緒に使わせない。
    #[test]
    fn explicit_features_are_rejected() {
        for enabling in [
            &["--features=a"][..],
            &["--features", "a"],
            &["-F", "a"],
            &["-Fa"],
            &["--all-features"],
        ] {
            let mut args = vec!["build", "--features-exclude=a"];
            args.extend_from_slice(enabling);
            let error = expanded(&args).unwrap_err();
            assert!(error.contains("cannot be combined"), "{error}");
        }
        // 外す指定が無ければ、cargo にそのまま渡す。
        assert_eq!(
            expanded(&["build", "--features=a"]).unwrap(),
            ["build", "--features=a"]
        );
        // `--` の後ろはアプリの引数なので見ない。
        assert!(expanded(&["run", "--features-exclude=a", "--", "--all-features"]).is_ok());
    }
}
