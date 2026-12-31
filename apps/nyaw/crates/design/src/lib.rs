//! デザイン層。UI の見た目の責務を3層に分離する。
//!
//! 1. **Constants**（[`scale`] / [`radius`] / [`spacing`] / [`font_size`] / [`letter_spacing`] / [`duration_ms`]）:
//!    生の値のみ。色の用途は持たない。個性（スケール・角丸・字間）はここと [`components`] の装飾で表現する。
//! 2. **Utilities**（[`Theme`]）: 役割（Radix Colors に倣い、`accent` → `blue` のようなスケールの別名、`accent-solid` のような段の用途名、`panel` のようなテーマで変わる名前）→ 色。部品は役割のみを参照する。
//!    役割のペアのコントラスト比は `build.rs` が検証するため、スケールを変更しても可読性を確保できない組み合わせは作成できない。
//!
//! アニメーション（[`animation`]）: 出現・消滅・移動の3種の [`animation::Motion`] と、値を時間で遷移させる [`animation::Animation`]。値を補間する仕組みは Panther の `animation` クレート。
//! 3. **Components**（[`components`]）: ボタン・スイッチ・スライダー。
//!
//! アイコンは Phosphor を [`icon`] モジュールで path として描画する（使用するもののみをビルドに含める）。
//!
//! 値は `tokens.json` が唯一の情報源（色は Radix Colors を OKLCH に変換したもの）で、build.rs がこのクレートのコードに変換する。
//! 色は `0xRRGGBBAA`（`gpui::rgba` にそのまま渡せる）。

include!(concat!(env!("OUT_DIR"), "/tokens.rs"));

pub mod animation;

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

impl Surfaces {
    const DEFAULT: Self = {
        let plain = Surface {
            radius: None,
            shadow: None,
            material: None,
            accent: 0,
        };
        Self {
            sidebar: plain,
            sidebar_divider: plain,
            row: plain,
            heading: plain,
            tooltip: plain,
            panel: plain,
            card: plain,
            button: plain,
            icon: plain,
            track: plain,
            knob: plain,
            dialog: plain,
            deck: plain,
            key: plain,
            field: plain,
            search: plain,
            secondary: plain,
            caption_shadow: None,
        }
    };
}

impl Surfaces {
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
}

impl Default for Surfaces {
    fn default() -> Self {
        Self::DEFAULT
    }
}

pub use animation::duration_ms;
mod accent;
pub use accent::{Accent, Fill, fill, fill_on};
mod custom;
pub use custom::{Scheme, contrast};
#[cfg(feature = "gpui")]
mod brand;
#[cfg(feature = "gpui")]
pub mod catalog;
#[cfg(feature = "gpui")]
pub mod components;
#[cfg(feature = "gpui")]
pub mod corner;
#[cfg(feature = "gpui")]
pub mod dial;
#[cfg(feature = "gpui")]
pub mod emoji;
#[cfg(feature = "gpui")]
pub mod font;
#[cfg(feature = "gpui")]
pub mod icon;
#[cfg(feature = "gpui")]
pub mod logo;
#[cfg(feature = "gpui")]
pub mod lottie;
#[cfg(feature = "gpui")]
pub mod spot;

/// コンポーネントからフレームループへの要求（`requests` クレート）。
#[cfg(feature = "gpui")]
pub use requests::{Motion, cue, drive, images, link, press};

#[cfg(feature = "gpui")]
pub use emoji::{emoji, emoji_text};

#[cfg(feature = "gpui")]
pub use icon::{Icon, Weight, icon};

#[cfg(feature = "gpui")]
pub use logo::{Logo, logo};
#[cfg(feature = "gpui")]
pub use lottie::{IntroStatus, IntroWatch, RIGHT_EAR_FRAME, intro_logo, intro_wipe};

#[cfg(feature = "gpui")]
include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// パネルの影のぼかし（ガウスの σ）。オフセットなしで四方へ広がる影により、重なったパネル間の境界を示す。
pub const PANEL_SHADOW_BLUR: f32 = 8.0;
/// パネル背景をウィンドウ端から離す幅。影はパネルのテクスチャー内に描画するため、この範囲に収める。
/// GPUI は影を σ の3倍まで描画するため、同値にして影が途切れないようにする。
pub const PANEL_MARGIN: f32 = 3.0 * PANEL_SHADOW_BLUR;
/// 角枠（beam の `bracket`。吸着先のプレビューなどが使う、角丸矩形の隅だけを囲む線）の太さ（px）。
pub const BRACKET_LINE_PX: f32 = 6.0;
/// パネル面から角枠の外側までの幅（px）。面と線の間に、線の太さの2倍の隙間を空ける。
pub const BRACKET_PAD_PX: f32 = 3.0 * BRACKET_LINE_PX;
/// 角を囲む線のウィンドウの一辺（px。[`metrics::PanelMetrics::corner_handle`]）。
pub const CORNER_HANDLE_PX: u32 = 240;
/// オーバーレイ層が配置に使う、パネルの寸法。
pub const PANEL: metrics::PanelMetrics = metrics::PanelMetrics {
    margin: PANEL_MARGIN,
    radius: radius::XL,
    frame_pad: BRACKET_PAD_PX,
    corner_handle: CORNER_HANDLE_PX,
};

/// テーマの明暗。ミッドナイトとプラグインのテーマも、どちらかに属する（[`Scheme`]）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    #[default]
    Dark,
    Light,
}

impl Mode {
    pub fn toggled(self) -> Self {
        match self {
            Mode::Dark => Mode::Light,
            Mode::Light => Mode::Dark,
        }
    }
}

/// 今のアクセントの塗りの色（GPUI のグローバル）。`ui` のフレームループが設定から書く。置かれていなければ既定（青）。
#[cfg(feature = "gpui")]
impl gpui::Global for Accent {}

/// テーマの切り替えの移り変わり: 切り替えた時点の色 `from` から今の [`Scheme`] と [`Accent`] のテーマへ `start` から動いている。
#[cfg(feature = "gpui")]
struct ThemeFade {
    from: Theme,
    start: std::time::Instant,
}

#[cfg(feature = "gpui")]
impl gpui::Global for ThemeFade {}

#[cfg(feature = "gpui")]
impl Theme {
    /// 画面が描くときの今のテーマ。テーマの切り替え中は前の色から補間した色になるので、`render` で毎回引く。
    pub fn current(cx: &gpui::App) -> Theme {
        let accent = cx.try_global::<Accent>().copied().unwrap_or_default();
        let to = Scheme::current(cx).with(accent);
        match Theme::fade_progress(cx) {
            Some(t) => cx.global::<ThemeFade>().from.zip(to, |a, b| {
                components::mix(a, b, animation::Motion::Theme.ease(t))
            }),
            None => to,
        }
    }

    /// アクセントの塗りを `accent` に切り替える（[`Scheme::set`] と同じく、今の色から移る）。
    pub fn set_accent(accent: Accent, cx: &mut gpui::App) {
        if cx.try_global::<Accent>().copied().unwrap_or_default() == accent {
            return;
        }
        Theme::begin_fade(cx);
        cx.set_global(accent);
    }

    /// 今の色を起点に、移り変わりを始める（[`Motion`] が無ければ即座に切り替わる）。
    fn begin_fade(cx: &mut gpui::App) {
        if crate::drive::animated(cx) {
            let from = Theme::current(cx);
            cx.set_global(ThemeFade {
                from,
                start: drive::now(),
            });
        }
    }

    /// テーマが遷移中か。フレームループはこの間、全パネルを毎フレーム再描画する。
    pub fn fading(cx: &gpui::App) -> bool {
        Theme::fade_progress(cx).is_some()
    }

    /// 切り替えの進行度（0..1）。完了していれば `None`。
    fn fade_progress(cx: &gpui::App) -> Option<f32> {
        let fade = cx.try_global::<ThemeFade>()?;
        let t =
            animation::Motion::Theme.progress(drive::now().saturating_duration_since(fade.start));
        (t < 1.0).then_some(t)
    }
}

impl Theme {
    pub const fn of(mode: Mode) -> Theme {
        match mode {
            Mode::Dark => Theme::DARK,
            Mode::Light => Theme::LIGHT,
        }
    }

    /// アクセントの塗りと上に載る色を `accent` にしたもの（[`fill`]）。既定の色なら、そのまま。
    pub fn accented(self, mode: Mode, accent: Accent) -> Theme {
        if accent == Accent::DEFAULT {
            return self;
        }
        // 直前に生成した（ダーク, ライト）の塗り。画面は描画のたびに同じ色で参照するため、1つずつ保持すれば足りる。
        type Last = [Option<(u32, Accent, Fill)>; 2];
        thread_local! {
            static LAST: std::cell::Cell<Last> = const { std::cell::Cell::new([None; 2]) };
        }
        let (mut last, at) = (LAST.get(), usize::from(mode == Mode::Light));
        // 押下色は、このテーマの `track` と区別できるようにずらす（プラグインのテーマでは組み込みと違いうる）。
        let f = match last[at] {
            Some((track, a, f)) if (track, a) == (self.track, accent) => f,
            _ => {
                let f = fill_on(mode, self.track, accent);
                last[at] = Some((self.track, accent, f));
                LAST.set(last);
                f
            }
        };
        Theme {
            accent_solid: f.solid,
            accent_solid_hover: f.hover,
            accent_solid_active: f.active,
            on_accent: f.on,
            ..self
        }
    }

    /// `mode` のテーマの、アクセントの塗りと上に載る色を `accent` にしたもの（[`fill`]）。
    pub fn with(mode: Mode, accent: Accent) -> Theme {
        Theme::of(mode).accented(mode, accent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_differ_but_share_roles() {
        assert_ne!(Theme::DARK.neutral_base, Theme::LIGHT.neutral_base);
        assert_eq!(Theme::DARK.on_accent & 0xff, 0xff);
    }

    #[cfg(feature = "gpui")]
    #[gpui::test]
    fn current_follows_the_global_scheme(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert_eq!(Theme::current(cx), Theme::DARK, "dark until set");
            cx.set_global(Scheme::LIGHT);
            assert_eq!(Theme::current(cx), Theme::LIGHT);
        });
    }

    #[cfg(feature = "gpui")]
    #[gpui::test]
    fn setting_a_scheme_fades_every_role(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            Scheme::LIGHT.set(cx);
            assert_eq!(Theme::current(cx), Theme::LIGHT, "Motion が無ければ即座に");
            cx.set_global(Motion::default());
            Scheme::DARK.set(cx);
            assert!(Theme::fading(cx));
            drive::advance(std::time::Duration::from_millis(duration_ms::SLOW / 2));
            let mid = Theme::current(cx);
            assert_ne!(mid.background, Theme::LIGHT.background);
            assert_ne!(mid.background, Theme::DARK.background);
            drive::advance(std::time::Duration::from_millis(duration_ms::SLOW));
            assert!(!Theme::fading(cx));
            assert_eq!(Theme::current(cx), Theme::DARK);
        });
    }

    #[cfg(feature = "gpui")]
    #[gpui::test]
    fn set_accent_retints_and_fades(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let (_, red) = Accent::PRESETS[3];
            Theme::set_accent(red, cx);
            let now = Theme::current(cx);
            assert_eq!(now, Theme::with(Mode::Dark, red), "Motion が無ければ即座に");
            assert_ne!(now.accent_solid, Theme::DARK.accent_solid);
            assert_eq!(now.accent_text, Theme::DARK.accent_text, "塗りのほかは同じ");
            cx.set_global(Scheme::LIGHT);
            assert_eq!(Theme::current(cx), Theme::with(Mode::Light, red));
            // パーソナルカラーを使わないテーマには当てない。
            cx.set_global(Scheme {
                personal_color: false,
                ..Scheme::DARK
            });
            assert_eq!(Theme::current(cx), Theme::DARK);
            cx.set_global(Scheme::LIGHT);
            cx.set_global(Motion::default());
            Theme::set_accent(Accent::DEFAULT, cx);
            assert!(Theme::fading(cx));
            drive::advance(std::time::Duration::from_millis(duration_ms::SLOW));
            assert_eq!(Theme::current(cx), Theme::LIGHT);
        });
    }

    #[test]
    fn with_default_accent_is_the_token_theme_and_repeats() {
        assert_eq!(Theme::with(Mode::Dark, Accent::DEFAULT), Theme::DARK);
        let (_, pink) = Accent::PRESETS[2];
        let first = Theme::with(Mode::Light, pink);
        // 保持しているのは直前の色のみ。他の色を挟んでも、同じ色は同じテーマになる。
        assert_ne!(Theme::with(Mode::Light, Accent::PRESETS[5].1), first);
        assert_eq!(Theme::with(Mode::Light, pink), first);
        assert_ne!(first.accent_solid, Theme::LIGHT.accent_solid);
        // 塗りと上に載る色のほかは変えない。
        let rest = Theme {
            accent_solid: Theme::LIGHT.accent_solid,
            accent_solid_hover: Theme::LIGHT.accent_solid_hover,
            accent_solid_active: Theme::LIGHT.accent_solid_active,
            on_accent: Theme::LIGHT.on_accent,
            ..first
        };
        assert_eq!(rest, Theme::LIGHT);
    }

    #[test]
    fn mode_picks_theme() {
        assert_eq!(Theme::of(Mode::Dark), Theme::DARK);
        assert_eq!(Theme::of(Mode::Dark.toggled()), Theme::LIGHT);
    }

    #[test]
    fn constants_come_from_tokens() {
        assert_eq!(scale::WHITE, 0xffffffff);
        assert_eq!(radius::MD, 8.0);
        assert_eq!(duration_ms::NORMAL, 200);
    }

    #[cfg(feature = "gpui")]
    #[gpui::test]
    fn reduced_motion_switches_the_theme_without_a_fade(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Motion::default());
            drive::set_reduced(true, cx);
            Scheme::LIGHT.set(cx);
            assert!(!Theme::fading(cx));
            assert_eq!(Theme::current(cx), Theme::LIGHT);
            drive::set_reduced(false, cx);
            Scheme::DARK.set(cx);
            assert!(Theme::fading(cx), "解除すれば移り変わる");
        });
    }
}
