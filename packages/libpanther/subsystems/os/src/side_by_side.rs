//! Windows の起動先。固定の実行ファイルと同じ名前でビルドごとに配置する。
use std::path::{Path, PathBuf};

pub fn versions(exe: &Path) -> PathBuf {
    let mut dir = exe.file_stem().unwrap_or_default().to_os_string();
    dir.push("-versions");
    exe.with_file_name(dir)
}

pub fn launcher(exe: PathBuf) -> PathBuf {
    if let Some(build) = exe.parent()
        && build
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.parse::<u32>().is_ok())
        && let Some(dir) = build.parent()
        && let (Some(root), Some(name)) = (dir.parent(), exe.file_name())
        && dir == versions(&root.join(name))
    {
        return root.join(name);
    }
    exe
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_path_is_stable_for_different_apps() {
        for name in ["Viewer.exe", "Studio beta.exe"] {
            let root = Path::new("apps").join(name);
            let child = versions(&root).join("42").join(name);
            assert_eq!(launcher(child), root);
            assert_eq!(launcher(root.clone()), root);
            let other = versions(&root).join("42").join("helper.exe");
            assert_eq!(launcher(other.clone()), other);
        }
    }
}
