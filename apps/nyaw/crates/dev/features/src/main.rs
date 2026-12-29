//! `cargo nyaw <cargo の引数>`: cargo をそのまま呼ぶ。次の3つの指定だけは、cargo に渡す前に置き換える。
//!
//! - `--features-include="A;B"`: `default` に無い、明示したビルドにだけ含めるフィーチャーを足す。cargo の `--features` と違い、
//!   `--features-exclude` と一緒に使える。
//! - `--features-exclude="A;B"`: nyaw の `default` のフィーチャーから A と B を外したものを指定して呼ぶ（cargo には、既定の
//!   フィーチャーを一部だけ外す指定が無い）。
//! - `--bundle-plugins="A;B"`: 同梱するプラグインのパスを、環境変数で `plugins` のビルドスクリプトに渡す。

use std::path::Path;
use std::process::{Command, ExitCode};

use serde_json::Value;

const INCLUDE: &str = "--features-include=";
const EXCLUDE: &str = "--features-exclude=";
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

/// 引数から `flag` を抜き出し、`;` で区切った値を返す（指定が無ければ `None`）。`--` の後ろは、起動するアプリの引数なので見ない。
fn take(args: &mut Vec<String>, flag: &str) -> Option<Vec<String>> {
    let end = own_len(args);
    let flags: Vec<String> = args.extract_if(..end, |a| a.starts_with(flag)).collect();
    let values = flags.iter().flat_map(|f| f[flag.len()..].split(';'));
    let values = values.map(str::trim).filter(|v| !v.is_empty());
    let values = values.map(String::from).collect();
    (!flags.is_empty()).then_some(values)
}

/// cargo に渡す引数の数（`--` の手前まで）。
fn own_len(args: &[String]) -> usize {
    args.iter().position(|a| a == "--").unwrap_or(args.len())
}

/// 引数から [`BUNDLE`] を抜き出し、残りの引数と、[`BUNDLE_VAR`] の値を返す（指定が無ければ `None`。値が空なら、何も同梱しない）。
/// パスは `here` から読んで絶対パスにする。
fn bundled(mut args: Vec<String>, here: &Path) -> Result<(Vec<String>, Option<String>), String> {
    let Some(paths) = take(&mut args, BUNDLE) else {
        return Ok((args, None));
    };
    let paths = paths.iter().map(|p| {
        let full = std::path::absolute(here.join(p)).map_err(|e| format!("`{p}`: {e}"))?;
        if !full.is_dir() {
            return Err(format!("`{p}` is not a folder ({})", full.display()));
        }
        let full = full.to_str().ok_or_else(|| format!("`{p}` is not UTF-8"))?;
        Ok(full.to_string())
    });
    let paths = paths.collect::<Result<Vec<_>, String>>()?.join(";");
    Ok((args, Some(paths)))
}

/// 引数の中の [`INCLUDE`] と [`EXCLUDE`] を、cargo の引数に置き換える。
fn expand(
    mut args: Vec<String>,
    features: impl FnOnce() -> Result<Value, String>,
) -> Result<Vec<String>, String> {
    let mut enabled = take(&mut args, INCLUDE).unwrap_or_default();
    let excluded = take(&mut args, EXCLUDE);
    let end = own_len(&args);
    let mut own = Vec::new();
    if let Some(excluded) = excluded {
        // cargo は明示した `--features` を `--no-default-features` があっても有効にするので、外したものが戻りうる。
        if let Some(enabling) = args[..end].iter().find(|a| enables_features(a)) {
            return Err(format!(
                "`{enabling}` cannot be combined with `--features-exclude` (it could enable an excluded feature); \
                 use `--features-include` to add a feature"
            ));
        }
        enabled = select(&features()?, &excluded, enabled)?;
        own.push("--no-default-features".into());
    }
    if !enabled.is_empty() {
        own.push(format!("--features={}", enabled.join(",")));
    }
    args.splice(end..end, own);
    Ok(args)
}

/// cargo のフィーチャーを有効にする指定（`--features`、`-F`、`--all-features`）。
fn enables_features(arg: &str) -> bool {
    arg == "--all-features"
        || arg == "--features"
        || arg.starts_with("--features=")
        || arg.starts_with("-F")
}

/// `default` から `excluded` を外し、`included` を足したもの。外したはずの機能が配布物に入らないよう、nyaw に無い名前
/// （書き間違い）と、残りのフィーチャーや足したフィーチャーが有効にしてしまうものは、エラーにする。
fn select(
    features: &Value,
    excluded: &[String],
    included: Vec<String>,
) -> Result<Vec<String>, String> {
    let enables = |name: &str| -> Vec<String> {
        let list = features[name].as_array().into_iter().flatten();
        list.filter_map(Value::as_str).map(String::from).collect()
    };
    let default = enables("default");
    if let Some(unknown) = excluded.iter().find(|name| !default.contains(name)) {
        return Err(format!(
            "`{unknown}` is not in the default features of nyaw ({})",
            default.join(", ")
        ));
    }
    // `kernel/desktop-ime` のような依存のフィーチャーも、外したものを有効にしうるので、nyaw のフィーチャーだけを受け付ける。
    if let Some(unknown) = included
        .iter()
        .find(|name| features[name.as_str()].is_null())
    {
        return Err(format!("`{unknown}` is not a feature of nyaw"));
    }
    if let Some(both) = included.iter().find(|name| excluded.contains(name)) {
        return Err(format!("`{both}` is both included and excluded"));
    }
    let mut selected = default;
    selected.retain(|name| !excluded.contains(name));
    selected.extend(included);
    let mut enabled = selected.clone();
    let mut next = 0;
    while let Some(name) = enabled.get(next).cloned() {
        next += 1;
        for other in enables(&name) {
            if excluded.contains(&other) {
                return Err(format!("`{other}` is still enabled by `{name}`"));
            }
            if !enabled.contains(&other) {
                enabled.push(other);
            }
        }
    }
    Ok(selected)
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
            "extra": ["kernel/extra"],
            "extra-b": ["b"],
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

    /// 足す指定は、既定のフィーチャーを残したまま足す。外す指定があれば、残りと合わせて並べる。
    #[test]
    fn included_features_are_added() {
        assert_eq!(
            expanded(&["run", "--features-include=extra; extra-b", "--", "--novr"]).unwrap(),
            ["run", "--features=extra,extra-b", "--", "--novr"]
        );
        let both = ["build", "--features-include=extra", "--features-exclude=a"];
        assert_eq!(
            expanded(&both).unwrap(),
            ["build", "--no-default-features", "--features=b,c,all,extra"]
        );
    }

    /// 足したフィーチャーから、外したものが戻らないようにする。
    #[test]
    fn included_features_cannot_bring_back_an_excluded_one() {
        let error = |include: &str| {
            let include = format!("--features-include={include}");
            expanded(&["build", &include, "--features-exclude=b"]).unwrap_err()
        };
        assert!(error("extra-b").contains("enabled by `extra-b`"));
        assert!(error("b").contains("both included and excluded"));
        assert!(error("typo").contains("not a feature"));
        assert!(error("kernel/b").contains("not a feature"));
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
