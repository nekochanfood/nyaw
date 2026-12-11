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
    /// 書体の名前（ファイルの名前表の、書体のまとまりの名前。選ぶ画面に出す）。
    pub family: String,
    /// 書体のファイルの中身（選んだときに、テキストシステムへ登録する）。
    pub files: Vec<Arc<[u8]>>,
    /// ファイルの中身の指紋（読み込みのときに一度だけ求める）。登録するときの書体の名前に使う。
    pub fingerprint: u64,
}

impl PluginFont {
    /// テキストシステムに登録するときの書体の名前（`nyaw-<指紋>`）。プラグインの書体は、名前表の書体の名前をこれに
    /// 書き換えて登録する（[`renamed`]）。組み込みの書体やほかのプラグインの書体と同じ名前で登録すると、本文のほかの
    /// 書体（等幅や文字盤の数字）にまで選ばれたり、別の版の面が混ざったりするため。
    pub fn registered_family(&self, plugin: &str) -> String {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&(plugin, &self.id, self.fingerprint), &mut hasher);
        format!("nyaw-{:016x}", std::hash::Hasher::finish(&hasher))
    }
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
        // 画面の本文の書体にするので、欧文の基本の文字を持ち、登録用の名前に書き換えられるものに限る（選んでから
        // 初めて失敗が分からないよう、読み込みとインストールの前に確かめる）。
        if !has_latin(bytes) {
            return Err(format!("{path}: the font has no basic Latin letters"));
        }
        if name_table(bytes, "nyaw-0000000000000000").is_none() {
            return Err(format!("{path}: the font's name table cannot be rewritten"));
        }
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
                    fingerprint: 0,
                });
            }
        }
    }
    fonts.sort_by(|a, b| a.id.cmp(&b.id));
    for font in &mut fonts {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for file in &font.files {
            std::hash::Hash::hash(&file[..], &mut hasher);
        }
        font.fingerprint = std::hash::Hasher::finish(&hasher);
    }
    Ok(fonts)
}

/// 書体のファイル `bytes`（TrueType か OpenType。コレクションは除く）の名前表の、書体のまとまりの名前（name ID 1 と
/// 16）を `family` にしたもの。WWS の名前（21 と 22）は外す。名前表は作り直してファイルの末尾に置き、表の目録と
/// 書体全体のチェックサムを直す。読めなければ `None`。
pub fn renamed(bytes: &[u8], family: &str) -> Option<Vec<u8>> {
    let (record, tables, table) = name_table(bytes, family)?;
    let u32_at =
        |b: &[u8], at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let mut out = bytes.to_vec();
    // 作り直した名前表を末尾に置く。
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
    let at = u32::try_from(out.len()).ok()?;
    out.extend_from_slice(&table);
    let padded = table.len().div_ceil(4) * 4;
    out.resize(at as usize + padded, 0);
    let sum = |b: &[u8]| {
        b.chunks(4).fold(0u32, |s, c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(w))
        })
    };
    let checksum = sum(&out[at as usize..]);
    out[record + 4..record + 8].copy_from_slice(&checksum.to_be_bytes());
    out[record + 8..record + 12].copy_from_slice(&at.to_be_bytes());
    out[record + 12..record + 16].copy_from_slice(&u32::try_from(table.len()).ok()?.to_be_bytes());
    // 書体全体のチェックサム（head の checkSumAdjustment）を直す。
    if let Some(head) = (0..tables)
        .map(|i| 12 + 16 * i)
        .find(|&r| out.get(r..r + 4) == Some(b"head"))
    {
        let adjust = u32_at(&out, head + 8)? as usize + 8;
        out.get_mut(adjust..adjust + 4)?.copy_from_slice(&[0; 4]);
        let whole = 0xB1B0_AFBAu32.wrapping_sub(sum(&out));
        out[adjust..adjust + 4].copy_from_slice(&whole.to_be_bytes());
    }
    Some(out)
}

/// 書体のファイル `bytes` の、書体のまとまりの名前を `family` にした名前表と、表の目録での名前表の位置、表の数。書体全体は
/// 複製しない（書き換えられるかを確かめるだけのときに使う）。作れなければ `None`。
fn name_table(bytes: &[u8], family: &str) -> Option<(usize, usize, Vec<u8>)> {
    let u16_at =
        |b: &[u8], at: usize| Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let u32_at =
        |b: &[u8], at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let tables = usize::from(u16_at(bytes, 4)?);
    let record = (0..tables)
        .map(|i| 12 + 16 * i)
        .find(|&r| bytes.get(r..r + 4) == Some(b"name"))?;
    let (start, len) = (
        u32_at(bytes, record + 8)? as usize,
        u32_at(bytes, record + 12)? as usize,
    );
    let name = bytes.get(start..start + len)?;
    // 書体全体のチェックサムを直す先（最初の head の checkSumAdjustment）が、ファイルの中にあること（[`renamed`] が
    // 書き換えるのと同じ head を見る）。書き換えるときに初めて失敗しないよう、ここで確かめる。
    let head = (0..tables)
        .map(|i| 12 + 16 * i)
        .find(|&r| bytes.get(r..r + 4) == Some(b"head"));
    if let Some(head) = head {
        let adjust = (u32_at(bytes, head + 8)? as usize).checked_add(8)?;
        bytes.get(adjust..adjust.checked_add(4)?)?;
    }
    let (count, storage) = (usize::from(u16_at(name, 2)?), usize::from(u16_at(name, 4)?));
    // (platform, encoding, language, name ID, 文字列)
    // 元の文字列は借りたまま持ち、書き換える名前だけを作る。名前表の文字列の位置は 16 ビットなので、作る名前表の文字列の
    // 合計は 64 KiB 未満でなければならない。複製する前に合計を数えて、超えるものは拒む（同じ文字列を多くのレコードが指す
    // 書体で、大量に複製しないため）。
    let utf16: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut records: Vec<([u16; 4], &[u8])> = Vec::new();
    let mut total = 0usize;
    for i in 0..count {
        let r = 6 + 12 * i;
        let ids = [
            u16_at(name, r)?,
            u16_at(name, r + 2)?,
            u16_at(name, r + 4)?,
            u16_at(name, r + 6)?,
        ];
        let (length, offset) = (
            usize::from(u16_at(name, r + 8)?),
            usize::from(u16_at(name, r + 10)?),
        );
        let text: &[u8] = match ids[3] {
            21 | 22 => continue,
            // Unicode と Windows は UTF-16BE、ほかは 1 バイト（名前は ASCII なので、どちらでも同じ文字）。
            1 | 16 if ids[0] == 0 || ids[0] == 3 => &utf16,
            1 | 16 => family.as_bytes(),
            _ => name.get(storage + offset..storage + offset + length)?,
        };
        total += text.len();
        if total > usize::from(u16::MAX) {
            return None;
        }
        records.push((ids, text));
    }
    records.sort_by_key(|(ids, _)| *ids);
    // 文字列の領域の始まり（レコードの列の後）も 16 ビットに収まらなければならない。
    let header = u16::try_from(6 + 12 * records.len()).ok()?;
    let mut table = Vec::new();
    table.extend_from_slice(&0u16.to_be_bytes());
    table.extend_from_slice(&u16::try_from(records.len()).ok()?.to_be_bytes());
    table.extend_from_slice(&header.to_be_bytes());
    let mut strings = Vec::new();
    for (ids, text) in &records {
        for id in ids {
            table.extend_from_slice(&id.to_be_bytes());
        }
        table.extend_from_slice(&u16::try_from(text.len()).ok()?.to_be_bytes());
        table.extend_from_slice(&u16::try_from(strings.len()).ok()?.to_be_bytes());
        strings.extend_from_slice(text);
    }
    table.extend_from_slice(&strings);
    Some((record, tables, table))
}

/// 欧文の基本の文字（`m` など）を持つか。持たない書体は、描画の基盤が本文の書体の候補から外すことがある。
fn has_latin(bytes: &[u8]) -> bool {
    ttf_parser::Face::parse(bytes, 0)
        .is_ok_and(|face| "mnoaeA0".chars().all(|c| face.glyph_index(c).is_some()))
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
        assert_ne!(fonts[0].fingerprint, 0);
    }

    /// 名前表の書体の名前を書き換えても、書体として読める（名前は書き換えたもの）。
    #[test]
    fn renames_the_family() {
        for bytes in [REGULAR, MONO] {
            let renamed = renamed(bytes, "nyaw-0123456789abcdef").unwrap();
            assert_eq!(family(&renamed).as_deref(), Some("nyaw-0123456789abcdef"));
            let face = ttf_parser::Face::parse(&renamed, 0).unwrap();
            assert!(face.number_of_glyphs() > 0);
        }
        assert_eq!(renamed(b"not a font", "x"), None);
        // 最初の head が範囲の外を指す書体は、事前の検査（名前表だけを作る）でも拒む。
        let mut broken = REGULAR.to_vec();
        let tables = usize::from(u16::from_be_bytes([broken[4], broken[5]]));
        let first = (0..tables).map(|i| 12 + 16 * i).next().unwrap();
        broken[first..first + 4].copy_from_slice(b"head");
        broken[first + 8..first + 12].copy_from_slice(&0xffff_fff0u32.to_be_bytes());
        assert_eq!(name_table(&broken, "x"), None);
        assert_eq!(renamed(&broken, "x"), None);
    }

    /// 登録するときの名前は、プラグインと書体と中身で決まる（中身が変われば変わる）。
    #[test]
    fn registered_names_follow_the_contents() {
        let one = &read(&files(&[("fonts/a/a.ttf", REGULAR)])).unwrap()[0];
        let two = &read(&files(&[("fonts/a/a.ttf", BOLD)])).unwrap()[0];
        assert_eq!(one.registered_family("p"), one.registered_family("p"));
        assert_ne!(one.registered_family("p"), two.registered_family("p"));
        assert_ne!(one.registered_family("p"), one.registered_family("q"));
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
