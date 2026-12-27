//! パネルの役割: オーバーレイのキーは番号（`app.panel.3`）のため、大きさと画像のピクセル数で識別する。シナリオの `[[role]]` で
//! 足した決まりを先に、[`DEFAULTS`] を後に、上から順に調べて最初に合ったものにする。

use serde::Deserialize;

use crate::Panel;

/// ルールの1つ。書いた条件をすべて満たすパネルがこの役割になる（条件を書かなければ、どのパネルも一致する）。
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// 役割の名前（シナリオの `point`、`panel`、`panels` などで使う）
    pub name: String,
    /// 書き出さないもの（指したときの画像、暗転の幕など）。どこにも写さない
    #[serde(default)]
    pub skip: bool,
    /// オーバーレイの鍵がこの文字列を含む
    pub key: Option<String>,
    /// 画像のピクセル数（幅、高さ）がこのどれか
    pub pixels: Option<Vec<[u32; 2]>>,
    /// 幅（m）がこの範囲（下限を含み、上限を含まない）
    pub width: Option<[f32; 2]>,
    /// 高さ（m）がこの範囲（下限を含み、上限を含まない）
    pub height: Option<[f32; 2]>,
    /// 画像が横長の帯（幅が高さの3倍より大きい）か
    pub wide: Option<bool>,
}

/// 決まった役割。上から順に調べる。
pub const DEFAULTS: &str = r#"
# 指したときの絵（beam クレート）と暗転の幕は写さない
[[role]]
name = "veil"
skip = true
key = ".veil"

[[role]]
name = "cursor"
skip = true
key = "cursor"

[[role]]
name = "laser"
skip = true
height = [0.0, 0.01]

# レーザー、カーソル、ドラッグ、ツールチップ、ドックの影の画素数
[[role]]
name = "pointer"
skip = true
pixels = [[1024, 64], [240, 240], [400, 400], [640, 256], [400, 372]]

# チュートリアルの案内（dashboard の COACH_PX）と、セットアップの画面
[[role]]
name = "coach"
pixels = [[640, 640]]

[[role]]
name = "wizard"
pixels = [[1152, 864]]

[[role]]
name = "wrist"
width = [0.0, 0.2]

# 横長の帯は 2 つ。ダッシュボードのバーは、並ぶボタンの数で幅が変わる。はめた画面のナビゲーションバーは、絵が 528x118 で
# 一定（遠いものは 1/2、1/4、1/8 で描く）
[[role]]
name = "nav-bar"
pixels = [[528, 118], [264, 59], [132, 29], [66, 14]]

[[role]]
name = "dashboard"
wide = true

# 残りは、はめた画面（ミラーリング、デスクトップ、アプリ）
[[role]]
name = "screen"
"#;

impl Role {
    fn matches(&self, panel: &Panel) -> bool {
        let within = |range: Option<[f32; 2]>, v: Option<f32>| {
            range.is_none_or(|[lo, hi]| v.is_some_and(|v| (lo..hi).contains(&v)))
        };
        let texture = panel.texture.as_deref();
        let size = texture.map(|t| [t.width, t.height]);
        self.key
            .as_ref()
            .is_none_or(|k| panel.key.contains(k.as_str()))
            && self
                .pixels
                .as_ref()
                .is_none_or(|p| size.is_some_and(|s| p.contains(&s)))
            && within(self.width, Some(panel.width_m))
            && within(self.height, panel.height())
            && self
                .wide
                .is_none_or(|wide| size.is_some_and(|[w, h]| (w > h * 3) == wide))
    }
}

/// 役割の決まりの並び。
#[derive(Clone, Debug)]
pub struct Roles(Vec<Role>);

#[derive(Deserialize)]
struct Table {
    role: Vec<Role>,
}

impl Roles {
    /// `extra` を先に、[`DEFAULTS`] を後に調べる。
    pub fn new(extra: &[Role]) -> Self {
        let defaults: Table = toml::from_str(DEFAULTS).expect("the default roles parse");
        Self(extra.iter().cloned().chain(defaults.role).collect())
    }

    /// パネルの役割。画像がない、写さないもの（`skip`）、どれにも合わないなら `None`。
    pub fn of(&self, panel: &Panel) -> Option<&str> {
        panel.texture.as_ref()?;
        let role = self.0.iter().find(|r| r.matches(panel))?;
        (!role.skip).then_some(role.name.as_str())
    }

    /// 写す役割の名前（`skip` でないもの）。
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter(|r| !r.skip).map(|r| r.name.as_str())
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names().any(|n| n == name)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::Image;

    fn panel(key: &str, width_m: f32, px: (u32, u32)) -> Panel {
        Panel {
            key: key.into(),
            width_m,
            texture: Some(Arc::new(Image::new(px.0, px.1))),
            ..Panel::default()
        }
    }

    #[test]
    fn the_app_panels_are_told_apart_by_size() {
        // 実際のアプリで見えるパネル（キー、幅、ピクセル数）
        let roles = Roles::new(&[]);
        let cases = [
            (panel("app.panel.0", 0.112, (448, 448)), Some("wrist")),
            (panel("app.panel.7", 0.3, (1024, 64)), None),
            (panel("app.panel.10", 0.47, (640, 256)), None),
            (panel("app.panel.13", 1.024, (1024, 118)), Some("dashboard")),
            // バーの幅はボタンの数で変わり、出ている途中はさらに縮む
            (panel("app.panel.13", 0.8, (1024, 118)), Some("dashboard")),
            (panel("app.panel.13", 0.45, (450, 118)), Some("dashboard")),
            (panel("app.veil", 5000.0, (1, 1)), None),
            (panel("app.panel.15", 1.365, (1920, 1080)), Some("screen")),
            (panel("app.panel.16", 0.362, (528, 118)), Some("nav-bar")),
            (panel("app.panel.16", 1.2, (264, 59)), Some("nav-bar")),
            (panel("app.os-cursor.Right", 0.045, (512, 512)), None),
            (panel("app.panel.12", 0.512, (640, 640)), Some("coach")),
            (panel("app.panel.3", 1.152, (1152, 864)), Some("wizard")),
        ];
        for (panel, role) in cases {
            assert_eq!(roles.of(&panel), role, "{}", panel.key);
        }
        let laser = Panel {
            height_m: Some(0.002),
            ..panel("app.panel.8", 0.5, (16, 16))
        };
        assert_eq!(roles.of(&laser), None);
        assert_eq!(roles.of(&Panel::default()), None, "no texture");
    }

    #[test]
    fn the_script_roles_come_first() {
        let keyboard = Role {
            name: "keyboard".into(),
            pixels: Some(vec![[1200, 400]]),
            ..Role::default()
        };
        // 決まった役割を写さないことにもできる
        let coach = Role {
            name: "coach".into(),
            skip: true,
            pixels: Some(vec![[640, 640]]),
            ..Role::default()
        };
        let roles = Roles::new(&[keyboard, coach]);
        assert_eq!(
            roles.of(&panel("app.panel.20", 0.6, (1200, 400))),
            Some("keyboard")
        );
        assert_eq!(roles.of(&panel("app.panel.21", 0.4, (640, 640))), None);
        // 32:9 の超横長モニター（height_m は None）でも、画像から算出した高さで nav-bar より先に screen と識別できる
        let wide_screen = Role {
            name: "screen".into(),
            wide: Some(true),
            height: Some([0.15, 5.0]),
            ..Role::default()
        };
        let roles_with_wide = Roles::new(&[wide_screen]);
        assert_eq!(
            roles_with_wide.of(&panel("app.panel.22", 1.0, (5120, 1440))),
            Some("screen")
        );
        assert_eq!(
            roles_with_wide.of(&panel("app.panel.23", 0.362, (528, 118))),
            Some("nav-bar")
        );
        assert!(roles.contains("keyboard") && roles.contains("screen"));
        assert!(!roles.contains("veil"));
    }

    #[test]
    fn every_condition_must_hold() {
        let role = Role {
            name: "x".into(),
            key: Some("panel".into()),
            width: Some([0.5, 1.0]),
            height: Some([0.1, 0.2]),
            wide: Some(false),
            ..Role::default()
        };
        let ok = Panel {
            height_m: Some(0.15),
            ..panel("app.panel.1", 0.6, (10, 10))
        };
        assert!(role.matches(&ok));
        for bad in [
            Panel {
                key: "app.veil".into(),
                ..ok.clone()
            },
            Panel {
                width_m: 1.0,
                ..ok.clone()
            },
            Panel {
                height_m: None,
                ..ok.clone()
            },
            Panel {
                texture: Some(Arc::new(Image::new(40, 10))),
                ..ok.clone()
            },
            Panel {
                texture: None,
                ..ok.clone()
            },
        ] {
            assert!(!role.matches(&bad), "{bad:?}");
        }
    }
}
