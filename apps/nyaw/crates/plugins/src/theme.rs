//! プラグインのテーマ（`themes/<ID>.toml`）。役割の色（tokens.json の名前）をダークとライトごとに上書きする。書かなかった
//! 役割は組み込みの色のまま。読み込みのときに、組み込みのテーマと同じコントラストの規則で検査し、満たさなければ読み込みを
//! 失敗にする（理由は一覧に出す）。

use design::{Mode, Theme};

/// 1 つのプラグインが持てるテーマの数と、テーマの ID と名前の長さ（バイト）。
const MAX_THEMES: usize = 16;
const MAX_ID: usize = 64;
const MAX_NAME: usize = 256;

/// プラグインのテーマ。
#[derive(Debug, Clone, PartialEq)]
pub struct PluginTheme {
    /// プラグインの中での ID（ファイルの名前。英小文字、数字、ハイフン）。
    pub id: String,
    /// 選ぶ画面に出す名前。
    pub name: String,
    /// ダークとライトの役割の色。
    pub colors: [Theme; 2],
}

/// プラグインのファイル `files` のうち、`themes/` の直下の `.toml` をテーマとして読む（ID の順）。
pub(crate) fn read(files: &[(String, Vec<u8>)]) -> Result<Vec<PluginTheme>, String> {
    let mut themes = Vec::new();
    for (path, bytes) in files {
        let Some(id) = path
            .strip_prefix("themes/")
            .and_then(|p| p.strip_suffix(".toml"))
        else {
            continue;
        };
        let valid = !id.is_empty()
            && id.len() <= MAX_ID
            && (id.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !valid {
            return Err(format!(
                "{path}: the theme id must be 1 to {MAX_ID} lowercase letters, digits or hyphens"
            ));
        }
        if themes.len() >= MAX_THEMES {
            return Err(format!("too many themes (at most {MAX_THEMES})"));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8"))?;
        themes.push(parse(id, text).map_err(|e| format!("{path}: {e}"))?);
    }
    themes.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(themes)
}

fn parse(id: &str, text: &str) -> Result<PluginTheme, String> {
    let table: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut name = None;
    let mut colors = [Theme::DARK, Theme::LIGHT];
    for (key, value) in &table {
        match (key.as_str(), value) {
            ("name", toml::Value::String(s)) if !s.is_empty() && s.len() <= MAX_NAME => {
                name = Some(s.clone())
            }
            ("name", _) => return Err(format!("name must be a string of 1 to {MAX_NAME} bytes")),
            ("dark" | "light", toml::Value::Table(roles)) => {
                let at = usize::from(key == "light");
                let mut set = Vec::new();
                for (role, color) in roles {
                    let color = color
                        .as_str()
                        .and_then(hex)
                        .ok_or_else(|| format!("{key}.{role}: the color must be \"#rrggbb\""))?;
                    set.push((role.as_str(), color));
                }
                colors[at] = colors[at]
                    .with_roles(set)
                    .map_err(|e| format!("{key}: {e}"))?;
            }
            _ => return Err(format!("unknown key {key:?}")),
        }
    }
    for (mode, at) in [(Mode::Dark, 0), (Mode::Light, 1)] {
        let label = if at == 0 { "dark" } else { "light" };
        colors[at]
            .check(mode)
            .map_err(|e| format!("{label}: {e}"))?;
    }
    Ok(PluginTheme {
        id: id.to_string(),
        name: name.ok_or("name is required")?,
        colors,
    })
}

/// `#rrggbb` の色（不透明）。
fn hex(s: &str) -> Option<u32> {
    let digits = s.strip_prefix('#').filter(|d| d.len() == 6)?;
    u32::from_str_radix(digits, 16)
        .ok()
        .map(|rgb| rgb << 8 | 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
        (list.iter())
            .map(|(p, t)| (p.to_string(), t.as_bytes().to_vec()))
            .collect()
    }

    #[test]
    fn reads_themes_and_keeps_unlisted_roles() {
        let themes = read(&files(&[
            ("init.luau", ""),
            (
                "themes/ocean.toml",
                "name = \"Ocean\"\n[dark]\nbackground = \"#0a1420\"\n",
            ),
        ]))
        .unwrap();
        assert_eq!(themes.len(), 1);
        let ocean = &themes[0];
        assert_eq!((ocean.id.as_str(), ocean.name.as_str()), ("ocean", "Ocean"));
        assert_eq!(ocean.colors[0].background, 0x0a1420ff);
        assert_eq!(ocean.colors[0].card, Theme::DARK.card);
        assert_eq!(ocean.colors[1], Theme::LIGHT);
    }

    /// 例のプラグインのテーマは、コントラストの規則を満たす。
    #[test]
    fn the_example_theme_passes_the_checks() {
        let text = include_str!("../../../plugins/examples/ocean-theme/themes/ocean.toml");
        let themes = read(&files(&[("themes/ocean.toml", text)])).unwrap();
        assert_eq!(themes[0].name, "Ocean");
    }

    #[test]
    fn rejects_bad_themes() {
        let error = |path: &str, text: &str| read(&files(&[(path, text)])).unwrap_err();
        assert!(error("themes/Ocean.toml", "name = \"x\"").contains("theme id"));
        assert!(error("themes/a.toml", "").contains("name is required"));
        assert!(error("themes/a.toml", "name = \"x\"\nmood = 1").contains("unknown key"));
        assert!(
            error("themes/a.toml", "name = \"x\"\n[dark]\nnope = \"#000000\"")
                .contains("unknown color role")
        );
        assert!(
            error("themes/a.toml", "name = \"x\"\n[dark]\ncard = \"black\"").contains("#rrggbb")
        );
        // 読めない色の組み合わせ（文字と同じ色の地）は、コントラストの規則で拒む。
        let same = format!(
            "name = \"x\"\n[light]\ncard = \"#{:06x}\"",
            Theme::LIGHT.neutral_text >> 8
        );
        let e = error("themes/a.toml", &same);
        assert!(
            e.starts_with("themes/a.toml: light: ") && e.contains("neutral-text on card"),
            "{e}"
        );
    }
}
