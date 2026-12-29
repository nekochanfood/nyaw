//! プラグインのテーマ（`themes/<ID>.toml`）。nyaw の画面全体のテーマで、1つのファイルが1つのテーマになる。ファイルには
//! 名前、明暗、パーソナルカラーを使うか、グループ、役割の色（`tokens.json` の名前）を書く。省略した役割は明暗が同じ
//! 組み込みテーマの色になる。色の組み合わせは検査しない（配色はテーマ作者に委ねる）。ファイルの形式の
//! 誤り（未知の役割、色の書式など）のみを読み込み失敗にする。

use design::{Mode, Scheme};

/// 1つのプラグインが持てるテーマファイル数と、テーマ ID・名前（グループ名も含む）の長さ上限（バイト）。
const MAX_THEMES: usize = 32;
const MAX_ID: usize = 64;
const MAX_NAME: usize = 256;

/// プラグインのテーマ。
#[derive(Debug, Clone, PartialEq)]
pub struct PluginTheme {
    /// プラグインの中での ID（ファイルの名前。英小文字、数字、ハイフン）。
    pub id: String,
    /// 選ぶ画面に出す名前。
    pub name: String,
    /// グループ名。選択画面で同じグループのテーマを1つの見出しにまとめる。
    pub group: Option<String>,
    pub scheme: Scheme,
}

/// プラグインのファイル `files` のうち、`themes/` の直下の `.toml` をテーマとして読む（ID の順）。
pub(crate) fn read(files: &[(String, Vec<u8>)]) -> Result<Vec<PluginTheme>, String> {
    let mut themes = Vec::new();
    let mut ids: Vec<&str> = Vec::new();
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
        if ids.len() >= MAX_THEMES {
            return Err(format!("too many themes (at most {MAX_THEMES})"));
        }
        // パッケージ内で異なるエントリーが同じパスになり得るため、同じ ID は1つに限る。
        if ids.contains(&id) {
            return Err(format!("{path}: the theme id {id:?} is used twice"));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8"))?;
        themes.extend(parse(id, text).map_err(|e| format!("{path}: {e}"))?);
        ids.push(id);
    }
    themes.sort_by(|a, b| a.id.cmp(&b.id));
    // 以前の形式のファイルが出す `<ID>-light` は、同じ名前のファイルと重なりうる。
    themes.dedup_by(|a, b| a.id == b.id);
    Ok(themes)
}

/// ファイル1つを読む。以前の形式（`[dark]` と `[light]` に色を書く）なら、ダーク（`<ID>`）とライト（`<ID>-light`）の
/// 2つのテーマになる。
fn parse(id: &str, text: &str) -> Result<Vec<PluginTheme>, String> {
    let table: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
    let string = |key: &str| match table.get(key) {
        None => Ok(None),
        Some(toml::Value::String(s)) if !s.is_empty() && s.len() <= MAX_NAME => Ok(Some(s.clone())),
        Some(_) => Err(format!("{key} must be a string of 1 to {MAX_NAME} bytes")),
    };
    let former = table.contains_key("dark") || table.contains_key("light");
    let known: &[&str] = if former {
        &["name", "dark", "light"]
    } else {
        &["name", "group", "mode", "personal_color", "colors"]
    };
    if let Some(key) = table.keys().find(|k| !known.contains(&k.as_str())) {
        return Err(format!("unknown key {key:?}"));
    }
    let name = string("name")?.ok_or("name is required")?;
    let scheme = |mode, key, personal_color| {
        let base = Scheme::of(mode);
        let colors = base.colors.with_roles(roles(&table, key)?);
        Ok::<_, String>(Scheme {
            colors: colors.map_err(|e| format!("{key}: {e}"))?,
            personal_color,
            ..base
        })
    };
    if former {
        return Ok(vec![
            PluginTheme {
                id: id.to_string(),
                name: format!("{name} Dark"),
                group: None,
                scheme: scheme(Mode::Dark, "dark", false)?,
            },
            PluginTheme {
                id: format!("{id}-light"),
                name: format!("{name} Light"),
                group: None,
                scheme: scheme(Mode::Light, "light", false)?,
            },
        ]);
    }
    let mode = match string("mode")?.as_deref() {
        Some("dark") => Mode::Dark,
        Some("light") => Mode::Light,
        _ => return Err("mode must be \"dark\" or \"light\"".into()),
    };
    let personal_color = match table.get("personal_color") {
        None => false,
        Some(toml::Value::Boolean(b)) => *b,
        Some(_) => return Err("personal_color must be true or false".into()),
    };
    Ok(vec![PluginTheme {
        id: id.to_string(),
        name,
        group: string("group")?,
        scheme: scheme(mode, "colors", personal_color)?,
    }])
}

/// 表 `key` に書いた役割の色（表が無ければ空）。
fn roles<'a>(table: &'a toml::Table, key: &str) -> Result<Vec<(&'a str, u32)>, String> {
    let roles = match table.get(key) {
        None => return Ok(Vec::new()),
        Some(toml::Value::Table(roles)) => roles,
        Some(_) => return Err(format!("{key} must be a table")),
    };
    (roles.iter())
        .map(|(role, color)| {
            let color = color.as_str().and_then(hex);
            let color =
                color.ok_or_else(|| format!("{key}.{role}: the color must be \"#rrggbb\""))?;
            Ok((role.as_str(), color))
        })
        .collect()
}

/// `#rrggbb` の色（不透明）。
fn hex(s: &str) -> Option<u32> {
    let digits = (s.strip_prefix('#'))
        .filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))?;
    u32::from_str_radix(digits, 16)
        .ok()
        .map(|rgb| rgb << 8 | 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use design::Theme;

    fn files(list: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
        (list.iter())
            .map(|(p, t)| (p.to_string(), t.as_bytes().to_vec()))
            .collect()
    }

    #[test]
    fn reads_a_theme_and_keeps_unlisted_roles() {
        let text =
            "name = \"Paper\"\ngroup = \"Print\"\nmode = \"light\"\n[colors]\ncard = \"#0a1420\"";
        let themes = read(&files(&[("themes/paper.toml", text)])).unwrap();
        let [paper] = &themes[..] else {
            panic!("one theme: {themes:?}")
        };
        assert_eq!((paper.id.as_str(), paper.name.as_str()), ("paper", "Paper"));
        assert_eq!(paper.group.as_deref(), Some("Print"));
        let want = Theme {
            card: 0x0a1420ff,
            ..Theme::LIGHT
        };
        assert_eq!(paper.scheme.colors, want);
        assert_eq!(paper.scheme.mode, Mode::Light);
        // パーソナルカラーは、使うと書いたテーマだけが使う。
        assert!(!paper.scheme.personal_color);
        let text = text.replace("[colors]", "personal_color = true\n[colors]");
        let themes = read(&files(&[("themes/paper.toml", &text)])).unwrap();
        assert!(themes[0].scheme.personal_color);
    }

    /// 以前の形式（ダークとライトを1つのファイルに書く）は、2つのテーマになる。
    #[test]
    fn the_former_format_becomes_two_themes() {
        let text = "name = \"Ocean\"\n[dark]\nbackground = \"#0a1420\"\n";
        let themes = read(&files(&[("themes/ocean.toml", text)])).unwrap();
        let ids: Vec<_> = (themes.iter())
            .map(|t| (t.id.as_str(), t.name.as_str(), t.scheme.mode))
            .collect();
        let want = [
            ("ocean", "Ocean Dark", Mode::Dark),
            ("ocean-light", "Ocean Light", Mode::Light),
        ];
        assert_eq!(ids, want);
        assert_eq!(themes[0].scheme.colors.background, 0x0a1420ff);
        assert_eq!(themes[0].scheme.colors.card, Theme::DARK.card);
        assert_eq!(themes[1].scheme.colors, Theme::LIGHT);
    }

    /// 例のプラグインのテーマを読める。
    #[test]
    fn the_example_themes_can_be_read() {
        let dark = include_str!("../../../plugins/examples/ocean-theme/themes/ocean.toml");
        let light = include_str!("../../../plugins/examples/ocean-theme/themes/ocean-light.toml");
        let themes = read(&files(&[
            ("themes/ocean.toml", dark),
            ("themes/ocean-light.toml", light),
        ]));
        let modes: Vec<_> = (themes.unwrap().iter()).map(|t| t.scheme.mode).collect();
        assert_eq!(modes, [Mode::Dark, Mode::Light]);
    }

    /// 同梱のテーマのプラグインのファイル（何を同梱するビルドでも同じものを検査するよう、ディレクトリーから読む）。
    fn theme_pack() -> Vec<(String, Vec<u8>)> {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../plugins/bundled/theme-pack"
        );
        kernel::subsystems::os::read_tree(std::path::Path::new(dir), crate::SIZE_LIMIT).unwrap()
    }

    /// 同梱のテーマは、すべて読み込めて、すべての役割の色を自分で書いている（組み込みの色で補わない）。
    #[test]
    fn the_bundled_themes_define_every_role() {
        let files = theme_pack();
        assert_eq!(read(&files).unwrap().len(), 30);
        for (path, bytes) in files.iter().filter(|(p, _)| p.starts_with("themes/")) {
            let table: toml::Table = toml::from_str(std::str::from_utf8(bytes).unwrap()).unwrap();
            let colors = table["colors"].as_table().unwrap();
            for role in Theme::ROLES {
                assert!(colors.contains_key(*role), "{path}: {role} is missing");
            }
            assert!(table.contains_key("group"), "{path}");
        }
    }

    /// 同梱テーマは組み込みテーマと同じ規則（`tokens.json`）で判別できる。文字の下限は4.5まで緩める。元の配色のまま
    /// 使う色（`KEPT`）同士のペアは見ない。
    #[test]
    fn the_bundled_themes_are_legible() {
        const KEPT: [&str; 5] = [
            "background",
            "card",
            "sidebar",
            "accent-solid",
            "danger-solid",
        ];
        let tokens: serde_json::Value =
            serde_json::from_str(include_str!("../../design/tokens.json")).unwrap();
        let mut bad = Vec::new();
        for (path, bytes) in &theme_pack() {
            if !path.starts_with("themes/") {
                continue;
            }
            let table: toml::Table = toml::from_str(std::str::from_utf8(bytes).unwrap()).unwrap();
            let mode = table["mode"].as_str().unwrap();
            let color = |role: &str| {
                let hex = table["colors"][role].as_str().unwrap();
                u32::from_str_radix(&hex[1..], 16).unwrap() << 8 | 0xff
            };
            for kind in ["contrast", "surface", "distinct"] {
                for rule in tokens[kind].as_array().unwrap() {
                    let (fg, bg) = (rule["fg"].as_str().unwrap(), rule["bg"].as_str().unwrap());
                    // キーの背景は、背景がほぼ黒のテーマでは背景より暗くできない。
                    let kept = KEPT.contains(&fg) && KEPT.contains(&bg);
                    if kept || (fg, bg) == ("key-deck", "background") {
                        continue;
                    }
                    let min = rule["min"].as_f64().or_else(|| rule["min"][mode].as_f64());
                    let min = min.unwrap().min(4.5);
                    let got = f64::from(design::contrast(color(fg), color(bg)));
                    if got < min {
                        bad.push(format!("{path}: {fg} / {bg} {got:.2} < {min}"));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// 色の組み合わせは検査しない（文字と同じ色の背景でも読み込む）。
    #[test]
    fn colors_are_not_checked_for_contrast() {
        let same = format!(
            "name = \"x\"\nmode = \"light\"\n[colors]\ncard = \"#{:06x}\"",
            Theme::LIGHT.neutral_text >> 8
        );
        let themes = read(&files(&[("themes/a.toml", &same)])).unwrap();
        assert_eq!(themes[0].scheme.colors.card, Theme::LIGHT.neutral_text);
    }

    #[test]
    fn rejects_bad_themes() {
        let error = |path: &str, text: &str| read(&files(&[(path, text)])).unwrap_err();
        let dark = |rest: &str| {
            let text = format!("name = \"x\"\nmode = \"dark\"\n{rest}");
            error("themes/a.toml", &text)
        };
        assert!(error("themes/Ocean.toml", "name = \"x\"").contains("theme id"));
        assert!(error("themes/a.toml", "").contains("name is required"));
        assert!(error("themes/a.toml", "name = \"x\"").contains("mode must be"));
        let twice = read(&files(&[
            ("themes/a.toml", "name = \"A\"\nmode = \"dark\""),
            ("themes/a.toml", "name = \"B\"\nmode = \"dark\""),
        ]));
        assert!(twice.unwrap_err().contains("used twice"));
        assert!(dark("mood = 1").contains("unknown key"));
        assert!(dark("personal_color = 1").contains("true or false"));
        assert!(dark("[colors]\nnope = \"#000000\"").contains("unknown color role"));
        assert!(dark("[colors]\ncard = \"black\"").contains("#rrggbb"));
        assert!(dark("[colors]\ncard = \"#+12345\"").contains("#rrggbb"));
        let former = "name = \"x\"\n[dark]\nnope = \"#000000\"";
        assert!(error("themes/a.toml", former).contains("unknown color role"));
    }
}
