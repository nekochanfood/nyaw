use crate::{Theme, radius};

#[cfg(feature = "gpui")]
use gpui::{Styled, point, px, rgba};

/// 部品の面の見た目の上書き。すべて `None`（`accent` は0）なら指定なしで、従来の見た目のままになる。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Surface {
    /// 角丸の半径（px）。`None` なら部品ごとの既定の角丸を使う。
    pub radius: Option<u8>,
    /// 落ち影の（色, y オフセット px, ぼかし半径 px）。
    pub shadow: Option<(u32, i8, u8)>,
    /// テーマのシェーダーへ渡すマテリアルの `role` 番号。`None` なら単色で塗る。
    pub material: Option<u8>,
    /// マテリアルのシェーダーへ渡すアクセント色。
    pub accent: u32,
}

/// 部品の種類ごとの面の指定。テーマ TOML の `surfaces` に対応する。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surfaces {
    /// 設定サイドバー。`radius` は内側の辺にだけ使う。
    pub sidebar: Surface,
    /// サイドバーのカテゴリー行の区切り線。`material` があるときだけ描く。
    pub sidebar_divider: Surface,
    /// リスト行・メニュー項目・折りたたみ見出し・Ghost ボタンの面。
    pub row: Surface,
    /// 小見出しの帯。
    pub heading: Surface,
    /// ツールチップ。
    pub tooltip: Surface,
    /// 設定パネルなどの外枠。
    pub panel: Surface,
    /// カード。`dialog` や `deck` を省略したときの既定にもなる。
    pub card: Surface,
    /// ソリッドなアクションボタン。Ghost ボタンは `row` を使う。
    pub button: Surface,
    /// アイコンボタンやバー上の操作部品。バーでは `button` もこの面に揃う。
    pub icon: Surface,
    /// トラックやスライダーの溝。
    pub track: Surface,
    /// ノブやつまみ。
    pub knob: Surface,
    /// ダイアログの背景。省略時は `card` を使う。
    pub dialog: Surface,
    /// キーボードの下地。省略時は `card` を使う。
    pub deck: Surface,
    /// キーキャップ。
    pub key: Surface,
    /// テキスト入力欄。
    pub field: Surface,
    /// サイドバーの検索を開くボタン。
    pub search: Surface,
    /// 戻る・閉じる・キャンセルなどの副操作ボタン。
    pub secondary: Surface,
    /// 小見出しと注釈の文字に付ける（色, 縦オフセット px）の影。
    pub caption_shadow: Option<(u32, i8)>,
}

const PLAIN: Surface = Surface {
    radius: None,
    shadow: None,
    material: None,
    accent: 0,
};

impl Surfaces {
    pub const DEFAULT: Self = Self {
        sidebar: PLAIN,
        sidebar_divider: PLAIN,
        row: PLAIN,
        heading: PLAIN,
        tooltip: PLAIN,
        panel: PLAIN,
        card: PLAIN,
        button: PLAIN,
        icon: PLAIN,
        track: PLAIN,
        knob: PLAIN,
        dialog: PLAIN,
        deck: PLAIN,
        key: PLAIN,
        field: PLAIN,
        search: PLAIN,
        secondary: PLAIN,
        caption_shadow: None,
    };

    /// マテリアルを使う面のアクセント色をまとめて `color` に設定する。
    pub fn set_accent(&mut self, color: u32) {
        for surface in self.iter_mut() {
            if surface.material.is_some() {
                surface.accent = color;
            }
        }
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = &mut Surface> {
        [
            &mut self.panel,
            &mut self.card,
            &mut self.sidebar,
            &mut self.sidebar_divider,
            &mut self.row,
            &mut self.heading,
            &mut self.button,
            &mut self.icon,
            &mut self.dialog,
            &mut self.deck,
            &mut self.key,
            &mut self.field,
            &mut self.search,
            &mut self.secondary,
            &mut self.tooltip,
            &mut self.track,
            &mut self.knob,
        ]
        .into_iter()
    }

    pub fn panel_radius(self) -> f32 {
        self.panel.radius.map_or(radius::XL, f32::from)
    }
}

impl Default for Surfaces {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Theme {
    /// バーと文字盤の操作部品は外側の角丸を外し、ボタンの面を `icon` スロットに揃える。
    pub fn for_bar(mut self) -> Self {
        self.surfaces.icon.radius = None;
        self.surfaces.button = self.surfaces.icon;
        self
    }
}

#[cfg(feature = "gpui")]
impl Surface {
    pub fn apply<T: Styled>(self, face: T, color: u32, state: f32) -> T {
        let face = if let Some(role) = self.material {
            face.bg(gpui::material(rgba(color), role, state, rgba(self.accent)))
        } else {
            face.bg(rgba(color))
        };
        self.apply_shape(face)
    }

    /// 角丸と落ち影だけを適用する（面の塗りは変更しない）。
    pub fn apply_shape<T: Styled>(self, mut face: T) -> T {
        if let Some(radius) = self.radius {
            face = face.rounded(px(radius as f32));
        }
        if let Some(shadow) = self.box_shadow() {
            face = face.shadow(shadow);
        }
        face
    }

    pub fn box_shadow(self) -> Option<Vec<gpui::BoxShadow>> {
        self.shadow.map(|(ink, y, blur)| {
            vec![gpui::BoxShadow {
                color: rgba(ink).into(),
                offset: point(px(0.), px(y as f32)),
                blur_radius: px(blur as f32),
                spread_radius: px(0.),
                inset: false,
            }]
        })
    }
}
