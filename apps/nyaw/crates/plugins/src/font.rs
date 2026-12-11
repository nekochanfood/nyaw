//! プラグインの書体（`fonts/<ID>/` の `.ttf` と `.otf`）。1 つのフォルダーが 1 つの書体（ウェイトごとのファイルを
//! 並べてよい）で、書体の名前はファイルの名前表から読む。画面の本文の書体として選べる（等幅、セリフ、文字盤の数字の
//! 書体は組み込みのまま）。

use std::sync::Arc;

/// 1 つのプラグインが出せる書体の数と、1 つの書体のファイルの数。書体の ID と名前の長さ（バイト）。
const MAX_FONTS: usize = 8;
const MAX_FILES: usize = 8;
const MAX_ID: usize = 64;
const MAX_FAMILY: usize = 128;

/// プラグインの書体。
#[derive(Debug, Clone, PartialEq)]
pub struct PluginFont {
    /// プラグインの中での ID（フォルダーの名前。英小文字、数字、ハイフン）。
    pub id: String,
    /// 書体の名前（ファイルの名前表の、書体のまとまりの名前）。
    pub family: String,
    /// 書体のファイルの中身（選んだときに、テキストシステムへ登録する）。
    pub files: Vec<Arc<[u8]>>,
}

/// プラグインのファイル `files` のうち、`fonts/<ID>/` の直下の `.ttf` と `.otf` を書体として読む（ID の順）。
pub(crate) fn read(files: &[(String, Vec<u8>)]) -> Result<Vec<PluginFont>, String> {
    let mut fonts: Vec<PluginFont> = Vec::new();
    for (path, bytes) in files {
        let Some(rest) = path.strip_prefix("fonts/") else {
            continue;
        };
        let Some((id, file)) = rest.split_once('/') else {
            return Err(format!("{path}: put font files in fonts/<id>/"));
        };
        let lower = file.to_ascii_lowercase();
        if file.contains('/') || !(lower.ends_with(".ttf") || lower.ends_with(".otf")) {
            return Err(format!(
                "{path}: fonts/<id>/ holds only .ttf and .otf files"
            ));
        }
        let valid = !id.is_empty()
            && id.len() <= MAX_ID
            && (id.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !valid {
            return Err(format!(
                "{path}: the font id must be 1 to {MAX_ID} lowercase letters, digits or hyphens"
            ));
        }
        let family = family(bytes).ok_or_else(|| format!("{path}: not a readable font"))?;
        if family.is_empty() || family.len() > MAX_FAMILY {
            return Err(format!(
                "{path}: the font family name must be 1 to {MAX_FAMILY} bytes"
            ));
        }
        match fonts.iter_mut().find(|f| f.id == id) {
            Some(font) => {
                if font.family != family {
                    return Err(format!(
                        "{path}: the family {family:?} differs from {:?} in the same folder",
                        font.family
                    ));
                }
                if font.files.len() >= MAX_FILES {
                    return Err(format!(
                        "{path}: too many files (at most {MAX_FILES} per font)"
                    ));
                }
                font.files.push(bytes.as_slice().into());
            }
            None => {
                if fonts.len() >= MAX_FONTS {
                    return Err(format!("too many fonts (at most {MAX_FONTS})"));
                }
                fonts.push(PluginFont {
                    id: id.to_string(),
                    family,
                    files: vec![bytes.as_slice().into()],
                });
            }
        }
    }
    fonts.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(fonts)
}

/// 書体のファイルの、書体のまとまりの名前（名前表の Typographic Family、無ければ Family）。読めなければ `None`。
fn family(bytes: &[u8]) -> Option<String> {
    let face = ttf_parser::Face::parse(bytes, 0).ok()?;
    let names = face.names();
    let find = |id: u16| {
        (0..names.len())
            .filter_map(|i| names.get(i))
            .filter(|n| n.name_id == id && n.is_unicode())
            .find_map(|n| n.to_string())
    };
    find(ttf_parser::name_id::TYPOGRAPHIC_FAMILY).or_else(|| find(ttf_parser::name_id::FAMILY))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 組み込みの書体のファイル（名前表は "Gen Interface JP"）。
    const REGULAR: &[u8] = include_bytes!("../../design/fonts/GenInterfaceJP-Regular.ttf");
    const BOLD: &[u8] = include_bytes!("../../design/fonts/GenInterfaceJP-Bold.ttf");
    const MONO: &[u8] = include_bytes!("../../design/fonts/0xProto-Regular.ttf");

    fn files(list: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
        (list.iter())
            .map(|(p, b)| (p.to_string(), b.to_vec()))
            .collect()
    }

    #[test]
    fn reads_a_family_from_its_files() {
        let fonts = read(&files(&[
            ("fonts/round/Regular.ttf", REGULAR),
            ("fonts/round/Bold.TTF", BOLD),
            ("plugin.toml", b""),
        ]))
        .unwrap();
        assert_eq!(fonts.len(), 1);
        assert_eq!(
            (fonts[0].id.as_str(), fonts[0].family.as_str()),
            ("round", "Gen Interface JP")
        );
        assert_eq!(fonts[0].files.len(), 2);
    }

    #[test]
    fn rejects_bad_fonts() {
        let error = |list: &[(&str, &[u8])]| read(&files(list)).unwrap_err();
        assert!(error(&[("fonts/a.ttf", REGULAR)]).contains("fonts/<id>/"));
        assert!(error(&[("fonts/a/readme.txt", b"x")]).contains(".ttf and .otf"));
        assert!(error(&[("fonts/A/a.ttf", REGULAR)]).contains("font id"));
        assert!(error(&[("fonts/a/a.ttf", b"not a font")]).contains("not a readable font"));
        let mixed = error(&[("fonts/a/a.ttf", REGULAR), ("fonts/a/b.ttf", MONO)]);
        assert!(mixed.contains("differs"), "{mixed}");
    }
}
