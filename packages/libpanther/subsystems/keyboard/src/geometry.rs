//! xkeyboard-config の pc104 / pc105 / jp106 に対応するキー名と物理配置（1u 単位）。
use super::Keyboard;

/// キーボードの種別。設定ファイルの `keyboard.kind` では `full` / `tenkeyless` / `compact`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardType {
    Full,
    /// 既定。設定ファイルで種類を選んでいなければこれ。
    #[default]
    Tenkeyless,
    Compact,
}

impl KeyboardType {
    pub const ALL: [Self; 3] = [Self::Full, Self::Tenkeyless, Self::Compact];
    pub fn width(self) -> f32 {
        match self {
            Self::Full => 23.,
            Self::Tenkeyless => 18.5,
            Self::Compact => 15.,
        }
    }
    /// どの種類も F キーの段があり、その下に隙間を空けずに数字の段が続く。
    pub fn height(self) -> f32 {
        6.
    }
}

#[derive(Clone, Debug)]
pub struct Keycap {
    pub name: String,
    pub code: u16,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub shape: KeyShape,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyShape {
    Rectangle,
    /// 上段 1.5u、下段 1.25u の ISO / JIS Enter キー。
    SteppedEnter,
}

impl Keycap {
    /// ギャップを輪郭の両側に半分ずつ配分し、凹角部分でも隣接キーと同一間隔を維持する。
    pub fn outline(&self, unit: f32, gap: f32) -> Vec<(f32, f32)> {
        let (w, h) = (self.width * unit - gap, self.height * unit - gap);
        match self.shape {
            KeyShape::Rectangle => vec![(0., 0.), (w, 0.), (w, h), (0., h)],
            KeyShape::SteppedEnter => vec![
                (0., 0.),
                (w, 0.),
                (w, h),
                (unit * 0.25, h),
                (unit * 0.25, unit - gap),
                (0., unit - gap),
            ],
        }
    }

    /// キーが占有する領域を返す。Enter キーの左下の空白はヒット領域に含めない。
    pub fn regions(&self) -> Vec<(f32, f32, f32, f32)> {
        match self.shape {
            KeyShape::Rectangle => vec![(self.x, self.y, self.width, self.height)],
            KeyShape::SteppedEnter => vec![
                (self.x, self.y, self.width, 1.),
                (
                    self.x + 0.25,
                    self.y + 1.,
                    self.width - 0.25,
                    self.height - 1.,
                ),
            ],
        }
    }
}

/// Enter が 6 角形（ISO / JIS）か。
pub fn stepped_enter(keyboard: &Keyboard) -> bool {
    keyboard.layout.name == "jp" || iso(keyboard)
}

fn iso(keyboard: &Keyboard) -> bool {
    !matches!(keyboard.layout.model(), "pc104" | "jp106" | "kr106")
}

/// `stretch`（1u）は右端を伸ばす量で、[`Keyboard::stretch`] で整える（6 角形の Enter のときだけ伸ばす）。
/// メインのキーの右端に並ぶキー（Backspace・Enter・右 Shift・右 Ctrl）を右へ伸ばし、その右のキーを右へずらす。
/// F キーの段は伸ばさない。
pub fn keycaps(keyboard: &Keyboard, kind: KeyboardType, stretch: f32) -> Vec<Keycap> {
    let stretch = keyboard.stretch(stretch);
    let mut caps = Vec::new();
    let mut add = |name: &str, x, y, width, height| {
        if let Some(code) = keyboard.code(name) {
            caps.push(Keycap {
                name: name.into(),
                code,
                x,
                y,
                width,
                height,
                shape: if name == "RTRN" && height == 2. {
                    KeyShape::SteppedEnter
                } else {
                    KeyShape::Rectangle
                },
            });
        }
    };
    let y = 1.;
    let jis = keyboard.layout.name == "jp";
    let iso = iso(keyboard);
    let e = stretch;
    // 右端に並ぶキー（Backspace・Enter・右 Shift・右 Ctrl）は、共通の右端から左端を引いた幅にする（左端と幅を
    // 足した右端が、浮動小数点の丸めでも `Keyboard::width` と同じになるように）。
    let right = 15. + e;
    add("TLDE", 0., y, 1., 1.);
    for i in 1..=12 {
        add(&format!("AE{i:02}"), i as f32, y, 1., 1.);
    }
    if jis {
        add("AE13", 13., y, 1., 1.);
    }
    let bksp = if jis { 14. } else { 13. };
    add("BKSP", bksp, y, right - bksp, 1.);
    add("TAB", 0., y + 1., 1.5, 1.);
    for i in 1..=12 {
        add(&format!("AD{i:02}"), 0.5 + i as f32, y + 1., 1., 1.);
    }
    if iso || jis {
        add("RTRN", 13.5, y + 1., right - 13.5, 2.);
    } else {
        add("BKSL", 13.5, y + 1., 1.5, 1.);
    }
    add("CAPS", 0., y + 2., 1.75, 1.);
    for i in 1..=11 {
        add(&format!("AC{i:02}"), 0.75 + i as f32, y + 2., 1., 1.);
    }
    if iso || jis {
        add("BKSL", 12.75, y + 2., 1., 1.);
    } else {
        add("RTRN", 12.75, y + 2., 2.25, 1.);
    }
    add("LFSH", 0., y + 3., if iso { 1.25 } else { 2.25 }, 1.);
    if iso {
        add("LSGT", 1.25, y + 3., 1., 1.);
    }
    for i in 1..=10 {
        add(&format!("AB{i:02}"), 1.25 + i as f32, y + 3., 1., 1.);
    }
    if jis {
        add("AB11", 12.25, y + 3., 1., 1.);
    }
    let rtsh = if jis { 13.25 } else { 12.25 };
    add("RTSH", rtsh, y + 3., right - rtsh, 1.);
    for (name, x) in [("LCTL", 0.), ("LWIN", 1.25), ("LALT", 2.5)] {
        add(name, x, y + 4., 1.25, 1.);
    }
    if jis {
        add("MUHE", 3.75, y + 4., 1., 1.);
        add("SPCE", 4.75, y + 4., 3.5, 1.);
        add("HENK", 8.25, y + 4., 1., 1.);
        add("HKTG", 9.25, y + 4., 1., 1.);
        add("RALT", 10.25, y + 4., 1., 1.);
    } else {
        add("SPCE", 3.75, y + 4., 6.25, 1.);
        add("RALT", 10., y + 4., 1.25, 1.);
    }
    for (name, x) in [("RWIN", 11.25), ("MENU", 12.5)] {
        add(name, x, y + 4., 1.25, 1.);
    }
    add("RCTL", 13.75, y + 4., right - 13.75, 1.);
    // F キーの段。どの種類も Esc と F1〜F12 を間を空けずに並べ、メインのキーの右端の 1u（伸ばした分も含む）に
    // パネルのボタン（閉じる）を置く。13 キーでは 2u 余るので、余りの 1u は Esc を伸ばして埋める（Esc は 2u）。
    add("ESC", 0., 0., 2., 1.);
    for i in 1..=12 {
        add(&format!("FK{i:02}"), i as f32 + 1., 0., 1., 1.);
    }
    // メインのキー・矢印と上の 9 キー・テンキーの塊の間は 0.5u 空ける。段は数字の段（`y`）に揃える。
    if kind != KeyboardType::Compact {
        for (name, x, yy) in [
            ("PRSC", 15.5, 0.),
            ("SCLK", 16.5, 0.),
            ("PAUS", 17.5, 0.),
            ("INS", 15.5, y),
            ("HOME", 16.5, y),
            ("PGUP", 17.5, y),
            ("DELE", 15.5, y + 1.),
            ("END", 16.5, y + 1.),
            ("PGDN", 17.5, y + 1.),
            ("UP", 16.5, y + 3.),
            ("LEFT", 15.5, y + 4.),
            ("DOWN", 16.5, y + 4.),
            ("RGHT", 17.5, y + 4.),
        ] {
            add(name, x + e, yy, 1., 1.);
        }
    }
    if kind == KeyboardType::Full {
        for (name, x, yy, w, h) in [
            ("NMLK", 19., y, 1., 1.),
            ("KPDV", 20., y, 1., 1.),
            ("KPMU", 21., y, 1., 1.),
            ("KPSU", 22., y, 1., 1.),
            ("KP7", 19., y + 1., 1., 1.),
            ("KP8", 20., y + 1., 1., 1.),
            ("KP9", 21., y + 1., 1., 1.),
            ("KPAD", 22., y + 1., 1., 2.),
            ("KP4", 19., y + 2., 1., 1.),
            ("KP5", 20., y + 2., 1., 1.),
            ("KP6", 21., y + 2., 1., 1.),
            ("KP1", 19., y + 3., 1., 1.),
            ("KP2", 20., y + 3., 1., 1.),
            ("KP3", 21., y + 3., 1., 1.),
            ("KPEN", 22., y + 3., 1., 2.),
            ("KP0", 19., y + 4., 2., 1.),
            ("KPDL", 21., y + 4., 1., 1.),
        ] {
            add(name, x + e, yy, w, h);
        }
    }
    caps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Database, Layout};
    #[test]
    fn types_have_distinct_keys_and_no_overlaps() {
        let db = Database::bundled().unwrap();
        for (layout, stretch) in [("us", 0.), ("de", 0.), ("jp", 0.), ("de", 1.), ("jp", 0.5)] {
            let keyboard = db.keyboard(&Layout::new(layout, "")).unwrap();
            for kind in KeyboardType::ALL {
                let keys = keyboard.keycaps(kind, stretch);
                let width = keyboard.width(kind, stretch);
                assert_eq!(width, kind.width() + stretch);
                assert_eq!(
                    keys.iter().any(|k| k.name == "KP7"),
                    kind == KeyboardType::Full
                );
                assert!(keys.iter().any(|k| k.name == "FK12"));
                assert_eq!(
                    keys.iter().any(|k| k.name == "PRSC"),
                    kind != KeyboardType::Compact
                );
                for (i, a) in keys.iter().enumerate() {
                    assert!(
                        a.x + a.width <= width && a.y + a.height <= kind.height(),
                        "{layout}: {}",
                        a.name
                    );
                    for b in &keys[i + 1..] {
                        for (x, y, w, h) in a.regions() {
                            for (xx, yy, ww, hh) in b.regions() {
                                assert!(
                                    x + w <= xx || xx + ww <= x || y + h <= yy || yy + hh <= y,
                                    "{layout}: {} overlaps {}",
                                    a.name,
                                    b.name
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn jis_enter_keeps_the_same_gap_at_the_top_and_the_step() {
        let db = Database::bundled().unwrap();
        let keyboard = db.keyboard(&crate::Layout::new("jp", "")).unwrap();
        let keys = keyboard.keycaps(KeyboardType::Compact, 0.);
        let enter = keys.iter().find(|k| k.name == "RTRN").unwrap();
        let bracket = keys.iter().find(|k| k.name == "AD12").unwrap();
        let backslash = keys.iter().find(|k| k.name == "BKSL").unwrap();
        assert_eq!(enter.shape, KeyShape::SteppedEnter);
        for gap in [0., 4., 8., 16.] {
            let outline = enter.outline(64., gap);
            assert_eq!(
                outline,
                vec![
                    (0., 0.),
                    (96. - gap, 0.),
                    (96. - gap, 128. - gap),
                    (16., 128. - gap),
                    (16., 64. - gap),
                    (0., 64. - gap)
                ]
            );
            let top_left = enter.x * 64. + gap / 2.;
            let bracket_right = (bracket.x + bracket.width) * 64. - gap / 2.;
            let lower_left = top_left + outline[3].0;
            let backslash_right = (backslash.x + backslash.width) * 64. - gap / 2.;
            assert_eq!(top_left - bracket_right, gap);
            assert_eq!(lower_left - backslash_right, gap);
        }
    }

    /// 右端を伸ばすと、6 角形の Enter（ISO / JIS）の右側と同じ右端に並ぶキーが伸び、右端が揃ったまま、
    /// その右のキーがずれる。左側と F キーの段は動かない。長方形の Enter（ANSI）では何も変わらない。
    #[test]
    fn stretching_widens_the_stepped_enter_and_the_keys_on_its_right_edge() {
        let db = Database::bundled().unwrap();
        let right = |keys: &[Keycap], name: &str| {
            let key = keys.iter().find(|k| k.name == name).unwrap();
            key.x + key.width
        };
        for (layout, edge) in [
            ("de", ["BKSP", "RTRN", "RTSH", "RCTL"].as_slice()),
            ("jp", ["BKSP", "RTRN", "RTSH", "RCTL"].as_slice()),
        ] {
            let keyboard = db.keyboard(&Layout::new(layout, "")).unwrap();
            assert!(keyboard.stepped_enter(), "{layout}");
            let before = keyboard.keycaps(KeyboardType::Full, 0.);
            let after = keyboard.keycaps(KeyboardType::Full, 0.75);
            assert_eq!(keyboard.width(KeyboardType::Full, 0.75), 23.75);
            for name in edge {
                assert_eq!(right(&before, name), 15., "{layout}: {name}");
                assert_eq!(right(&after, name), 15.75, "{layout}: {name}");
            }
            for (a, b) in before.iter().zip(&after) {
                assert_eq!(a.name, b.name);
                let shift = b.x - a.x;
                if edge.contains(&a.name.as_str()) {
                    assert_eq!(
                        (shift, b.width - a.width),
                        (0., 0.75),
                        "{layout}: {}",
                        a.name
                    );
                } else if a.x >= 15. {
                    assert_eq!((shift, b.width), (0.75, a.width), "{layout}: {}", a.name);
                } else {
                    assert_eq!((shift, b.width), (0., a.width), "{layout}: {}", a.name);
                }
            }
        }
        // 直に呼んでも、伸ばすのは上限（1u）まで。大きすぎる値でキーが重ならない。
        let keyboard = db.keyboard(&Layout::new("de", "")).unwrap();
        for (asked, stretch) in [(-1., 0.), (f32::NAN, 0.), (1.5, 1.), (16_777_216., 1.)] {
            assert_eq!(keyboard.stretch(asked), stretch, "{asked}");
        }
        let place = |stretch: f32| -> Vec<_> {
            keyboard
                .keycaps(KeyboardType::Full, stretch)
                .into_iter()
                .map(|k| (k.name, k.x, k.width))
                .collect()
        };
        assert_eq!(place(16_777_216.), place(1.));
        let keyboard = db.keyboard(&Layout::new("us", "")).unwrap();
        assert!(!keyboard.stepped_enter());
        assert_eq!(keyboard.stretch(1.), 0.);
        assert_eq!(keyboard.width(KeyboardType::Full, 1.), 23.);
        let (before, after) = (
            keyboard.keycaps(KeyboardType::Full, 0.),
            keyboard.keycaps(KeyboardType::Full, 1.),
        );
        // 直に呼んでも ANSI は伸びない。
        for (a, b) in keycaps(&keyboard, KeyboardType::Full, 1.)
            .iter()
            .zip(&after)
        {
            assert_eq!((a.x, a.width), (b.x, b.width), "us: {}", a.name);
        }
        for (a, b) in before.iter().zip(&after) {
            assert_eq!((a.x, a.width), (b.x, b.width), "us: {}", a.name);
        }
    }
}
