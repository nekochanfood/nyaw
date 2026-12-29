// ソースと一覧のファイルを読み書きするため、ファイル操作の制限（clippy.toml）を外す（アプリには含まれない）。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::collections::BTreeSet;
use std::{fs, path::Path};

use design::{Weight, icon, icons};
use gpui::{Bounds, ContentMask, PaintedPath, Path as Outline, Primitive, black, point, px, size};

/// 十分に広いクリップの中へ、等倍で描いたパス。
fn painted(path: &Outline) -> PaintedPath {
    let everywhere = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(1000.)));
    let mask = ContentMask::from_bounds(everywhere);
    PaintedPath::new(path.clone(), 1.0, mask, black().into())
}

#[test]
fn every_weight_of_a_used_icon_builds() {
    for w in Weight::ALL {
        let paths = icon(&icons::HEART)
            .weight(w)
            .size(px(32.))
            .paths(point(px(0.), px(0.)));
        assert!(!paths.is_empty(), "{w:?}");
        assert!(
            paths.iter().all(|(p, _)| painted(p).tile_count() > 0),
            "{w:?}"
        );
    }
}

#[test]
fn duotone_has_a_faint_layer() {
    let p = icon(&icons::CARET_DOWN)
        .weight(Weight::Duotone)
        .paths(point(px(0.), px(0.)));
    assert_eq!(p.iter().map(|(_, o)| *o).collect::<Vec<_>>(), [0.2, 1.0]);
}

#[test]
fn only_used_icons_are_built_in() {
    let names: Vec<_> = icons::ALL.iter().map(|i| i.name).collect();
    assert!(names.contains(&"heart") && names.contains(&"caret-down"));
    assert!(!names.contains(&"acorn"), "{names:?}");
}

#[test]
fn transform_keeps_the_glyph_inside_its_box() {
    let v = icon(&icons::HEART).size(px(100.)).rotate(90.).flip_x();
    for (p, _) in v.paths(point(px(10.), px(10.))) {
        let b = *Primitive::from(painted(&p)).bounds();
        let (x, w) = (b.origin.x.0, b.size.width.0);
        assert!(x >= 9.0 && x + w <= 111.0, "{b:?}");
    }
}

const WEIGHTS: [&str; 6] = ["thin", "light", "regular", "bold", "fill", "duotone"];

/// `icons/used.txt` は、ソースで使っているアイコン（`icons::HEART`、`icons::{HEART, BELL}`）とウェイト
/// （`Weight::Bold`、`Weight::ALL`）に一致する。`regular` はいつも含める。
#[test]
fn used_list_matches_the_sources() {
    let (mut files, mut names) = (Vec::new(), BTreeSet::new());
    for dir in ["../../crates", "../../src"] {
        collect(Path::new(dir), &mut files);
    }
    let mut weights = BTreeSet::from(["regular".to_string()]);
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        scan_names(&text, &mut names);
        scan_weights(&text, &mut weights);
    }
    let used: String = weights
        .iter()
        .chain(&names)
        .map(|l| format!("{l}\n"))
        .collect();
    if std::env::var_os("UPDATE_ICONS").is_some() {
        fs::write("icons/used.txt", &used).unwrap();
    }
    let list = fs::read_to_string("icons/used.txt")
        .unwrap()
        .replace('\r', "");
    assert!(
        list == used,
        "icons/used.txt がソースと一致しない。`UPDATE_ICONS=1 cargo test -p design --test icons` で書き直す"
    );
}

fn collect(dir: &Path, files: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name();
        let name = name.to_string_lossy();
        if p.is_dir() {
            if name != "target" && name != "node_modules" && !name.starts_with('.') {
                collect(&p, files);
            }
        } else if name.ends_with(".rs")
            // コード生成側と、ウェイト定義自体（全ウェイト名が出現する）は対象外
            && !matches!(&*name, "build.rs" | "build_icons.rs" | "icon.rs")
        {
            files.push(p);
        }
    }
}

fn is_const(c: char) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'
}

fn scan_names(text: &str, names: &mut BTreeSet<String>) {
    for (i, _) in text.match_indices("icons::") {
        // `xicons::` のような別の識別子の末尾一致は除外
        if text[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            continue;
        }
        let rest = &text[i + 7..];
        let span = match rest.strip_prefix('{') {
            Some(b) => &b[..b.find('}').unwrap_or(0)],
            None => rest,
        };
        let mut cur = String::new();
        for c in span.chars().chain([' ']) {
            if is_const(c) {
                cur.push(c);
            } else {
                // 先頭が大文字かつ `ALL` / `WEIGHTS` 以外をアイコン定数名とみなす
                if cur.starts_with(|c: char| c.is_ascii_uppercase())
                    && cur != "ALL"
                    && cur != "WEIGHTS"
                {
                    names.insert(std::mem::take(&mut cur));
                }
                cur.clear();
                if !rest.starts_with('{') {
                    break;
                }
            }
        }
    }
}

fn scan_weights(text: &str, weights: &mut BTreeSet<String>) {
    for (i, _) in text.match_indices("Weight::") {
        let word: String = text[i + 8..]
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        if word == "ALL" {
            weights.extend(WEIGHTS.map(String::from));
        } else if WEIGHTS.contains(&word.to_lowercase().as_str())
            && word.starts_with(|c: char| c.is_ascii_uppercase())
        {
            weights.insert(word.to_lowercase());
        }
    }
}
