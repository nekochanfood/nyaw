//! Phosphor アイコンのコード生成。icons/used.txt に書かれたアイコンとウェイトだけを埋め込む。
//! - アイコン: `icons::HEART` と書くための定数名（UPPER_SNAKE）。Phosphor に存在しない名前はビルドエラーとする。
//! - ウェイト: 小文字の名前。
//!
//! 一覧はソースで使われているものと一致させる（tests/icons.rs が検査し、書き直せる）。ここでソースを読むと、
//! どのクレートを変えてもこのクレートと、それに依存するすべてが作り直される。
//!
//! データは icons/<weight>.tsv（vendor.mjs が @phosphor-icons/core から生成）。
//! path の d は svgtypes で絶対座標の M / L / Q / C / Z に正規化する（相対・省略形・円弧は展開）。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::{fs, path::Path};

use svgtypes::{SimplePathSegment as S, SimplifyingPathParser};

const WEIGHTS: [&str; 6] = ["thin", "light", "regular", "bold", "fill", "duotone"];

pub fn generate(out_dir: &Path) {
    println!("cargo:rerun-if-changed=icons");
    let used = fs::read_to_string("icons/used.txt").expect("icons/used.txt の読み込みに失敗");
    let (weights, names): (BTreeSet<&str>, BTreeSet<&str>) = used
        .lines()
        .partition(|l| l.starts_with(|c: char| c.is_ascii_lowercase()));

    // weight → name → d のリスト（TSV から読み込んだパスデータ）
    let mut data: BTreeMap<&str, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for w in weights.iter().map(|w| {
        *WEIGHTS
            .iter()
            .find(|x| *x == w)
            .unwrap_or_else(|| panic!("未知のウェイト: {w}"))
    }) {
        let tsv = fs::read_to_string(format!("icons/{w}.tsv")).unwrap();
        let map = tsv
            .lines()
            .map(|l| {
                let mut it = l.split('\t');
                (
                    it.next().unwrap().to_string(),
                    it.map(String::from).collect(),
                )
            })
            .collect();
        data.insert(w, map);
    }

    let mut out = String::from("pub mod icons {\n    use crate::icon::{Icon, Layer, Seg::*};\n");
    let mut all = Vec::new();
    for name in &names {
        let kebab = name.to_lowercase().replace('_', "-");
        writeln!(
            out,
            "    pub static {name}: Icon = Icon {{ name: {kebab:?},"
        )
        .unwrap();
        for w in WEIGHTS {
            write!(out, "        {w}: &[").unwrap();
            if let Some(map) = data.get(w) {
                let ds = map.get(&kebab).unwrap_or_else(|| {
                    panic!("Phosphor に `{kebab}`（icons::{name}）が存在しない。綴りを確認すること")
                });
                for d in ds {
                    out += &layer(d);
                }
            }
            out += "],\n";
        }
        out += "    };\n";
        all.push(*name);
    }
    let list: Vec<String> = all.iter().map(|n| format!("&{n}")).collect();
    writeln!(
        out,
        "    /// ビルドに含まれているアイコン。\n    pub static ALL: &[&Icon] = &[{}];",
        list.join(", ")
    )
    .unwrap();
    let used: Vec<String> = weights.iter().map(|w| format!("{w:?}")).collect();
    writeln!(
        out,
        "    /// ビルドに含まれているウェイト（小文字）。\n    pub const WEIGHTS: &[&str] = &[{}];",
        used.join(", ")
    )
    .unwrap();
    out += "}\n";
    fs::write(out_dir.join("icons.rs"), out).unwrap();
}

/// `~` で始まるパスは duotone の薄い面を表す。
fn layer(d: &str) -> String {
    let (opacity, d) = match d.strip_prefix('~') {
        Some(d) => ("0.2", d),
        None => ("1.0", d),
    };
    let n = |v: f64| format!("{:?}", ((v * 1000.0).round() / 1000.0) as f32);
    let segs: Vec<String> = SimplifyingPathParser::from(d)
        .map(|s| match s.unwrap_or_else(|e| panic!("{d}: {e}")) {
            S::MoveTo { x, y } => format!("M({},{})", n(x), n(y)),
            S::LineTo { x, y } => format!("L({},{})", n(x), n(y)),
            S::Quadratic { x1, y1, x, y } => format!("Q({},{},{},{})", n(x1), n(y1), n(x), n(y)),
            S::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                format!(
                    "C({},{},{},{},{},{})",
                    n(x1),
                    n(y1),
                    n(x2),
                    n(y2),
                    n(x),
                    n(y)
                )
            }
            S::ClosePath => "Z".into(),
        })
        .collect();
    format!(
        "Layer {{ opacity: {opacity}, segs: &[{}] }},",
        segs.join(",")
    )
}
