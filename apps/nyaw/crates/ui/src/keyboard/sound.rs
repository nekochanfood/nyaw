//! キーを押したときの音。押したキーの位置（パネル内座標）から、押すたびに少しだけ高さを変えて鳴らす。

/// キー押下音。押下したキーの位置（パネル内座標）から再生する。
pub(super) const TAP_SOUND: &[u8] = include_bytes!("../../assets/keyboard/tap.wav");
const ENTER_SOUND: &[u8] = include_bytes!("../../assets/keyboard/enter.wav");
const BACKSPACE_SOUND: &[u8] = include_bytes!("../../assets/keyboard/backspace.wav");
pub(super) const SPACEBAR_SOUND: &[u8] = include_bytes!("../../assets/keyboard/spacebar.wav");
/// 押下ごとのピッチ揺らぎ幅（再生速度倍率 1 ± この値）。同一音の反復が機械的に聞こえることを防ぐ。
pub(super) const PITCH_JITTER: f32 = 0.1;

/// XKB キー名に対応する音素。Enter・Backspace・Space のみ専用音、他は共通音。
pub(super) fn key_sound(name: &str) -> &'static [u8] {
    match name {
        "RTRN" | "KPEN" => ENTER_SOUND,
        "BKSP" => BACKSPACE_SOUND,
        "SPCE" => SPACEBAR_SOUND,
        _ => TAP_SOUND,
    }
}

/// 1 ± [`PITCH_JITTER`] の範囲の一様乱数。乱数クレートを使用せず、標準ライブラリのハッシュ乱数シードを利用する。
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

/// パネル `panel` の位置 `at` から、キーの音 `sound` を鳴らす。鳴らすかと音量は全体設定（`key_sound` /
/// `key_sound_volume`）に従う。
pub(super) fn play(
    panel: kernel::PanelId,
    sound: &'static [u8],
    at: gpui::Point<gpui::Pixels>,
    cx: &mut gpui::App,
) {
    let preferences = preferences::get(cx);
    if preferences.key_sound {
        let play = kernel::PanelCommand::PlayAt {
            sound: kernel::audio::Sound::Wav(sound),
            at: kernel::Vec2::new(f32::from(at.x), f32::from(at.y)),
            pitch: jittered_pitch(),
            volume: preferences.key_sound_volume,
        };
        crate::command(panel, play, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_sounds_vary_in_pitch_within_the_jitter() {
        let pitches: Vec<f32> = (0..64).map(|_| jittered_pitch()).collect();
        assert!(pitches.iter().all(|p| (p - 1.).abs() <= PITCH_JITTER));
        assert!(pitches.iter().any(|p| *p != pitches[0]));
        assert_eq!(key_sound("SPCE"), SPACEBAR_SOUND);
        assert_eq!(key_sound("AC01"), TAP_SOUND);
    }
}
