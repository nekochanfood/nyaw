//! 動きの責務の検査の本体。このクレートを使うワークスペースも、`#[path]` で読み込んで自分のクレートを検査する。

use std::{
    fs,
    path::{Path, PathBuf},
};

/// 手書きのイージング（`powi(3)`）を含むファイル。
pub fn handwritten_easing(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for src in sources(root) {
        visit(&src, &mut found);
    }
    found
}

/// `root` の下の、`animation` 以外の全クレートの `src`。入れ子のクレート（`subsystems/vr` など）も含む。
pub fn sources(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            // vendor/ は上流のコードなので対象にしない
            if !path.is_dir() || e.file_name() == "target" || e.file_name() == "vendor" {
                continue;
            }
            if e.file_name() != "src" {
                walk(&path, found);
            } else if !dir.ends_with("animation") {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    walk(root, &mut found);
    found
}

fn visit(dir: &Path, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() {
            visit(&path, found);
        } else if path.extension().is_some_and(|x| x == "rs")
            && fs::read_to_string(&path).is_ok_and(|s| s.contains("powi(3)"))
        {
            found.push(path.display().to_string());
        }
    }
}

/// 動きを止める設定（`animation::set_reduced`）を迂回する書き方を、`animation` 以外の製品のコードから検出する。
/// テスト（`tests.rs`、`tests/`、`#[cfg(test)]` 以降）は対象外。
/// - 動きの長さを自分で割らない（`/ duration_ms … as f32`）。`Motion::progress` / `animation::progress` を使う。
/// - `Transition::go` に `true` を直書きしない。`design::drive::animated(cx)` か、`Panel::animates()` の値を渡す。
/// - 部品が `Motion` の有無で遷移の可否を決めない。`design::drive::animated(cx)` を使う。
pub fn bypassed_reduced_setting(root: &Path) -> Vec<String> {
    // `Motion`（再描画の窓口）を直接見てよいのは、窓口の実装とフレームループだけ。
    const MAY_SEE_MOTION: [&str; 2] = ["requests/src/drive.rs", "panels/src/run.rs"];
    let mut found = Vec::new();
    for src in sources(root) {
        product_sources(&src, &mut |path, source| {
            let path = path.replace('\\', "/");
            for (n, line) in source.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                let divides =
                    code.contains('/') && code.contains("duration_ms") && code.contains("as f32");
                let literal = code.contains(".go(") && code.trim_end().ends_with(", true);");
                let motion = code.contains("has_global::<")
                    && code.contains("Motion>")
                    && !MAY_SEE_MOTION.iter().any(|f| path.ends_with(f));
                if divides || literal || motion {
                    found.push(format!("{path}:{}: {}", n + 1, line.trim()));
                }
            }
        });
    }
    found
}

/// `dir` 以下の製品の `.rs` を、`#[cfg(test)]` の手前までの内容で渡す。
fn product_sources(dir: &Path, f: &mut impl FnMut(&str, &str)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                product_sources(&path, f);
            }
        } else if path.extension().is_some_and(|x| x == "rs")
            && name != "tests.rs"
            && let Ok(source) = fs::read_to_string(&path)
        {
            let product = source.split("#[cfg(test)]").next().unwrap_or("");
            f(&path.display().to_string(), product);
        }
    }
}
