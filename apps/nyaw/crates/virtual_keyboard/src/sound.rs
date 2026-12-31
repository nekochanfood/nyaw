//! キーを押したときの音。押したキーの位置（パネル内座標）から、押すたびに少しだけ高さを変えて鳴らす。

use kernel::audio::Sound;

/// 標準の音（ruido の plastic テーマ。`assets/LICENSE-ruido`）。
pub(super) const TAP_SOUND: &[u8] = include_bytes!("../assets/tap.wav");
const ENTER_SOUND: &[u8] = include_bytes!("../assets/enter.wav");
const BACKSPACE_SOUND: &[u8] = include_bytes!("../assets/backspace.wav");
pub(super) const SPACEBAR_SOUND: &[u8] = include_bytes!("../assets/spacebar.wav");
/// 押下ごとのピッチ揺らぎ幅（再生速度倍率1 ± この値）。同一音の反復が機械的に聞こえることを防ぐ。
pub(super) const PITCH_JITTER: f32 = 0.1;

/// 打鍵音の一式。グローバルに入れたものを鳴らす（無ければ標準の音）。設定で選んだプラグインの音は `plugins` が入れる。
#[derive(Debug, Clone, PartialEq)]
pub struct KeySounds {
    /// Enter、Backspace、Space のほかのキー。
    pub tap: Sound,
    pub enter: Sound,
    pub backspace: Sound,
    pub spacebar: Sound,
}

impl gpui::Global for KeySounds {}

impl Default for KeySounds {
    fn default() -> Self {
        Self {
            tap: Sound::Wav(TAP_SOUND),
            enter: Sound::Wav(ENTER_SOUND),
            backspace: Sound::Wav(BACKSPACE_SOUND),
            spacebar: Sound::Wav(SPACEBAR_SOUND),
        }
    }
}

impl KeySounds {
    /// XKB キー名に対応する音。
    pub(super) fn of(&self, name: &str) -> &Sound {
        match name {
            "RTRN" | "KPEN" => &self.enter,
            "BKSP" => &self.backspace,
            "SPCE" => &self.spacebar,
            _ => &self.tap,
        }
    }
}

/// 1 ± [`PITCH_JITTER`] の範囲の一様乱数。乱数クレートを使用せず、標準ライブラリーのハッシュ乱数シードを利用する。
pub(super) fn jittered_pitch() -> f32 {
    use std::hash::{BuildHasher, Hasher};
    let bits = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let unit = (bits >> 40) as f32 / (1u64 << 24) as f32;
    // 端点では 1.1 のように範囲の外へ丸められるため、1ulp 内側で止める。
    (1. + PITCH_JITTER * (2. * unit - 1.)).clamp(
        (1. - PITCH_JITTER).next_up(),
        (1. + PITCH_JITTER).next_down(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_sounds_vary_in_pitch_within_the_jitter() {
        let pitches: Vec<f32> = (0..64).map(|_| jittered_pitch()).collect();
        assert!(pitches.iter().all(|p| (p - 1.).abs() <= PITCH_JITTER));
        assert!(pitches.iter().any(|p| *p != pitches[0]));
    }

    #[test]
    fn each_key_has_its_sound() {
        let [tap, enter, backspace, spacebar] = [b"t", b"e", b"b", b"s"].map(|b| Sound::Wav(b));
        let sounds = KeySounds {
            tap: tap.clone(),
            enter: enter.clone(),
            backspace: backspace.clone(),
            spacebar: spacebar.clone(),
        };
        for (name, sound) in [
            ("AC01", tap),
            ("RTRN", enter.clone()),
            ("KPEN", enter),
            ("BKSP", backspace),
            ("SPCE", spacebar),
        ] {
            assert_eq!(*sounds.of(name), sound, "{name}");
        }
    }
}
