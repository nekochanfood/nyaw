//! 同梱するプラグインをビルド時に集める（`build.rs` だけが使う。ここに置くのはテストのため）。
// ビルド時にファイルを読むため、OS の機能の制限（clippy.toml）を外す（アプリには含まれない）。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::manifest::Manifest;

/// 同梱する1つのプラグイン。
#[derive(Debug, PartialEq)]
pub struct Bundled {
    pub id: String,
    /// ディレクトリー内の相対パス（区切りは `/`）と、ファイルの場所。
    pub files: Vec<(String, PathBuf)>,
}

/// `paths` のプラグインを、並べた順に集める。`plugin.toml` があるディレクトリーは1つのプラグインとし、無ければ、その直下で
/// `plugin.toml` のあるディレクトリーをすべて（名前の順に）集める。宣言の誤り、ID の重複、プラグインが1つも無いパスはエラーにする。
pub fn collect(paths: &[PathBuf]) -> Result<Vec<Bundled>, String> {
    let mut found: Vec<Bundled> = Vec::new();
    for path in paths {
        for dir in plugins(path)? {
            let at = |e: &dyn std::fmt::Display| format!("{}: {e}", dir.display());
            let text = fs::read_to_string(dir.join("plugin.toml")).map_err(|e| at(&e))?;
            let id = Manifest::parse(&text, true).map_err(|e| at(&e))?.id;
            if found.iter().any(|p| p.id == id) {
                return Err(at(&format!("the plugin {id} is bundled twice")));
            }
            let mut files = Vec::new();
            walk(&dir, "", &mut files).map_err(|e| at(&e))?;
            files.sort();
            found.push(Bundled { id, files });
        }
    }
    Ok(found)
}

fn plugins(path: &Path) -> Result<Vec<PathBuf>, String> {
    let is_plugin = |dir: &Path| dir.join("plugin.toml").is_file();
    // 相対パスは、ビルドスクリプトの作業ディレクトリーから読んで、意図と違うものを拾いかねない。
    if !path.is_absolute() {
        return Err(format!("{}: the path must be absolute", path.display()));
    }
    if is_plugin(path) {
        return Ok(vec![path.to_path_buf()]);
    }
    let entries = fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let entries = entries.collect::<Result<Vec<_>, _>>();
    let entries = entries.map_err(|e| format!("{}: {e}", path.display()))?;
    let mut dirs: Vec<PathBuf> = entries.iter().map(|e| e.path()).collect();
    dirs.retain(|dir| is_plugin(dir));
    dirs.sort();
    if dirs.is_empty() {
        return Err(format!("{}: no plugin.toml here", path.display()));
    }
    Ok(dirs)
}

/// `dir` の下のファイルを集める。`.git` のように `.` で始まるものと、シンボリックリンクは含めない（読み込むときと同じく、
/// ディレクトリーの外のファイルを取り込まない）。
fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = (name.to_str()).ok_or_else(|| std::io::Error::other("a name is not UTF-8"))?;
        if name.starts_with('.') {
            continue;
        }
        let (kind, inside) = (entry.file_type()?, format!("{prefix}{name}"));
        if kind.is_dir() {
            walk(&entry.path(), &format!("{inside}/"), out)?;
        } else if kind.is_file() {
            out.push((inside, entry.path()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一時ディレクトリー（落とすと消す）。
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = format!("nyaw-bundle-{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(dir);
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn plugin(&self, dir: &str, id: &str) {
            let text = format!("id = \"{id}\"\nname = \"x\"\nversion = \"1\"\napi = 1\n");
            self.write(&format!("{dir}/plugin.toml"), &text);
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn ids(found: &[Bundled]) -> Vec<&str> {
        found.iter().map(|p| p.id.as_str()).collect()
    }

    /// プラグインのディレクトリーでも、プラグインを並べたディレクトリーでも指定でき、指定した順に並ぶ。
    #[test]
    fn takes_plugins_and_folders_of_plugins() {
        let t = Temp::new("paths");
        t.plugin("many/b", "com.example.b");
        t.plugin("many/a", "com.example.a");
        t.write("many/README.md", "not a plugin");
        t.plugin("one", "com.example.one");
        t.write("one/init.luau", "");
        t.write("one/locales/en.toml", "");
        t.write("one/.git/config", "");
        let found = collect(&[t.0.join("one"), t.0.join("many")]).unwrap();
        assert_eq!(
            ids(&found),
            ["com.example.one", "com.example.a", "com.example.b"]
        );
        let names: Vec<_> = found[0].files.iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["init.luau", "locales/en.toml", "plugin.toml"]);
        assert_eq!(collect(&[]), Ok(Vec::new()), "何も同梱しない");
    }

    /// 書き間違いや壊れた宣言は、起動してからではなく、ビルドで失敗させる。
    #[test]
    fn mistakes_fail_the_build() {
        let t = Temp::new("mistakes");
        let error = |paths: &[&str]| {
            let paths: Vec<_> = paths.iter().map(|p| t.0.join(p)).collect();
            collect(&paths).unwrap_err()
        };
        t.plugin("a", "com.example.same");
        t.plugin("b", "com.example.same");
        t.plugin("bad", "Not An ID");
        t.write("empty/README.md", "");
        assert!(error(&["a", "b"]).contains("bundled twice"));
        assert!(error(&["bad"]).contains("Not An ID"));
        assert!(error(&["empty"]).contains("no plugin.toml"));
        assert!(error(&["missing"]).contains("missing"));
        let relative = collect(&[PathBuf::from("a")]).unwrap_err();
        assert!(relative.contains("absolute"), "{relative}");
    }
}
