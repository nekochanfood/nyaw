//! 撮影: ウェブサイトなどに載せる UI の絵と動画を、アプリを実際に動かして撮る仕組みのうち、アプリに触れない部分。
//! 台本（[`script`]）、パネルの見分け（[`roles`]）、画像（[`image`]）、パネルの並びの書き出し（[`scene`]）、録画の絵
//! （[`film`]）、ffmpeg での動画と画像の読み書き（[`media`]）。アプリを動かして台本を実行するのは ui の GPU テスト
//! （`crates/ui/tests/gpu/studio`）。台本の書き方は `apps/web/studio/README.md`。

pub mod film;
pub mod image;
pub mod media;
pub mod roles;
pub mod scene;
pub mod script;

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Quat, Vec3};

pub use image::Image;

/// オーバーレイ（パネル）の最新の状態。
#[derive(Clone, Debug)]
pub struct Panel {
    /// オーバーレイの鍵（`app.panel.3`、`app.veil` など）
    pub key: String,
    pub width_m: f32,
    /// 高さ（m）。決めていなければ、絵の縦横比から決まる
    pub height_m: Option<f32>,
    /// 目（原点）から見た位置と向き
    pub position: Vec3,
    pub orientation: Quat,
    pub visible: bool,
    pub alpha: f32,
    /// 重ねる順（小さいほど奥）
    pub sort: u32,
    pub texture: Option<Arc<Image>>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            key: String::new(),
            width_m: 0.0,
            height_m: None,
            position: Vec3::ZERO,
            orientation: Quat::IDENTITY,
            visible: true,
            alpha: 1.0,
            sort: 0,
            texture: None,
        }
    }
}

impl Panel {
    /// 見えている（隠されておらず、透明でない）
    pub fn shown(&self) -> bool {
        self.visible && self.alpha > 0.0
    }

    /// 高さ（m）。決めていなければ、絵の縦横比から。絵もなければ `None`
    pub fn height(&self) -> Option<f32> {
        self.height_m.or_else(|| {
            let t = self.texture.as_ref()?;
            Some(self.width_m * t.height as f32 / t.width as f32)
        })
    }
}

/// オーバーレイの ID ごとの状態。
pub type Panels = BTreeMap<u64, Panel>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_is_shown_while_visible_and_not_transparent() {
        let panel = Panel::default();
        assert!(panel.shown());
        assert!(
            !Panel {
                alpha: 0.0,
                ..Panel::default()
            }
            .shown()
        );
        assert!(
            !Panel {
                visible: false,
                ..Panel::default()
            }
            .shown()
        );
    }

    #[test]
    fn the_height_comes_from_the_texture_unless_set() {
        let mut panel = Panel {
            width_m: 2.0,
            ..Panel::default()
        };
        assert_eq!(panel.height(), None);
        panel.texture = Some(Arc::new(Image::new(4, 1)));
        assert_eq!(panel.height(), Some(0.5));
        panel.height_m = Some(0.3);
        assert_eq!(panel.height(), Some(0.3));
    }
}
