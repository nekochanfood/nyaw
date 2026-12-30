//! プラグインのテーマ（`themes/<ID>.toml`）。nyaw の画面全体のテーマで、1つのファイルが1つのテーマになる。ファイルには
//! 名前、明暗、パーソナルカラーを使うか、グループ、役割の色（`tokens.json` の名前）を書く。省略した役割は明暗が同じ
//! 組み込みテーマの色になる。色の組み合わせは検査しない（配色はテーマ作者に委ねる）。ファイルの形式の
//! 誤り（未知の役割、色の書式など）のみを読み込み失敗にする。

mod shader;

use design::{
    Mode, Scheme,
    animation::{Curve, Ease, Motion},
};

#[cfg(windows)]
type CompiledShader = gpui_renderer_d3d11::Material;
#[cfg(target_os = "linux")]
type CompiledShader = gpui_renderer_wgpu::Material;

fn shader_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, CompiledShader>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, CompiledShader>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn cached_shader(source: &str) -> Option<CompiledShader> {
    shader_cache().lock().unwrap().get(source).cloned()
}

fn cache_shader(source: &str, shader: &CompiledShader) {
    let mut cache = shader_cache().lock().unwrap();
    if cache.len() >= 32 {
        cache.clear();
    }
    cache.insert(source.to_owned(), shader.clone());
}

/// ファイル走査と同じバックグラウンドスレッドで、テーマのシェーダーを事前にコンパイルする。
/// UI スレッドでの `theme::read` がコンパイル済みの結果を再利用するためのもの。失敗した分は
/// `read` が改めてコンパイルしてエラーとして報告するので、ここでは無視する。
pub(crate) fn warm_shaders(plugin_files: &[&[(String, Vec<u8>)]]) {
    for files in plugin_files {
        for (_, bytes) in files.iter().filter(|(p, _)| {
            p.starts_with("themes/") && p.ends_with(".toml") && p.matches('/').count() == 1
        }) {
            let Ok(text) = std::str::from_utf8(bytes) else {
                continue;
            };
            let Ok(table) = toml::from_str::<toml::Table>(text) else {
                continue;
            };
            let Some(shader_path) = table.get("shader").and_then(|v| v.as_str()) else {
                continue;
            };
            if !shader_path.starts_with("shaders/") || !shader_path.ends_with(".glsl") {
                continue;
            }
            let Some((_, glsl)) = files.iter().find(|(p, _)| p == shader_path) else {
                continue;
            };
            let Ok(source) = std::str::from_utf8(glsl) else {
                continue;
            };
            if cached_shader(source).is_some() {
                continue;
            }
            let mut effects = Effects::default();
            if shader::install(source, &mut effects).is_ok()
                && let Some(shader) = &effects.shader
            {
                cache_shader(source, shader);
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Effects {
    pub tooltip_frames: Vec<[f32; 3]>,
    pub curves: Vec<(Motion, Curve)>,
    #[cfg(windows)]
    pub shader: Option<gpui_renderer_d3d11::Material>,
    #[cfg(target_os = "linux")]
    pub shader: Option<gpui_renderer_wgpu::Material>,
}

impl gpui::Global for Effects {}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Surface {
    radius: Option<u8>,
    shadow: Option<(String, i8, u8)>,
    material: Option<u8>,
}

fn shadow_color(color: &str) -> Result<u32, String> {
    color
        .strip_prefix('#')
        .filter(|v| v.len() == 8 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|v| u32::from_str_radix(v, 16).ok())
        .ok_or_else(|| "shadow needs #rrggbbaa".into())
}

fn effects(
    table: &toml::Table,
    scheme: &mut Scheme,
    files: &[(String, Vec<u8>)],
) -> Result<Effects, String> {
    let mut effects = Effects::default();
    let shader = table
        .get("shader")
        .map(|v| v.as_str().ok_or("shader must be a string"))
        .transpose()?;
    if let Some(path) = shader {
        let (_, bytes) = files
            .iter()
            .find(|(p, _)| p == path && p.starts_with("shaders/") && p.ends_with(".glsl"))
            .ok_or("shader must name a bundled shaders/*.glsl file")?;
        let source = std::str::from_utf8(bytes).map_err(|_| "shader must be UTF-8")?;
        if let Some(cached) = cached_shader(source) {
            effects.shader = Some(cached);
        } else {
            shader::install(source, &mut effects).map_err(|e| format!("{path}: {e}"))?;
            if let Some(loaded) = &effects.shader {
                cache_shader(source, loaded);
            }
        }
    }
    if let Some(value) = table.get("caption_shadow") {
        let (color, offset): (String, i8) = value
            .clone()
            .try_into()
            .map_err(|e| format!("caption_shadow: {e}"))?;
        if offset.unsigned_abs() > 4 {
            return Err("caption_shadow exceeds 4px".into());
        }
        scheme.colors.surfaces.caption_shadow = Some((shadow_color(&color)?, offset));
    }
    let s = &mut scheme.colors.surfaces;
    let surfaces = table.get("surfaces");
    if let Some(items) = surfaces {
        let s = &mut *s;
        for (name, value) in items.as_table().ok_or("surfaces must be a table")? {
            let target = match name.as_str() {
                "panel" => &mut s.panel,
                "sidebar" => &mut s.sidebar,
                "sidebar_divider" => &mut s.sidebar_divider,
                "row" => &mut s.row,
                "heading" => &mut s.heading,
                "tooltip" => &mut s.tooltip,
                "card" => &mut s.card,
                "button" => &mut s.button,
                "icon" => &mut s.icon,
                "track" => &mut s.track,
                "knob" => &mut s.knob,
                "dialog" => &mut s.dialog,
                "deck" => &mut s.deck,
                "key" => &mut s.key,
                "field" => &mut s.field,
                "search" => &mut s.search,
                "secondary" => &mut s.secondary,
                _ => return Err(format!("unknown surface {name}")),
            };
            let style: Surface = value
                .clone()
                .try_into()
                .map_err(|e| format!("{name}: {e}"))?;
            if style.material.is_some() && shader.is_none() {
                return Err(format!("{name}: material requires shader"));
            }
            target.material = style.material;
            target.radius = style.radius;
            if let Some((color, offset, blur)) = style.shadow {
                let code = shadow_color(&color)?;
                if offset.unsigned_abs() > 32 || blur > 32 {
                    return Err("shadow exceeds 32px".into());
                }
                target.shadow = Some((code, offset, blur));
            }
        }
    }
    if surfaces.and_then(|v| v.get("dialog")).is_none() {
        s.dialog = s.card;
    }
    if surfaces.and_then(|v| v.get("deck")).is_none() {
        s.deck = s.card;
    }
    if let Some(items) = table.get("motion") {
        for (name, value) in items.as_table().ok_or("motion must be a table")? {
            let kind = Motion::named(name).ok_or_else(|| format!("unknown motion {name}"))?;
            let (ms, x, y, u, v): (u64, f32, f32, f32, f32) = value
                .clone()
                .try_into()
                .map_err(|e| format!("{name}: {e}"))?;
            if !(1..=5000).contains(&ms)
                || ![x, u].iter().all(|a| (0.0..=1.0).contains(a))
                || ![y, v].iter().all(|a| (-0.5..=1.5).contains(a))
            {
                return Err(format!("invalid motion {name}"));
            }
            effects
                .curves
                .push((kind, Curve::new(ms, Ease::Bezier(x, y, u, v))));
        }
    }
    if let Some(frames) = table.get("tooltip_frames") {
        effects.tooltip_frames = frames
            .clone()
            .try_into()
            .map_err(|e| format!("tooltip_frames: {e}"))?;
        let frames = &effects.tooltip_frames;
        if !(2..=120).contains(&frames.len())
            || frames.last() != Some(&[1., 1., 1.])
            || frames.iter().any(|[w, h, a]| {
                !(0.5..=1.1).contains(w) || !(0.5..=1.1).contains(h) || !(0.0..=1.0).contains(a)
            })
        {
            return Err("invalid tooltip_frames".into());
        }
    }
    Ok(effects)
}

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
    pub(crate) effects: Effects,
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
        themes.extend(parse(id, text, files).map_err(|e| format!("{path}: {e}"))?);
        ids.push(id);
    }
    themes.sort_by(|a, b| a.id.cmp(&b.id));
    // 以前の形式のファイルが出す `<ID>-light` は、同じ名前のファイルと重なりうる。
    themes.dedup_by(|a, b| a.id == b.id);
    Ok(themes)
}

/// ファイル1つを読む。以前の形式（`[dark]` と `[light]` に色を書く）なら、ダーク（`<ID>`）とライト（`<ID>-light`）の
/// 2つのテーマになる。
fn parse(id: &str, text: &str, files: &[(String, Vec<u8>)]) -> Result<Vec<PluginTheme>, String> {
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
        &[
            "name",
            "group",
            "mode",
            "personal_color",
            "surfaces",
            "caption_shadow",
            "motion",
            "tooltip_frames",
            "shader",
            "colors",
        ]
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
                effects: Effects::default(),
                scheme: scheme(Mode::Dark, "dark", false)?,
            },
            PluginTheme {
                id: format!("{id}-light"),
                name: format!("{name} Light"),
                group: None,
                effects: Effects::default(),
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
    let mut scheme = scheme(mode, "colors", personal_color)?;
    let effects = effects(&table, &mut scheme, files)?;
    Ok(vec![PluginTheme {
        id: id.to_string(),
        name,
        group: string("group")?,
        scheme,
        effects,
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
            if role == "sidebar" && color.as_str() == Some("transparent") {
                return Ok((role.as_str(), 0));
            }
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
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/extras/theme");
        kernel::subsystems::os::read_tree(std::path::Path::new(dir), crate::SIZE_LIMIT).unwrap()
    }

    /// 同梱のテーマは、すべて読み込めて、すべての役割の色を自分で書いている（組み込みの色で補わない）。
    #[test]
    fn the_bundled_themes_define_every_role() {
        let files = theme_pack();
        let themes = read(&files).unwrap();
        assert_eq!(themes.len(), 31);
        for theme in themes {
            if theme.id == "aqua-glass" {
                assert_eq!(theme.scheme.colors.surfaces.icon.radius, None);
                assert_eq!(theme.scheme.colors.surfaces.button.radius, None);
                assert_eq!(
                    theme.scheme.colors.surfaces.caption_shadow,
                    Some((0xffffffee, 1))
                );
                assert!(theme.effects.curves.is_empty());
                assert!(theme.scheme.personal_color);
                let red = theme.scheme.with(design::Accent::PRESETS[3].1);
                assert_eq!(red.surfaces.sidebar.radius, Some(56));
                assert_eq!(red.surfaces.sidebar_divider.material, Some(13));
                assert_eq!(red.surfaces.search.material, Some(10));
                assert_eq!(red.surfaces.deck.accent, red.accent_solid);
                assert_eq!(red.surfaces.key.accent, red.accent_solid);
                assert_ne!(red.surfaces.key.accent, theme.scheme.colors.accent_solid);
                #[cfg(windows)]
                assert!(theme.effects.shader.is_some());
                assert_eq!(theme.scheme.colors.surfaces.row.material, Some(15));
            } else {
                assert_eq!(theme.scheme.colors.surfaces.search.material, None);
                assert_eq!(theme.scheme.colors.surfaces.row.material, None);
            }
        }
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
                let role =
                    if role == "sidebar" && table["colors"][role].as_str() == Some("transparent") {
                        "background"
                    } else {
                        role
                    };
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
        assert!(dark("[motion]\nEnter = [0, 0.0, 0.0, 1.0, 1.0]").contains("invalid motion"));
        assert!(dark("[surfaces.icon]\nmaterial = 1").contains("requires shader"));
        assert!(dark("shader = 'missing.glsl'").contains("bundled"));
        assert!(dark("mood = 1").contains("unknown key"));
        assert!(dark("caption_shadow = [\"#ffffffee\", 5]").contains("4px"));
        assert!(dark("personal_color = 1").contains("true or false"));
        assert!(dark("[colors]\nnope = \"#000000\"").contains("unknown color role"));
        assert!(dark("[colors]\ncard = \"black\"").contains("#rrggbb"));
        assert!(dark("[colors]\ncard = \"#+12345\"").contains("#rrggbb"));
        let former = "name = \"x\"\n[dark]\nnope = \"#000000\"";
        assert!(error("themes/a.toml", former).contains("unknown color role"));
    }
}
