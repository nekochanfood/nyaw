//! プラグインの打鍵音（`key_sounds/<ID>/`）。1つのディレクトリーが1つの音で、`tap.wav` と、任意で `enter.wav`、
//! `backspace.wav`、`spacebar.wav` を置く。無いキーは `tap.wav` で鳴らす。選ぶ画面に出す名前は、`locales/<言語>.toml` の
//! `[key_sounds]` の `<ID>` に書く。

use std::collections::BTreeMap;

use kernel::audio::{Clip, Sound};
use ui::keyboard::KeySounds;

/// 1つのプラグインが出せる音の数、1つのファイルの大きさ、ID と名前の長さ（バイト）。
const MAX_SOUNDS: usize = 16;
const MAX_FILE: usize = 1 << 20;
const MAX_ID: usize = 64;
const MAX_NAME: usize = 256;
/// 置けるファイル。
const FILES: [&str; 4] = ["tap.wav", "enter.wav", "backspace.wav", "spacebar.wav"];

/// プラグインの打鍵音。
#[derive(Debug, Clone, PartialEq)]
pub struct PluginKeySound {
    /// プラグイン内での ID（ディレクトリー名。英小文字、数字、ハイフン）。
    pub id: String,
    /// 言語のコード → 名前。
    names: BTreeMap<String, String>,
    pub(crate) sounds: KeySounds,
}

impl PluginKeySound {
    /// 言語 `lang` での名前。無ければ英語、それも無ければ ID。
    pub fn name(&self, lang: &str) -> &str {
        let name = self.names.get(lang).or_else(|| self.names.get("en"));
        name.unwrap_or(&self.id)
    }
}

/// プラグインのファイル `files` のうち、`key_sounds/<ID>/` の直下の `.wav` を打鍵音として読む（ID の順）。
pub(crate) fn read(files: &[(String, Vec<u8>)]) -> Result<Vec<PluginKeySound>, String> {
    let mut found: BTreeMap<&str, BTreeMap<&str, Sound>> = BTreeMap::new();
    for (path, bytes) in files {
        let Some(rest) = path.strip_prefix("key_sounds/") else {
            continue;
        };
        let (id, file) = (rest.split_once('/'))
            .filter(|(_, file)| FILES.contains(file))
            .ok_or_else(|| format!("{path}: key_sounds/<id>/ holds only {}", FILES.join(", ")))?;
        let valid = !id.is_empty()
            && id.len() <= MAX_ID
            && (id.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !valid {
            return Err(format!(
                "{path}: the key sound id must be 1 to {MAX_ID} lowercase letters, digits or hyphens"
            ));
        }
        if bytes.len() > MAX_FILE {
            return Err(format!("{path}: larger than {MAX_FILE} bytes"));
        }
        // 鳴らすときに初めて失敗が分からないよう、読み込みとインストールの前に確認する。
        let sound = Sound::Shared(bytes.as_slice().into());
        Clip::load(&sound).map_err(|e| format!("{path}: {e}"))?;
        found.entry(id).or_default().insert(file, sound);
        if found.len() > MAX_SOUNDS {
            return Err(format!("too many key sounds (at most {MAX_SOUNDS})"));
        }
    }
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let locales = crate::vm::locales(files)?;
    (found.into_iter())
        .map(|(id, mut sounds)| {
            let tap = (sounds.remove("tap.wav"))
                .ok_or_else(|| format!("key_sounds/{id}: tap.wav is missing"))?;
            let mut take = |file| sounds.remove(file).unwrap_or_else(|| tap.clone());
            let (enter, backspace, spacebar) = (
                take("enter.wav"),
                take("backspace.wav"),
                take("spacebar.wav"),
            );
            let mut names = BTreeMap::new();
            for (lang, table) in &locales {
                let Some(name) = table.get("key_sounds").and_then(|t| t.get(id)) else {
                    continue;
                };
                let name = (name.as_str())
                    .filter(|n| !n.is_empty() && n.len() <= MAX_NAME)
                    .ok_or_else(|| {
                        format!(
                            "locales/{lang}.toml: key_sounds.{id} must be a string of 1 to {MAX_NAME} bytes"
                        )
                    })?;
                names.insert(lang.to_string(), name.to_string());
            }
            Ok(PluginKeySound {
                id: id.to_string(),
                names,
                sounds: KeySounds {
                    tap,
                    enter,
                    backspace,
                    spacebar,
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAP: &[u8] =
        include_bytes!("../../../plugins/extras/key-sound/key_sounds/membrane/tap.wav");
    const ENTER: &[u8] =
        include_bytes!("../../../plugins/extras/key-sound/key_sounds/membrane/enter.wav");

    fn read(list: &[(&str, &[u8])]) -> Result<Vec<PluginKeySound>, String> {
        let files: Vec<_> = (list.iter())
            .map(|(p, b)| (p.to_string(), b.to_vec()))
            .collect();
        super::read(&files)
    }

    /// 無いキーの音は `tap.wav` にし、名前は言語、英語、ID の順に探す。
    #[test]
    fn missing_keys_use_the_tap_and_names_follow_the_language() {
        let sounds = read(&[
            ("key_sounds/soft/tap.wav", TAP),
            ("key_sounds/soft/enter.wav", ENTER),
            ("key_sounds/bare/tap.wav", TAP),
            ("locales/en.toml", b"[key_sounds]\nsoft = \"Soft\""),
            (
                "locales/ja.toml",
                "[key_sounds]\nsoft = \"ソフト\"".as_bytes(),
            ),
        ])
        .unwrap();
        let [bare, soft] = &sounds[..] else {
            panic!("{sounds:?}")
        };
        let names = ["ja", "zh-Hans"].map(|lang| soft.name(lang));
        assert_eq!(names, ["ソフト", "Soft"]);
        assert_eq!(bare.name("ja"), "bare");
        let shared = |b: &[u8]| Sound::Shared(b.into());
        assert_eq!(soft.sounds.enter, shared(ENTER));
        assert_eq!(soft.sounds.backspace, shared(TAP));
        assert_eq!(soft.sounds.spacebar, shared(TAP));
    }

    #[test]
    fn rejects_bad_key_sounds() {
        let error = |list: &[(&str, &[u8])]| read(list).unwrap_err();
        assert!(error(&[("key_sounds/tap.wav", TAP)]).contains("holds only"));
        assert!(error(&[("key_sounds/a/tab.wav", TAP)]).contains("holds only"));
        assert!(error(&[("key_sounds/A/tap.wav", TAP)]).contains("key sound id"));
        assert!(error(&[("key_sounds/a/enter.wav", ENTER)]).contains("tap.wav is missing"));
        assert!(error(&[("key_sounds/a/tap.wav", b"not a sound")]).contains("a/tap.wav"));
        let name = error(&[
            ("key_sounds/a/tap.wav", TAP),
            ("locales/en.toml", b"[key_sounds]\na = 1"),
        ]);
        assert!(name.contains("key_sounds.a must be"), "{name}");
    }
}
