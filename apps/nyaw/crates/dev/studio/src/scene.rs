//! パネルの並びの書き出し（`scene`）と、見えているパネルの一覧（`panels`）。

use std::fmt::Write as _;
use std::path::Path;

use crate::roles::Roles;
use crate::{Image, Panels};

/// 指す前に見えていたパネル `before` に、指して初めて出た役割のパネルを足す（はめたばかりの画面のナビゲーションバー
/// は、指して初めて出る）。前からある役割のパネルと、写さないもの（レーザー、カーソル）は足さない。
pub fn with_hovered(before: &[u64], after: &Panels, roles: &Roles) -> Vec<u64> {
    let shown = |id: &u64| after.get(id).filter(|p| p.shown());
    let mut ids = before.to_vec();
    let mut seen: Vec<&str> = before
        .iter()
        .filter_map(|id| roles.of(shown(id)?))
        .collect();
    for (id, panel) in after.iter().filter(|(_, p)| p.shown()) {
        if let Some(role) = roles.of(panel)
            && !seen.contains(&role)
        {
            seen.push(role);
            ids.push(*id);
        }
    }
    ids
}

/// 見えているパネルの一覧（キー、役割、幅、ピクセル数）。役割のルールを書く手がかり。
pub fn describe(panels: &Panels, roles: &Roles) -> String {
    let mut out = String::new();
    for p in panels.values().filter(|p| p.shown()) {
        let size = p.texture.as_ref().map(|t| [t.width, t.height]);
        let role = roles.of(p).unwrap_or("-");
        let _ = writeln!(
            out,
            "{} role={role} width={}m pixels={size:?} sort={}",
            p.key, p.width_m, p.sort
        );
    }
    out
}

fn resolve_output_dir(dir: &Path) -> Result<std::path::PathBuf, String> {
    if dir.exists() {
        return std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()));
    }
    let abs = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .join(dir)
    };
    let mut normalized = std::path::PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if matches!(
                    normalized.components().next_back(),
                    Some(std::path::Component::Normal(_))
                ) {
                    normalized.pop();
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    if normalized.exists() {
        return std::fs::canonicalize(&normalized).map_err(|e| format!("{}: {e}", dir.display()));
    }
    Ok(normalized)
}

/// 見えているパネルを `dir` に書き出す: 配置（`scene.json`。長さはメートル）と、`images` の役割の画像（可逆の WebP。`frames` の
/// うち、パネルの画像を `density` 倍で描画したもの）。書き出した役割を返す。
pub fn write(
    dir: &Path,
    panels: &Panels,
    roles: &Roles,
    images: &[String],
    frames: &[Image],
    density: u32,
) -> Result<Vec<String>, String> {
    let dir_buf = resolve_output_dir(dir)?;
    let dir = dir_buf.as_path();
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", dir.display());
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| fail(&e))?;
    }
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("scene");
    let pid = std::process::id();
    let parent = dir.parent().unwrap_or_else(|| Path::new("."));
    let stage = parent.join(format!(".{name}.tmp-{pid}"));
    let backup = parent.join(format!(".{name}.bak-{pid}"));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| fail(&e))?;
    let build = (|| -> Result<Vec<String>, String> {
        let mut entries = Vec::new();
        let mut written: Vec<String> = Vec::new();
        for panel in panels.values().filter(|p| p.shown()) {
            let (Some(role), Some(texture), Some(height)) =
                (roles.of(panel), &panel.texture, panel.height())
            else {
                continue;
            };
            if written.iter().any(|r| r == role) {
                return Err(fail(&format!("two panels are {role}")));
            }
            written.push(role.into());
            if images.iter().any(|p| p == role) {
                let sharp = crate::image::sharp_of(frames, texture, density)
                    .ok_or_else(|| fail(&format!("{role}: no window was drawn at {density}x")))?;
                crate::media::lossless(sharp, &stage.join(format!("{role}.webp")))?;
            }
            let (p, o) = (panel.position, panel.orientation);
            // ウェブサイトの整形（`oxfmt`）と同じ形: キーを1行ずつ、配列は1行に
            entries.push(format!(
                "  {{\n    \"role\": \"{role}\",\n    \"width\": {},\n    \"height\": {height},\n    \
                 \"position\": [{}, {}, {}],\n    \"orientation\": [{}, {}, {}, {}],\n    \"sort\": {}\n  }}",
                panel.width_m, p.x, p.y, p.z, o.x, o.y, o.z, o.w, panel.sort
            ));
        }
        if let Some(missing) = images.iter().find(|r| !written.contains(r)) {
            return Err(fail(&format!("no {missing} is shown")));
        }
        let json = format!("[\n{}\n]\n", entries.join(",\n"));
        std::fs::write(stage.join("scene.json"), json).map_err(|e| fail(&e))?;
        Ok(written)
    })();
    let written = match build {
        Ok(written) => written,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&stage);
            return Err(err);
        }
    };
    let _ = std::fs::remove_dir_all(&backup);
    let had_dir = dir.exists();
    if had_dir && let Err(e) = std::fs::rename(dir, &backup) {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(fail(&e));
    }
    if let Err(e) = std::fs::rename(&stage, dir) {
        if had_dir {
            let _ = std::fs::rename(&backup, dir);
        }
        let _ = std::fs::remove_dir_all(&stage);
        return Err(fail(&e));
    }
    if had_dir {
        let _ = std::fs::remove_dir_all(&backup);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glam::Vec3;

    use super::*;
    use crate::Panel;

    fn panel(key: &str, width_m: f32, px: (u32, u32)) -> Panel {
        Panel {
            key: key.into(),
            width_m,
            position: Vec3::new(0.0, -0.5, -1.0),
            texture: Some(Arc::new(Image::filled(px.0, px.1, [1, 2, 3, 255]))),
            ..Panel::default()
        }
    }

    fn app() -> Panels {
        Panels::from([
            (0, panel("app.panel.0", 0.112, (448, 448))),
            (1, panel("app.panel.13", 1.024, (1024, 118))),
            (2, panel("app.panel.15", 1.365, (1920, 1080))),
            (3, panel("app.os-cursor.Right", 0.04, (512, 512))),
        ])
    }

    #[test]
    fn hovering_adds_only_new_roles() {
        let roles = Roles::new(&[]);
        let mut after = app();
        after.insert(4, panel("app.panel.16", 0.36, (528, 118)));
        after.insert(5, panel("app.panel.17", 0.36, (528, 118)));
        // 指す前から見えていた画面と同じ役割のパネルは足さない
        after.insert(6, panel("app.panel.18", 1.2, (1280, 720)));
        assert_eq!(with_hovered(&[0, 1, 2], &after, &roles), [0, 1, 2, 4]);
        // 指す前のパネルが隠れたら、その役割の新しいパネルを足す
        after.get_mut(&2).unwrap().visible = false;
        assert_eq!(with_hovered(&[0, 1, 2], &after, &roles), [0, 1, 2, 4, 6]);
    }

    #[test]
    fn the_list_shows_keys_roles_and_sizes() {
        let text = describe(&app(), &Roles::new(&[]));
        assert!(text.contains("app.panel.13 role=dashboard width=1.024m pixels=Some([1024, 118])"));
        assert!(text.contains("app.os-cursor.Right role=-"));
        assert_eq!(text.lines().count(), 4);
    }

    #[test]
    fn scenes_are_written_with_sharp_images() {
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_err()
        {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let dir = std::env::temp_dir().join(format!("studio-scene-{}", std::process::id()));
        let roles = Roles::new(&[]);
        let frames = [Image::filled(2048, 236, [9, 9, 9, 255])];
        let png = ["dashboard".to_string()];
        let written = write(&dir, &app(), &roles, &png, &frames, 2).unwrap();
        assert_eq!(written, ["wrist", "dashboard", "screen"]);
        let json = std::fs::read_to_string(dir.join("scene.json")).unwrap();
        assert!(json.starts_with(
            "[\n  {\n    \"role\": \"wrist\",\n    \"width\": 0.112,\n    \"height\": 0.112,\n"
        ));
        assert!(json.contains(
            "    \"position\": [0, -0.5, -1],\n    \"orientation\": [0, 0, 0, 1],\n    \"sort\": 0\n  },\n  {\n"
        ));
        assert!(json.ends_with("    \"sort\": 0\n  }\n]\n"));
        let bar = crate::media::decode(&dir.join("dashboard.webp")).unwrap();
        assert_eq!((bar.width, bar.height), (2048, 236));
        assert!(!dir.join("screen.webp").exists());

        // 欲しい役割がない、2倍の画像がない、同じ役割が2つ
        let e = write(&dir, &app(), &roles, &["nav-bar".into()], &frames, 2).unwrap_err();
        assert!(e.contains("no nav-bar is shown"), "{e}");
        let e = write(&dir, &app(), &roles, &["screen".into()], &frames, 2).unwrap_err();
        assert!(e.contains("screen: no window"), "{e}");
        let mut two = app();
        two.insert(9, panel("app.panel.30", 1.2, (1280, 720)));
        let e = write(&dir, &two, &roles, &[], &frames, 2).unwrap_err();
        assert!(e.contains("two panels are screen"), "{e}");
        // 途中で失敗しても既存の scene.json と画像は残る
        assert!(dir.join("scene.json").is_file());
        assert!(dir.join("dashboard.webp").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
