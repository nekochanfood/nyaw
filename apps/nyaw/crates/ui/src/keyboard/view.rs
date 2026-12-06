use super::{InputRouting, KeyboardInput, send_key, system_keyboard};
use design::{
    Theme,
    components::{self, Variant},
    font_size, spacing,
};
use gpui::{App, Context, Window, div, prelude::*, px, rgba, uniform_list};
use kernel::{
    PanelId,
    subsystems::{
        keyboard::{self, Keyboard, KeyboardType, Layout},
        os::keyboard::Settings,
    },
};
use std::time::Duration;

pub(super) const KEY_UNIT: f32 = 64.;

/// キー押下音。押下したキーの位置（パネル内座標）から再生する。
const TAP_SOUND: &[u8] = include_bytes!("../../assets/keyboard/tap.wav");
const ENTER_SOUND: &[u8] = include_bytes!("../../assets/keyboard/enter.wav");
const BACKSPACE_SOUND: &[u8] = include_bytes!("../../assets/keyboard/backspace.wav");
const SPACEBAR_SOUND: &[u8] = include_bytes!("../../assets/keyboard/spacebar.wav");
/// 押下ごとのピッチ揺らぎ幅（再生速度倍率 1 ± この値）。同一音の反復が機械的に聞こえることを防ぐ。
const PITCH_JITTER: f32 = 0.1;

/// XKB キー名に対応する音素。Enter・Backspace・Space のみ専用音、他は共通音。
fn key_sound(name: &str) -> &'static [u8] {
    match name {
        "RTRN" | "KPEN" => ENTER_SOUND,
        "BKSP" => BACKSPACE_SOUND,
        "SPCE" => SPACEBAR_SOUND,
        _ => TAP_SOUND,
    }
}

/// 1 ± [`PITCH_JITTER`] の範囲の一様乱数。乱数クレートを使用せず、標準ライブラリのハッシュ乱数シードを利用する。
fn jittered_pitch() -> f32 {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyAppearance {
    pub gap: f32,
    pub corner_radius: f32,
}
impl Default for KeyAppearance {
    fn default() -> Self {
        Self::for_type(KeyboardType::Full)
    }
}
impl KeyAppearance {
    pub fn for_type(kind: KeyboardType) -> Self {
        let (gap, corner_radius) = match kind {
            KeyboardType::Full => (
                design::keyboard::full::GAP,
                design::keyboard::full::CORNER_RADIUS,
            ),
            KeyboardType::Tenkeyless => (
                design::keyboard::tenkeyless::GAP,
                design::keyboard::tenkeyless::CORNER_RADIUS,
            ),
            KeyboardType::Compact => (
                design::keyboard::compact::GAP,
                design::keyboard::compact::CORNER_RADIUS,
            ),
        };
        Self { gap, corner_radius }
    }
    pub fn normalized(self) -> Self {
        Self {
            gap: if self.gap.is_finite() {
                self.gap.clamp(0., 16.)
            } else {
                Self::default().gap
            },
            corner_radius: if self.corner_radius.is_finite() {
                self.corner_radius.max(0.)
            } else {
                Self::default().corner_radius
            },
        }
    }
}

/// 任意の画面に配置可能なキーボード。配列は共有データベースからバックグラウンドスレッドで構築し、入力先の決定は UI に委ねる。
pub struct KeyboardView {
    /// このキーボードが配置されているパネル（キー音の再生先）。
    panel: PanelId,
    pub target: PanelId,
    /// プレビューモード: キー押下と音再生は可能だが、入力文字はどこにも送出しない（[`Self::preview`]）。
    pub preview: bool,
    /// キー 1u のサイズ（px。既定値は実寸の [`KEY_UNIT`]）。隙間・角丸・文字サイズもこれに比例する。
    pub unit: f32,
    pub appearance: Option<KeyAppearance>,
    pub show_settings: bool,
    pub keyboard: Option<Keyboard>,
    pub layouts: Vec<Layout>,
    /// 現在の種類。全体設定（`keyboard`）に従い、設定変更時に切り替わる。
    pub kind: KeyboardType,
    /// 最後に参照した全体設定の種類（変更時のみ [`Self::kind`] に反映する）。
    seen_kind: KeyboardType,
    pub automatic: bool,
    pub loading: bool,
    pub error: Option<String>,
    settings: Settings,
    requested: Layout,
    generation: u64,
    picker: bool,
    repeating: Option<(u16, KeyboardInput, u64)>,
    repeat_id: u64,
}

impl KeyboardView {
    pub fn new(panel: PanelId, cx: &mut Context<Self>) -> Self {
        let kind = preferences::get(cx).keyboard;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if this
                    .update(cx, |this, cx| {
                        if this.poll(cx) {
                            crate::notify(panel, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut view = Self {
            panel,
            target: panel,
            preview: false,
            unit: KEY_UNIT,
            appearance: None,
            show_settings: true,
            keyboard: None,
            layouts: Vec::new(),
            kind,
            seen_kind: kind,
            automatic: true,
            loading: true,
            error: None,
            settings: Settings::default(),
            requested: Layout::default(),
            generation: 0,
            picker: false,
            repeating: None,
            repeat_id: 0,
        };
        view.select_layout(Layout::new("us", ""), cx);
        view
    }

    /// プレビュー用キーボード: `panel` 内に配置する。現在の設定（種類・OS 配列・キー音）に従い、キー押下と音再生は可能だが
    /// 入力文字は送出しない。キーサイズ（[`Self::unit`]）は配置側（[`super::preview`]）が表示領域に合わせて決定する。
    pub fn preview(panel: PanelId, cx: &mut Context<Self>) -> Self {
        Self {
            preview: true,
            show_settings: false,
            ..Self::new(panel, cx)
        }
    }

    /// `layout` をバックグラウンドスレッドで構築し、完了時に（その間に他の配列を要求していなければ）即座に反映して再描画する。
    pub fn select_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        self.generation += 1;
        self.requested = layout.clone();
        self.loading = true;
        self.error = None;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    keyboard::shared()
                        .as_ref()
                        .map_err(Clone::clone)
                        .and_then(|db| db.keyboard(&layout))
                })
                .await;
            let _ = this.update(cx, |this, cx| this.loaded(generation, result, cx));
        })
        .detach();
    }

    /// 要求した配列の構築が完了した。後続の別配列要求が存在する、または読み込み待ちでない（テストが直接設定した）場合は破棄する。
    fn loaded(
        &mut self,
        generation: u64,
        result: Result<Keyboard, String>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation || !self.loading {
            return;
        }
        self.loading = false;
        if self.layouts.is_empty()
            && let Ok(db) = keyboard::shared()
        {
            self.layouts = db.layouts.clone();
        }
        match result {
            Ok(mut keyboard) => {
                if self.automatic {
                    keyboard.sync_locks(self.settings.caps_lock, self.settings.num_lock);
                }
                self.keyboard = Some(keyboard);
            }
            Err(error) => self.error = Some(error),
        }
        crate::notify(self.panel, cx);
    }

    pub fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        let settings = system_keyboard(cx);
        if self.settings == settings {
            return false;
        }
        self.settings = settings;
        if self.automatic {
            self.follow_system(cx);
            if let Some(keyboard) = &mut self.keyboard {
                keyboard.sync_locks(self.settings.caps_lock, self.settings.num_lock);
            }
        }
        true
    }

    fn follow_system(&mut self, cx: &mut Context<Self>) {
        let layout = self
            .settings
            .layout
            .as_ref()
            .map(|(name, variant)| Layout::new(name, variant))
            .or_else(|| {
                self.settings
                    .layout_description
                    .as_ref()
                    .and_then(|description| {
                        self.layouts
                            .iter()
                            .find(|l| l.description == *description)
                            .cloned()
                    })
            });
        if let Some(layout) = layout
            && (layout.name != self.requested.name || layout.variant != self.requested.variant)
        {
            self.select_layout(layout, cx);
        }
    }

    /// 配列が読み込み済みでキー入力を受け付け可能。プレビューは送出先がないため、OS 配列が未取得でも押下可能。
    fn ready(&self) -> bool {
        let unmatched = self.automatic && self.settings.layout.is_none();
        !self.loading && self.error.is_none() && (self.preview || !unmatched)
    }

    pub fn press(&mut self, code: u16, cx: &mut App) -> Option<KeyboardInput> {
        if !self.ready() {
            return None;
        }
        if let Some(keyboard) = &mut self.keyboard
            && let Some(stroke) = keyboard.click(code)
        {
            let input = KeyboardInput {
                stroke,
                layout: keyboard.layout.clone(),
            };
            if !self.preview {
                send_key(self.target, input.clone(), cx);
            }
            return Some(input);
        }
        None
    }

    /// 押下中のキーを解放する（解放位置がキー外でも有効）。キーリピートを停止する。
    fn release(&mut self, code: u16) {
        if self
            .repeating
            .as_ref()
            .is_some_and(|(key, _, _)| *key == code)
        {
            self.repeating = None;
        }
    }

    fn press_down(
        &mut self,
        code: u16,
        sound: &'static [u8],
        at: kernel::Vec2,
        cx: &mut Context<Self>,
    ) {
        let toggle = self.keyboard.as_ref().is_some_and(|k| k.is_toggle(code));
        let ready = self.ready();
        let input = self.press(code, cx);
        // Ctrl・Shift 等のトグルキーは文字を生成しない（状態変更のみ）が、押下フィードバックとして音を再生する。
        // 再生有無・音量は全体設定（`key_sound` / `key_sound_volume`）に従う。
        let preferences = preferences::get(cx);
        if preferences.key_sound && (input.is_some() || (toggle && ready)) {
            let play = kernel::PanelCommand::PlayAt {
                sound: kernel::audio::Sound::Wav(sound),
                at,
                pitch: jittered_pitch(),
                volume: preferences.key_sound_volume,
            };
            crate::command(self.panel, play, cx);
        }
        cx.notify();
        // プレビューは入力を送出しないため、長押ししてもリピートしない。
        let repeats = |i: &KeyboardInput| !toggle && !i.stroke.shortcut() && !i.stroke.composing;
        let Some(input) = input.filter(|i| !self.preview && repeats(i)) else {
            return;
        };
        self.repeat_id = self.repeat_id.wrapping_add(1);
        let repeat_id = self.repeat_id;
        self.repeating = Some((code, input, repeat_id));
        cx.spawn(async move |this, cx| {
            let mut delay = Duration::from_millis(500);
            loop {
                cx.background_executor().timer(delay).await;
                if !this
                    .update(cx, |this, cx| {
                        let Some((_, input, _)) = this
                            .repeating
                            .as_ref()
                            .filter(|(key, _, id)| *key == code && *id == repeat_id)
                        else {
                            return false;
                        };
                        send_key(this.target, input.clone(), cx);
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
                delay = Duration::from_millis(50);
            }
        })
        .detach();
    }
}

impl Render for KeyboardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = cx
            .try_global::<preferences::State>()
            .map_or(self.seen_kind, |s| s.current.keyboard);
        if want != self.seen_kind {
            (self.seen_kind, self.kind) = (want, want);
            if let Some(keyboard) = &mut self.keyboard {
                keyboard.reset();
            }
        }
        let theme = Theme::current(cx);
        let selected = self
            .layouts
            .iter()
            .find(|l| l.name == self.requested.name && l.variant == self.requested.variant)
            .map(|l| l.description.clone())
            .unwrap_or_else(|| self.requested.description.clone());
        let controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(spacing::SM))
            .child(
                components::button(
                    &theme,
                    "keyboard-auto",
                    i18n::t(cx, "keyboard.follow"),
                    Variant::Default,
                )
                .selected(self.automatic)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.automatic = !this.automatic;
                    if this.automatic {
                        this.follow_system(cx);
                    }
                    cx.notify();
                })),
            )
            .child(
                components::button(&theme, "keyboard-layout", selected, Variant::Default)
                    .selected(self.picker)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.picker = !this.picker;
                        cx.notify();
                    })),
            )
            .children(KeyboardType::ALL.map(|kind| {
                let (id, label) = match kind {
                    KeyboardType::Full => ("keyboard-full", "keyboard.full"),
                    KeyboardType::Tenkeyless => ("keyboard-tkl", "keyboard.tkl"),
                    KeyboardType::Compact => ("keyboard-compact", "keyboard.compact"),
                };
                // 全体設定を変更する（フレームループが反映し、再描画時に [`Self::kind`] へ伝播する）。
                components::button(&theme, id, i18n::t(cx, label), Variant::Default)
                    .selected(self.kind == kind)
                    .on_click(move |_, _, cx| {
                        preferences::set(preferences::Preference::Keyboard(kind), cx)
                    })
            }))
            .child(
                components::button(
                    &theme,
                    "keyboard-reset",
                    i18n::t(cx, "keyboard.reset"),
                    Variant::Default,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(keyboard) = &mut this.keyboard {
                        keyboard.reset();
                    }
                    cx.notify();
                })),
            );
        let target = i18n::tf(cx, "keyboard.target", &[("panel", &self.target)]);
        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(spacing::SM))
            .when(self.show_settings, |root| root.child(controls))
            .when(self.show_settings, |root| {
                root.child(
                    div()
                        .debug_selector(|| "keyboard-target".into())
                        .child(target),
                )
            })
            .when(self.show_settings, |root| {
                root.child(
                    div()
                        .debug_selector(|| "keyboard-ime".into())
                        .text_size(px(font_size::SM))
                        .child(self.settings.input_method.clone()),
                )
            });
        if self.picker {
            root = root.child(
                uniform_list(
                    "keyboard-layout-list",
                    self.layouts.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        let theme = Theme::current(cx);
                        range
                            .map(|index| {
                                let layout = this.layouts[index].clone();
                                let id = format!("layout-{}-{}", layout.name, layout.variant);
                                let label = format!(
                                    "{} · {}{}",
                                    layout.description,
                                    layout.name,
                                    if layout.variant.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" / {}", layout.variant)
                                    }
                                );
                                div().h(px(62.)).w_full().child(
                                    components::button(&theme, id, label, Variant::Default)
                                        .w_full()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.automatic = false;
                                            this.picker = false;
                                            this.select_layout(layout.clone(), cx);
                                            cx.notify();
                                        })),
                                )
                            })
                            .collect()
                    }),
                )
                .h(px(248.))
                .w_full(),
            );
        }
        if self.show_settings && self.loading {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(spacing::SM))
                    .child(components::spinner(&theme, 16.0))
                    .child(i18n::t(cx, "keyboard.loading")),
            );
        }
        let error = self
            .error
            .clone()
            .or_else(|| self.settings.error.clone())
            .or_else(|| cx.default_global::<InputRouting>().error.clone());
        if let Some(error) = error.filter(|_| self.show_settings) {
            root = root.child(
                div()
                    .debug_selector(|| "keyboard-error".into())
                    .child(error),
            );
        }
        if self.show_settings && self.automatic && self.settings.layout.is_none() {
            root = root.child(div().child(i18n::t(cx, "keyboard.unmatched")));
        }
        if let Some(keyboard) = &self.keyboard {
            // 見た目の値は実寸（[`KEY_UNIT`]）基準で定義されているため、キーサイズに比例させる。
            let unit = self.unit;
            let k = unit / KEY_UNIT;
            // 既定の見た目はキーボード種類に基づき、隙間には全体設定のキー間隔（`key_gap`）倍率を適用する。
            let appearance = self
                .appearance
                .unwrap_or_else(|| {
                    let mut appearance = KeyAppearance::for_type(self.kind);
                    appearance.gap *= preferences::get(cx).key_gap;
                    appearance
                })
                .normalized();
            let (gap, corner_radius) = (appearance.gap * k, appearance.corner_radius * k);
            let keys = keyboard.keycaps(self.kind);
            let canvas = div()
                .id("virtual-keyboard")
                .debug_selector(|| "virtual-keyboard".into())
                .relative()
                .flex_shrink_0()
                .w(px(self.kind.width() * unit))
                .h(px(self.kind.height() * unit))
                // キーの文字サイズはキーサイズに合わせて決定済み（拡大するとはみ出す）。全域のフォントサイズ・太字設定には
                // 従わず、全体の拡大は UI スケールに委ねる。
                .text_exact()
                .children(keys.into_iter().flat_map(|key| {
                    let code = key.code;
                    let sound = key_sound(&key.name);
                    let label = keyboard.label(code);
                    let selector = format!("legend-{}-{label}", key.name);
                    let mut content = div()
                        .relative()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(2. * k))
                        .text_size(px(k * if label.chars().count() > 5 {
                            font_size::SM
                        } else {
                            font_size::MD
                        }));
                    let glyph = match keyboard.symbol_name(code) {
                        Some("Muhenkan") => Some((&design::icons::PROHIBIT, "keyboard.noconvert")),
                        Some("Henkan_Mode") => {
                            Some((&design::icons::ARROWS_CLOCKWISE, "keyboard.convert"))
                        }
                        _ => None,
                    };
                    if let Some((glyph, _)) = glyph {
                        content = content.child(
                            design::icon(glyph)
                                .weight(design::Weight::Bold)
                                .size(px(24. * k)),
                        );
                    } else {
                        content =
                            content.child(div().debug_selector(move || selector).child(label));
                    }
                    if let Some(alphabet) = keyboard.alphabet_label(code) {
                        let selector = format!("alphabet-{}-{alphabet}", key.name);
                        content = content.child(
                            div()
                                .debug_selector(move || selector)
                                .text_size(px(font_size::SM * k))
                                .text_color(rgba(theme.neutral_text_low))
                                .child(alphabet),
                        );
                    }
                    if key.shape == kernel::subsystems::keyboard::KeyShape::SteppedEnter {
                        content = content.ml(px(16. * k));
                    }
                    let button = components::shaped_button(
                        &theme,
                        format!("key-{}", key.name),
                        key.outline(unit, gap),
                        corner_radius,
                    )
                    .content(content)
                    .selected(keyboard.is_on(code))
                    .absolute()
                    .left(px(key.x * unit + gap / 2.))
                    .top(px(key.y * unit + gap / 2.))
                    .w(px(key.width * unit - gap))
                    .h(px(key.height * unit - gap));
                    let button = if let Some((_, tooltip)) = glyph {
                        button.tooltip(i18n::t(cx, tooltip))
                    } else {
                        button
                    };
                    // 押下判定はキーの見た目（隙間・角丸を除く）ではなく、隙間の半分を含むキーのセル全体で取る。
                    // レーザーは手ブレするため、隙間や角への当たりによる押下失敗を防止する。
                    // ホバー音もセル単位で鳴らす（セルは隙間なく並ぶため、隙間付近の手ブレで鳴り直さない）。
                    let hover: gpui::SharedString = format!("key-{}", key.name).into();
                    let cells = key.regions().into_iter().map(|(x, y, w, h)| {
                        let hover = hover.clone();
                        div()
                            .absolute()
                            .left(px(x * unit))
                            .top(px(y * unit))
                            .w(px(w * unit))
                            .h(px(h * unit))
                            .on_mouse_move(move |_, window, cx| {
                                design::cue::hover(&hover, window, cx)
                            })
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    let at = event.position;
                                    this.press_down(
                                        code,
                                        sound,
                                        kernel::Vec2::new(f32::from(at.x), f32::from(at.y)),
                                        cx,
                                    );
                                }),
                            )
                            .on_mouse_up(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, _| this.release(code)),
                            )
                            .on_mouse_up_out(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, _| this.release(code)),
                            )
                            .into_any_element()
                    });
                    std::iter::once(button.into_any_element())
                        .chain(cells.collect::<Vec<_>>())
                        .collect::<Vec<_>>()
                }));
            root = root.child(
                div()
                    .id("keyboard-scroll")
                    .flex_shrink_0()
                    .h(px(self.kind.height() * unit))
                    .overflow_x_scroll()
                    .w_full()
                    .child(canvas),
            );
        }
        root.text_color(rgba(theme.neutral_text))
            .when(self.show_settings, |root| {
                root.child(
                    div()
                        .text_size(px(font_size::SM))
                        .child(i18n::t(cx, "keyboard.toggle_hint")),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use kernel::subsystems::keyboard::Database;
    use std::{cell::Cell, rc::Rc};

    fn ready(db: &Database, layout: &str, kind: KeyboardType) -> KeyboardView {
        let layout = Layout::new(layout, "");
        KeyboardView {
            panel: 0,
            target: 0,
            preview: false,
            unit: KEY_UNIT,
            appearance: None,
            show_settings: true,
            keyboard: Some(db.keyboard(&layout).unwrap()),
            layouts: db.layouts.clone(),
            kind,
            seen_kind: KeyboardType::default(),
            automatic: false,
            loading: false,
            error: None,
            settings: Settings::default(),
            requested: layout,
            generation: 0,
            picker: false,
            repeating: None,
            repeat_id: 0,
        }
    }

    #[gpui::test]
    fn rendered_ansi_iso_and_jis_keys_have_the_expected_bounds(cx: &mut TestAppContext) {
        let db = Database::load().unwrap();
        for layout in ["us", "de", "jp"] {
            for kind in KeyboardType::ALL {
                let view = ready(&db, layout, kind);
                let (_, cx) = cx.add_window_view(|_, _| view);
                cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
                cx.run_until_parked();
                let origin = cx.debug_bounds("virtual-keyboard").unwrap().origin;
                let y = if kind == KeyboardType::Compact {
                    0.
                } else {
                    96.
                };
                // キーのセル（隙間を含む）。見た目はセルから種類固有の隙間を除いた領域。
                let expected = [
                    ("key-TLDE", 0., y, 64., 64.),
                    ("key-AC01", 112., y + 128., 64., 64.),
                    (
                        "key-SPCE",
                        if layout == "jp" { 304. } else { 240. },
                        y + 256.,
                        if layout == "jp" { 224. } else { 400. },
                        64.,
                    ),
                    (
                        "key-RTRN",
                        if layout == "us" { 816. } else { 864. },
                        y + if layout == "us" { 128. } else { 64. },
                        if layout == "us" { 144. } else { 96. },
                        if layout == "us" { 64. } else { 128. },
                    ),
                    (
                        "key-LFSH",
                        0.,
                        y + 192.,
                        if layout == "de" { 80. } else { 144. },
                        64.,
                    ),
                ];
                let gap = KeyAppearance::for_type(kind).gap;
                for (name, x, y, width, height) in expected {
                    let bounds = cx.debug_bounds(name).unwrap();
                    assert_eq!(
                        (
                            f32::from(bounds.origin.x - origin.x),
                            f32::from(bounds.origin.y - origin.y),
                            f32::from(bounds.size.width),
                            f32::from(bounds.size.height)
                        ),
                        (x + gap / 2., y + gap / 2., width - gap, height - gap),
                        "{layout}: {kind:?}: {name}"
                    );
                }
                assert_eq!(
                    cx.debug_bounds("key-KP7").is_some(),
                    kind == KeyboardType::Full
                );
                assert_eq!(
                    cx.debug_bounds("key-FK01").is_some(),
                    kind != KeyboardType::Compact
                );
                assert_eq!(cx.debug_bounds("key-LSGT").is_some(), layout == "de");
                assert_eq!(cx.debug_bounds("key-HENK").is_some(), layout == "jp");
            }
        }
    }

    #[test]
    fn key_sounds_vary_in_pitch_within_the_jitter() {
        let pitches: Vec<f32> = (0..64).map(|_| jittered_pitch()).collect();
        assert!(pitches.iter().all(|p| (p - 1.).abs() <= PITCH_JITTER));
        assert!(pitches.iter().any(|p| *p != pitches[0]));
        assert_eq!(key_sound("SPCE"), SPACEBAR_SOUND);
        assert_eq!(key_sound("AC01"), TAP_SOUND);
    }

    /// キー押下時に、配置先パネルに対して該当キーの位置から音を再生する要求を発行する。
    #[gpui::test]
    fn pressing_a_key_plays_its_sound_from_the_key(cx: &mut TestAppContext) {
        let db = Database::load().unwrap();
        let view = ready(&db, "us", KeyboardType::Compact);
        let (_, cx) = cx.add_window_view(|_, _| view);
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let key = cx.debug_bounds("key-SPCE").unwrap().center();
        cx.simulate_click(key, gpui::Modifiers::none());
        let commands = cx.update(|_, cx| {
            cx.global::<crate::PanelControl>().panels[&0]
                .commands
                .clone()
        });
        let Some(kernel::PanelCommand::PlayAt {
            sound,
            at,
            pitch,
            volume,
        }) = commands.first()
        else {
            panic!("{commands:?}");
        };
        assert_eq!(*sound, kernel::audio::Sound::Wav(SPACEBAR_SOUND));
        assert_eq!(*at, kernel::Vec2::new(f32::from(key.x), f32::from(key.y)));
        assert!((pitch - 1.).abs() <= PITCH_JITTER);
        assert_eq!(*volume, 1., "既定音量");
    }

    /// キー音は全体設定に従う: 音量はそのまま適用され、オフ時は音を再生しない（キー押下は有効）。
    #[gpui::test]
    fn key_sound_follows_the_setting_and_its_volume(cx: &mut TestAppContext) {
        let db = Database::load().unwrap();
        let (_, cx) = cx.add_window_view(|_, _| ready(&db, "us", KeyboardType::Compact));
        let sent = Rc::new(Cell::new(0));
        let count = sent.clone();
        cx.update(|_, cx| {
            crate::keyboard::register_input(
                0,
                move |_, _| {
                    count.set(count.get() + 1);
                    Ok(())
                },
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let key = cx.debug_bounds("key-AC01").unwrap().center();
        // 設定を変更してキーを押下し、音再生要求を取得する。
        fn press(
            cx: &mut gpui::VisualTestContext,
            key: gpui::Point<gpui::Pixels>,
            (on, volume): (bool, f32),
        ) -> Vec<kernel::PanelCommand> {
            cx.update(|_, cx| {
                let current = &mut cx.default_global::<preferences::State>().current;
                (current.key_sound, current.key_sound_volume) = (on, volume);
            });
            cx.simulate_click(key, gpui::Modifiers::none());
            cx.run_until_parked();
            cx.update(|_, cx| {
                let ctl = cx.global_mut::<crate::PanelControl>();
                std::mem::take(&mut ctl.panels.entry(0).or_default().commands)
            })
        }
        let played = press(cx, key, (true, 0.3));
        assert!(
            matches!(&played[..], [kernel::PanelCommand::PlayAt { volume, .. }] if *volume == 0.3),
            "{played:?}"
        );
        let played = press(cx, key, (false, 0.3));
        assert!(played.is_empty(), "オフ時は再生しない: {played:?}");
        assert_eq!(sent.get(), 2, "音を再生しなくてもキー入力は送出される");
    }

    /// キー間隔は全体設定（`key_gap`）の倍率で種類の既定隙間に乗算される（0 でキー同士が接する）。
    #[gpui::test]
    fn the_key_gap_setting_scales_the_gap_between_keys(cx: &mut TestAppContext) {
        let db = Database::load().unwrap();
        let (_, cx) = cx.add_window_view(|_, _| KeyboardView {
            show_settings: false,
            ..ready(&db, "us", KeyboardType::Full)
        });
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        let base = KeyAppearance::for_type(KeyboardType::Full).gap;
        for scale in [1., 2., 0.] {
            cx.update(|window, cx| {
                cx.default_global::<preferences::State>().current.key_gap = scale;
                window.refresh();
            });
            cx.run_until_parked();
            let a = cx.debug_bounds("key-AC01").unwrap();
            let gap = f32::from(cx.debug_bounds("key-AC02").unwrap().left() - a.right());
            assert!((gap - base * scale).abs() < 1e-3, "{scale}: {gap}");
        }
    }

    /// プレビューは実物と同じ配列を `unit` に比例して縮小描画し、押下時に音は再生するが入力文字は送出せず、リピートもしない。
    #[gpui::test]
    fn a_preview_is_scaled_plays_sounds_and_sends_nothing(cx: &mut TestAppContext) {
        let db = Database::load().unwrap();
        let unit = KEY_UNIT / 2.;
        let (view, cx) = cx.add_window_view(|_, _| KeyboardView {
            preview: true,
            unit,
            show_settings: false,
            // OS 配列が未取得でも押下可能。
            automatic: true,
            ..ready(&db, "jp", KeyboardType::Full)
        });
        let sent = Rc::new(Cell::new(0));
        let count = sent.clone();
        cx.update(|_, cx| {
            crate::keyboard::register_input(
                0,
                move |_, _| {
                    count.set(count.get() + 1);
                    Ok(())
                },
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        // 配列全体・キー・隙間すべて半分。
        let keys = cx.debug_bounds("virtual-keyboard").unwrap();
        assert_eq!(
            (f32::from(keys.size.width), f32::from(keys.size.height)),
            (
                KeyboardType::Full.width() * unit,
                KeyboardType::Full.height() * unit
            )
        );
        let a = cx.debug_bounds("key-AC01").unwrap();
        let gap = KeyAppearance::for_type(KeyboardType::Full).gap / 2.;
        assert_eq!(
            (f32::from(a.size.width), f32::from(a.size.height)),
            (unit - gap, unit - gap)
        );
        assert_eq!(
            f32::from(cx.debug_bounds("key-AC02").unwrap().left() - a.right()),
            gap
        );
        // 全キーが配列領域内に収まる。
        for key in db
            .keyboard(&Layout::new("jp", ""))
            .unwrap()
            .keycaps(KeyboardType::Full)
        {
            let name = Box::leak(format!("key-{}", key.name).into_boxed_str());
            let b = cx.debug_bounds(name).unwrap();
            assert!(b.left() >= keys.left() && b.top() >= keys.top(), "{name}");
            assert!(
                b.right() <= keys.right() && b.bottom() <= keys.bottom(),
                "{name}"
            );
        }
        // 押下時に音は再生される。入力文字は送出せず、長押しでもリピートしない。エラー（宛先なし）も発生しない。
        cx.simulate_mouse_down(a.center(), gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        let commands = cx.update(|_, cx| {
            cx.global::<crate::PanelControl>().panels[&0]
                .commands
                .clone()
        });
        assert!(
            matches!(&commands[..], [kernel::PanelCommand::PlayAt { sound, .. }]
                if *sound == kernel::audio::Sound::Wav(TAP_SOUND)),
            "{commands:?}"
        );
        assert!(view.read_with(cx, |view, _| view.repeating.is_none()));
        cx.executor().advance_clock(Duration::from_millis(700));
        cx.run_until_parked();
        cx.simulate_mouse_up(a.center(), gpui::MouseButton::Left, gpui::Modifiers::none());
        assert_eq!(sent.get(), 0);
        assert_eq!(
            cx.update(|_, cx| cx.global::<InputRouting>().error.clone()),
            None
        );
    }

    /// キーへの進入時にホバー音を要求する。同一キーの隙間への手ブレでは再発音せず、隣のキーへ移動すると発音する。
    #[gpui::test]
    fn hovering_a_key_requests_the_hover_sound_once_per_key(cx: &mut TestAppContext) {
        // 同じ移動で重ねて届く要求は最小間隔でまとめるため、描画の所要時間で時計が進まないように止める。
        design::drive::hold();
        let db = Database::load().unwrap();
        let view = ready(&db, "us", KeyboardType::Compact);
        let (_, cx) = cx.add_window_view(|_, _| view);
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let a = cx.debug_bounds("key-AC01").unwrap();
        let s = cx.debug_bounds("key-AC02").unwrap();
        // 開いた直後のポインタ（左上）が指すボタンの要求を捨て、最短間隔を過ぎさせる。残すと、実行の速さで数が変わる。
        cx.update(|window, cx| design::cue::take(window, cx));
        design::drive::advance(Duration::from_millis(100));
        let mut hovers = |at| {
            cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
            design::drive::advance(Duration::from_millis(100));
            cx.update(|window, cx| design::cue::take(window, cx))
                .into_iter()
                .filter(|(cue, _)| *cue == design::cue::Cue::Hover)
                .count()
        };
        assert_eq!(hovers(a.center()), 1);
        // 隣接キーとの隙間の、このキー側（隙間の 1/4 の位置）。
        let gap = KeyAppearance::for_type(KeyboardType::Compact).gap;
        assert_eq!(hovers(a.top_right() + gpui::point(px(gap / 4.), px(4.))), 0);
        assert_eq!(hovers(a.center()), 0);
        assert_eq!(hovers(s.center()), 1);
    }

    /// キーの見た目の外でも、隙間（半分まで）や角丸の外に当たればそのキーが押下される（レーザーの手ブレによる押下失敗を防止する）。
    #[gpui::test]
    fn pressing_the_gap_or_corner_next_to_a_key_presses_it(cx: &mut TestAppContext) {
        let db = Database::load().unwrap();
        let view = ready(&db, "us", KeyboardType::Compact);
        let (_, cx) = cx.add_window_view(|_, _| view);
        // 宛先未登録だと押下ごとにエラー行が表示されてキーが下方にずれ、次の押下位置が別のキーに当たる。
        cx.update(|_, cx| crate::keyboard::register_input(0, |_, _| Ok(()), cx));
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let key = cx.debug_bounds("key-SPCE").unwrap();
        // 下側隙間のこのキー側（隙間の 1/4 の位置）と、角丸により欠けた角。
        let gap = KeyAppearance::for_type(KeyboardType::Compact).gap;
        for at in [
            key.bottom_left() + gpui::point(key.size.width / 2., px(gap / 4.)),
            key.origin + gpui::point(px(1.), px(1.)),
        ] {
            cx.simulate_click(at, gpui::Modifiers::none());
            let commands = cx.update(|_, cx| {
                let ctl = cx.global_mut::<crate::PanelControl>();
                std::mem::take(&mut ctl.panels.get_mut(&0).unwrap().commands)
            });
            assert!(
                matches!(
                    commands.first(),
                    Some(kernel::PanelCommand::PlayAt { sound, .. })
                        if *sound == kernel::audio::Sound::Wav(SPACEBAR_SOUND)
                ),
                "{at:?}: {commands:?}"
            );
        }
    }

    fn layout_of(view: &gpui::Entity<KeyboardView>, cx: &mut TestAppContext) -> Option<Layout> {
        view.read_with(cx, |view, _| {
            view.keyboard.as_ref().map(|k| {
                let l = &k.layout;
                Layout::new(&l.name, &l.variant)
            })
        })
    }

    #[gpui::test]
    fn os_layout_and_ime_changes_request_the_corresponding_variant(cx: &mut TestAppContext) {
        let db = Database::load().unwrap();
        let view = cx.new(|_| ready(&db, "us", KeyboardType::Full));
        let follow = |os: (&str, &str), cx: &mut TestAppContext| {
            view.update(cx, |view, cx| {
                view.settings.layout = Some((os.0.into(), os.1.into()));
                view.follow_system(cx);
                (view.requested.clone(), view.generation, view.loading)
            })
        };
        let (requested, generation, loading) = follow(("jp", "kana"), cx);
        assert_eq!((requested, loading), (Layout::new("jp", "kana"), true));
        // 要求済みの配列と同一であれば再要求しない。
        assert_eq!(follow(("jp", "kana"), cx).1, generation);
        // 前の配列が構築完了する前に変更された場合、後の配列のみが反映される。
        let (requested, ..) = follow(("us", "dvorak"), cx);
        assert_eq!(requested, Layout::new("us", "dvorak"));
        cx.run_until_parked();
        assert_eq!(layout_of(&view, cx), Some(Layout::new("us", "dvorak")));
    }

    /// 新規キーボードのキーは共有データベースから構築でき次第即座に反映される（OS 状態のポーリング周期を待たない）。
    /// 以前はビューごとに読み込みを開始していたため、初回表示時にディスク I/O 待ちでキーのないカードが表示されていた。
    #[gpui::test]
    fn a_new_keyboard_gets_its_keys_without_waiting_for_the_poll(cx: &mut TestAppContext) {
        keyboard::preload();
        let view = cx.new(|cx| KeyboardView::new(0, cx));
        // 時計を進めない（100ms ごとのポーリングは実行されない）。
        cx.run_until_parked();
        assert_eq!(layout_of(&view, cx), Some(Layout::new("us", "")));
        view.read_with(cx, |view, _| {
            assert!(!view.loading && !view.layouts.is_empty());
        });
    }

    #[gpui::test]
    fn shift_updates_rendered_letters_symbols_and_kana_legends(cx: &mut TestAppContext) {
        let db = Database::load().unwrap();
        for layout in ["us", "de", "jp"] {
            let mut view = ready(&db, layout, KeyboardType::Compact);
            if layout == "jp" {
                view.keyboard = Some(db.keyboard(&Layout::new("jp", "kana")).unwrap());
            }
            let (_, cx) = cx.add_window_view(|_, _| view);
            cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
            cx.run_until_parked();
            if layout == "jp" {
                assert!(cx.debug_bounds("legend-AD03-イ").is_some());
                assert!(cx.debug_bounds("alphabet-AD03-e").is_some());
            } else {
                assert!(cx.debug_bounds("legend-AC01-a").is_some());
            }
            let at = cx.debug_bounds("key-LFSH").unwrap().center();
            cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.run_until_parked();
            if layout == "jp" {
                assert!(cx.debug_bounds("legend-AD03-ィ").is_some());
                assert!(cx.debug_bounds("alphabet-AD03-E").is_some());
            } else {
                assert!(cx.debug_bounds("legend-AC01-A").is_some());
                assert!(cx.debug_bounds("legend-AE01-!").is_some());
                assert!(
                    cx.debug_bounds(if layout == "us" {
                        "legend-AE02-@"
                    } else {
                        "legend-AE02-\""
                    })
                    .is_some()
                );
            }
        }
    }

    #[gpui::test]
    fn holding_a_letter_starts_and_releasing_it_stops_repeat(cx: &mut TestAppContext) {
        let db = Database::load().unwrap();
        let (view, cx) = cx.add_window_view(|_, _| ready(&db, "us", KeyboardType::Compact));
        let sent = Rc::new(Cell::new(0));
        let count = sent.clone();
        cx.update(|_, cx| {
            crate::keyboard::register_input(
                0,
                move |_, _| {
                    count.set(count.get() + 1);
                    Ok(())
                },
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let at = cx.debug_bounds("key-AC01").unwrap().center();
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        assert_eq!(
            view.read_with(cx, |view, _| view
                .repeating
                .as_ref()
                .map(|(_, input, _)| input.stroke.text.clone())),
            Some("a".into())
        );
        cx.run_until_parked();
        assert_eq!(sent.get(), 1);
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        assert!(view.read_with(cx, |view, _| view.repeating.is_none()));
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(sent.get(), 2);
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        assert_eq!(sent.get(), 2, "the previous hold must not repeat");
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(sent.get(), 3, "the new hold should repeat");
        cx.simulate_mouse_up(
            at + gpui::point(px(100.), px(0.)),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        assert!(view.read_with(cx, |view, _| view.repeating.is_none()));
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(sent.get(), 3);
    }
}
