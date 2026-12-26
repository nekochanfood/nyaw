//! Noto Animated Emoji（<https://googlefonts.github.io/noto-emoji-animation/>）の入手。既定の 20 個は同梱し、ほかは配布元から
//! 読む。通信と読み込みは、呼んだスレッドを止める。

use std::sync::Arc;

use design::lottie::Animation;

const CATALOG: &str = "https://googlefonts.github.io/noto-emoji-animation/data/api.json";
const FILES: &str = "https://fonts.gstatic.com/s/e/notoemoji/latest";

macro_rules! bundled {
    ($($code:literal),+ $(,)?) => {
        /// 同梱する絵文字のコードポイントと Lottie。
        pub const BUNDLED: &[(&str, &str)] =
            &[$(($code, include_str!(concat!("../../assets/lottie/", $code, ".json")))),+];
    };
}
bundled![
    "1f416",
    "1f422",
    "1f425",
    "1f41f",
    "1f980",
    "1f43e",
    "1f349",
    "1f373",
    "1f381",
    "1f3c0",
    "1f50b",
    "1fa8f",
    "1fabb",
    "1f337",
    "2744_fe0f",
    "26c5",
    "2604_fe0f",
    "1f32a_fe0f",
    "1f335",
    "1f331",
];

/// 一覧の 1 件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub code: String,
    pub name: String,
}

/// 配布元の一覧を読む。
pub fn catalog() -> Result<Vec<Entry>, String> {
    parse_catalog(&get(CATALOG)?)
}

fn parse_catalog(json: &str) -> Result<Vec<Entry>, String> {
    let root: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let icons = root["icons"].as_array().ok_or("the catalog has no icons")?;
    Ok(icons
        .iter()
        .filter_map(|icon| {
            let code = icon["codepoint"].as_str()?;
            // URL に入れるので、コードポイントの形のものだけを使う
            let valid = |c: char| c.is_ascii_hexdigit() || c == '_';
            if code.is_empty() || !code.chars().all(valid) {
                return None;
            }
            let name = icon["tags"][0].as_str().unwrap_or(code);
            Some(Entry {
                code: code.to_owned(),
                name: name.trim_matches(':').to_owned(),
            })
        })
        .collect())
}

/// `code` の絵文字を読む。
pub fn load(code: &str) -> Result<Arc<Animation>, String> {
    let bundled = BUNDLED.iter().find(|(c, _)| *c == code);
    let anim = match bundled {
        Some((_, json)) => Animation::from_json(json),
        None => Animation::from_json(&get(&format!("{FILES}/{code}/lottie.json"))?),
    };
    anim.map(Arc::new).map_err(|e| e.to_string())
}

fn get(url: &str) -> Result<String, String> {
    let response = net::http(&net::Request {
        method: "GET".into(),
        url: url.into(),
        headers: Vec::new(),
        body: Vec::new(),
    })?;
    if response.status != 200 {
        return Err(format!("HTTP {}", response.status));
    }
    String::from_utf8(response.body).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_file_loads_and_draws() {
        for (code, _) in BUNDLED {
            let anim = load(code).unwrap_or_else(|e| panic!("{code}: {e}"));
            // 途中のどこかでは、必ず何かが見える
            let seen = (0..8).any(|n| {
                let at = anim.in_point + (anim.out_point - anim.in_point) * f64::from(n) / 8.;
                let drawn = anim.render(at, 32, 32).unwrap();
                drawn.pixels().iter().any(|p| p.alpha() > 0)
            });
            assert!(seen, "{code}");
        }
    }

    #[test]
    fn the_catalog_keeps_only_code_points() {
        let json = r#"{"icons":[
            {"codepoint":"1f416","tags":[":pig:"]},
            {"codepoint":"2744_fe0f","tags":[]},
            {"codepoint":"../x","tags":[":bad:"]}]}"#;
        let entries = parse_catalog(json).unwrap();
        let names: Vec<_> = entries.iter().map(|e| (&*e.code, &*e.name)).collect();
        assert_eq!(names, [("1f416", "pig"), ("2744_fe0f", "2744_fe0f")]);
        assert!(parse_catalog("{}").is_err());
    }
}
