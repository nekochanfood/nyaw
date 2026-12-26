//! 同梱した Noto Animated Emoji（<https://googlefonts.github.io/noto-emoji-animation/>。`assets/lottie`）を読む。

use std::io::{Cursor, Read};
use std::sync::{Arc, LazyLock};

use design::lottie::Animation;
use zip::ZipArchive;

/// 既定で並べる絵文字のコードポイント。
pub const DEFAULTS: [&str; 20] = [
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

/// 目録を読んだ書庫。複製しても、中身と目録は共有される。
static ARCHIVE: LazyLock<ZipArchive<Cursor<&'static [u8]>>> = LazyLock::new(|| {
    let bytes: &[u8] = include_bytes!("../../assets/lottie/noto.zip");
    ZipArchive::new(Cursor::new(bytes)).expect("the bundled archive is readable")
});

/// 一覧の 1 件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub code: String,
    pub name: String,
}

/// 全件の一覧。
pub fn catalog() -> Vec<Entry> {
    let index = read("index.tsv").expect("the bundled archive has an index");
    index
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(code, name)| Entry {
            code: code.to_owned(),
            name: name.to_owned(),
        })
        .collect()
}

/// `code` の絵文字を読む。展開と読み込みに数ミリ秒かかるので、バックグラウンドスレッドで呼ぶ。
pub fn load(code: &str) -> Result<Arc<Animation>, String> {
    let json = read(&format!("{code}.json"))?;
    Animation::from_json(&json)
        .map(Arc::new)
        .map_err(|e| e.to_string())
}

fn read(name: &str) -> Result<String, String> {
    let mut archive = ARCHIVE.clone();
    let mut file = archive.by_name(name).map_err(|e| e.to_string())?;
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(|e| e.to_string())?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_draws_something() {
        for code in DEFAULTS {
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

    /// 一覧の全件が書庫にあり、対応していない機能を使う 3 件のほかは読める。
    #[test]
    fn the_whole_catalog_loads_except_known_gaps() {
        let entries = catalog();
        assert_eq!(entries.len(), 879);
        let failed: Vec<_> = (entries.iter())
            .filter(|e| load(&e.code).is_err())
            .map(|e| e.code.as_str())
            .collect();
        assert_eq!(failed, ["1f4bb", "1f48e", "1f48d"]);
    }
}
