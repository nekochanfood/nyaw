//! 召喚したキーボードのパネル（地にキーと閉じるボタンを載せる）と、その大きさ・置き方。設定の見本（[`preview`]）も
//! 同じ地に描く。
use super::{InputRouting, KeyboardMode, KeyboardView, ime, keyboard_kind, view::KEY_UNIT};
use design::{
    animation::{Motion, Transition},
    components::{self, Variant},
    font_size,
};
use gpui::{
    App, AppContext, Context, ScrollHandle, Window, div, point, prelude::*, px, relative, rgba,
};
use kernel::{
    PanelCommand, PanelId, Vec2,
    subsystems::{
        ime::{State, desktop::SHOWS_PREEDIT},
        keyboard::KeyboardType,
    },
};

/// 閉じるボタンの左端（地球儀のキーの右端。1u）。ここからメインのキーの右端まで（1u と右端を伸ばした分）に置く。
const CLOSE_U: f32 = super::view::GLOBE_U + 1.;

/// 閉じるボタン。地球儀のキーの右、右端の列（1u と右端を伸ばした分 `stretch`）に、キーと同じ形で置く。キー 1u は `unit`（px）、
/// `(left, top)` はキーの並びの左上の、親の中での位置（px）。押す・ホバーの振る舞いと `id` は呼び出し側が付ける
/// （ui の AGENT.md の「閉じるボタン」「色」）。
fn close_key(
    theme: &design::Theme,
    id: &'static str,
    stretch: f32,
    gap: f32,
    radius: f32,
    unit: f32,
    (left, top): (f32, f32),
) -> design::components::ShapedButton {
    let (width, height) = ((1. + stretch) * unit - gap, unit - gap);
    let k = unit / KEY_UNIT;
    design::components::shaped_button(
        theme,
        id,
        vec![(0., 0.), (width, 0.), (width, height), (0., height)],
        radius,
    )
    // 字を入れないキーと同じく、文字のキーより一段暗い色にする。
    .colors([theme.key_mod, theme.key_mod_hover, theme.key_mod_active])
    // キーの文字と同じく、X の大きさもキーに合わせて決めてあるので、全域の文字の倍率には従わない。
    .text_exact()
    .content(
        design::icon(&design::icons::X)
            .weight(design::Weight::Bold)
            .size(gpui::px(design::font_size::LG * k)),
    )
    .absolute()
    .left(gpui::px(left + CLOSE_U * unit + gap / 2.))
    .top(gpui::px(top + gap / 2.))
    .w(gpui::px(width))
    .h(gpui::px(height))
}

/// 地の内側の、キーの並びのまわりの余白（px）。召喚したキーボードも設定の見本も同じ。
const PADDING: f32 = design::spacing::LG;
/// パネルの縁からキーの並びまで（px）。パネルの影の余白と地の内側の余白。
pub(super) const INSET: f32 = design::components::PANEL_MARGIN + PADDING;

/// 候補欄（キーの並びの上の 1 行）の高さと、キーの並びとの間隔（px）。
const CANDIDATES: f32 = components::BUTTON_HEIGHT;
const CANDIDATES_GAP: f32 = design::spacing::SM;

/// 相手 `mode` のキーボードが、キーの並びの上に候補欄のために空けておく高さ（px）。パネルの大きさは候補の有無で変えず、
/// 変換するキーボードが一覧にある間はいつも空けておく（打つたびにパネルを作り直さず、キーも動かさない）。候補の無い間は、
/// 空けた所に何も描かず、レーザーも素通りさせる（[`KeyboardPanel::slide`]）。
pub(super) fn candidate_space(mode: KeyboardMode, cx: &mut App) -> f32 {
    let own = mode == KeyboardMode::Transient || ime::os::active(cx);
    let converts = own
        && super::keyboards(cx)
            .list()
            .iter()
            .any(|k| k.engine.is_some());
    if converts {
        CANDIDATES + CANDIDATES_GAP
    } else {
        0.
    }
}

/// 種類（`kind`）で幅 `width`（1u。右端を伸ばせば `kind.width()` より広い）のキーと、その上の高さ `above`（px。
/// [`candidate_space`]）がちょうど収まるパネル解像度。
pub(super) fn panel_resolution(kind: KeyboardType, width: f32, above: f32) -> (u32, u32) {
    let inset = 2. * INSET;
    (
        (width * KEY_UNIT + inset).ceil() as u32,
        (kind.height() * KEY_UNIT + above + inset).ceil() as u32,
    )
}

/// ホームポジション（F と J の間、G と H の境目）の、キー列左端からの位置（1u。`geometry::keycaps` の AC 段）。
const HOME_U: f32 = 6.75;

/// コントローラを握ったまま、手首を手の甲側（外側）へ無理なく傾けられる角度（rad）。
const WRIST_TILT: f32 = 22.5 * std::f32::consts::PI / 180.;
/// タイピング時の手（コントローラ先端）からキーボードまでの距離（m）。キーボードは頭の前方 0.8m（`TYPING_AT`）、手はその約 35cm 手前。
// ponytail: 目安の固定値で、合わなければここを調整する。個人に合わせる場合は、起動時の手との距離からサイズを決定する。
pub(super) const HAND_DISTANCE: f32 = 0.45;
/// 等倍（設定のサイズ `keyboard_scale` = 1）の、手首で端まで届くサイズに対する倍率（実機で調整した値）。
pub(super) const SIZE_SCALE: f32 = 3.75;

/// 種類（`kind`）と幅 `width`（1u）、設定のサイズ（`scale`）での標準サイズ（m。UI スケール適用前）。キーサイズは種類と
/// 幅によらず統一する。
/// 等倍は、既定で最も幅広いフルサイズで、ホームポジションに向けた手首を外側へ [`WRIST_TILT`] 傾けると遠い方のキー端に届く
/// サイズの [`SIZE_SCALE`] 倍。
pub(super) fn panel_size(kind: KeyboardType, width: f32, above: f32, scale: f32) -> Vec2 {
    let (w, h) = panel_resolution(kind, width, above);
    let full = KeyboardType::Full.width();
    let far = HOME_U.max(full - HOME_U) * KEY_UNIT;
    Vec2::new(w as f32, h as f32) * (scale * SIZE_SCALE * HAND_DISTANCE * WRIST_TILT.tan() / far)
}

/// パネル（種類 `kind`、解像度 `resolution`、候補欄の高さ `above`）の大きさに対する、中心基準のホームポジションの位置
/// （割合。右・上が正）。横はホームポジション（キー列はパネル左余白の内側から始まる）、縦はキー列の上下の中心。キー列は
/// 候補欄の下にあるので、候補欄を出し入れしても空間でキー列が動かないよう、縦もキー列で測る（候補欄が無ければほぼ中心）。
pub(super) fn home_offset(kind: KeyboardType, resolution: (u32, u32), above: f32) -> Vec2 {
    Vec2::new(
        (INSET + HOME_U * KEY_UNIT) / resolution.0 as f32 - 0.5,
        0.5 - (INSET + above + kind.height() * KEY_UNIT / 2.) / resolution.1 as f32,
    )
}

/// グラブするとパネル中心ではなくホームポジションを手で移動して頭へ向ける（ホームポジションを中心に角度が付く）。
/// 位置は幅 `width_m`（m）のパネルのローカル座標（m）。パネルの縦横比は解像度どおり。
pub(super) fn grab_anchor(
    kind: KeyboardType,
    resolution: (u32, u32),
    above: f32,
    width_m: f32,
) -> kernel::Pose {
    let height_m = width_m * resolution.1 as f32 / resolution.0 as f32;
    let at = home_offset(kind, resolution, above) * Vec2::new(width_m, height_m);
    kernel::Pose::new(at.extend(0.), kernel::vr::Quat::IDENTITY)
}

pub(super) struct KeyboardPanel {
    panel: PanelId,
    /// パネルサイズを合わせてある種類（閉じるボタンの幅もこれで決まる）とキーの並びの幅（1u）、設定のサイズ。
    kind: KeyboardType,
    width: f32,
    scale: f32,
    mode: KeyboardMode,
    /// 候補欄のために取っている高さ（[`candidate_space`]）。
    above: f32,
    pub(super) keyboard: gpui::Entity<KeyboardView>,
    candidates: Candidates,
}

/// 候補欄の表示の状態。
struct Candidates {
    /// 候補をキーの並びの上まで広げて出している。
    expanded: bool,
    /// 候補欄の出具合（0 = 無い、1 = 出ている）と、広がり具合（0 = 1 行、1 = キーの並びの上まで）。
    open: Transition,
    grow: Transition,
    /// 描く候補。候補が無くなった後も、候補欄が引っ込み終えるまで残す。
    shown: State,
    /// レーザーを素通りさせている高さ（[`PanelCommand::OpenTop`]）。
    passed: f32,
    row: ScrollHandle,
    grid: ScrollHandle,
    /// 最後に描いた候補と、選んでいた位置。変わったときにスクロールの位置を合わせる。
    seen: (Vec<String>, Option<usize>),
    /// 続きを頼んだときの候補の数。同じ続きを何度も頼まない。
    asked: usize,
}

impl Default for Candidates {
    fn default() -> Self {
        Self {
            expanded: false,
            open: Transition::rest(0.),
            grow: Transition::rest(0.),
            shown: State::default(),
            passed: 0.,
            row: ScrollHandle::new(),
            grid: ScrollHandle::new(),
            seen: Default::default(),
            asked: 0,
        }
    }
}

impl KeyboardPanel {
    /// パネル `panel` に、`target` へ打つ（相手の種類は `mode`）キーボードを、種類 `kind`・幅 `width`（1u）・設定のサイズ `scale` で載せる。
    pub(super) fn new(
        panel: PanelId,
        target: PanelId,
        mode: KeyboardMode,
        kind: KeyboardType,
        width: f32,
        scale: f32,
        cx: &mut App,
    ) -> Self {
        Self {
            mode,
            above: candidate_space(mode, cx),
            candidates: Candidates::default(),
            panel,
            kind,
            width,
            scale,
            keyboard: cx.new(|cx| {
                let mut keyboard = KeyboardView::new(panel, cx);
                keyboard.target = target;
                keyboard.show_settings = false;
                match mode {
                    KeyboardMode::Transient => keyboard.use_own_layouts(cx),
                    KeyboardMode::Persistent => {
                        keyboard.for_os = true;
                        ime::os::opened(cx);
                        keyboard.poll(cx);
                    }
                }
                keyboard
            }),
        }
    }
}

impl Render for KeyboardPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = design::Theme::current(cx);
        let panel = self.panel;
        // 譲られたら（[`hand_over_os_keyboard`]）打つ先を合わせる。
        let target = cx
            .try_global::<InputRouting>()
            .and_then(|r| r.active)
            .filter(|s| s.panel == Some(panel))
            .map(|s| s.target);
        if let Some(target) = target {
            self.keyboard.update(cx, |keyboard, cx| {
                if keyboard.target != target {
                    keyboard.target = target;
                    cx.notify();
                }
            });
        }
        // 種類か幅（右端の伸ばし）か設定の大きさか候補欄が変わったら、キーがちょうど収まる解像度にパネルを変える。種類か
        // 設定の大きさが変わったときは、その標準の大きさにも戻す。幅（OS の配列が変わって右端の伸ばしが変わった）や
        // 候補欄（変換するキーボードを足した、外した）だけなら、手で変えた大きさ（1 px あたりの長さ）を残す。
        // ホームポジションは空間で動かさない（打っている手の下からキーが逃げない）。
        let (kind, scale) = (keyboard_kind(cx), preferences::get(cx).keyboard_scale);
        let width = self.keyboard.read(cx).width_for(kind, cx);
        let above = candidate_space(self.mode, cx);
        if (kind, width, scale, above) != (self.kind, self.width, self.scale, self.above) {
            let standard = (kind, scale) != (self.kind, self.scale);
            let to = panel_resolution(kind, width, above);
            (self.kind, self.width, self.scale, self.above) = (kind, width, scale, above);
            let resize = PanelCommand::Resize(to.0, to.1);
            // 中心を基準に大きさが変わってずれたホームポジションを、元の所へ戻す。候補欄を出し入れしても、キー列の縦の
            // 位置は空間で変わらない。
            let anchor = PanelCommand::MoveGrabAnchorAcross(home_offset(kind, to, above));
            if standard {
                let height = PanelCommand::FitHeight(panel_size(kind, width, above, scale).y);
                crate::commands(panel, [resize, height, anchor], cx);
            } else {
                crate::commands(panel, [resize, anchor], cx);
            }
        }
        let space = self.slide(window, cx);
        let key = self.keyboard.read(cx).appearance(cx);
        let close = close_key(
            &theme,
            "close-keyboard",
            self.width - self.kind.width(),
            key.gap,
            key.corner_radius,
            KEY_UNIT,
            (PADDING, PADDING + space),
        )
        .tooltip(i18n::t(cx, "common.close"))
        // ホバーと押下で赤くし、X を赤の上で読める色にする（閉じる操作の印）。
        .danger_on_hover(&theme)
        // `ShapedButton` は音を鳴らさない（キーは打った音を自分で鳴らす）ため、ほかのボタンと同じく、押したときに
        // クリック音（全体設定のタップ音に従う）を頼む。
        .on_press(|_, window, cx| design::cue::emit(design::cue::Cue::Click, window, cx))
        .on_click(move |_, _, cx| {
            crate::command(panel, PanelCommand::Close, cx);
        });
        // キーを明るく浮かせるため、地はカードではなくキーボードの地（`key_deck`）。
        let card = design::components::card_panel(&theme)
            .bg(gpui::rgba(theme.key_deck))
            .flex()
            .flex_col()
            // 地の上端だけを動かす。キーの並びの、パネルの中の位置は変わらない。
            .top(px(design::components::PANEL_MARGIN + self.above - space))
            .p(gpui::px(PADDING));
        let candidates = (space > 0.).then(|| self.candidates(space, &theme, cx));
        card.child(div().flex_none().h(px(space)))
            .child(self.keyboard.clone())
            .child(close)
            .children(candidates)
    }
}

impl KeyboardPanel {
    /// 候補欄を、候補が届いたら出し、変換が終わったら引っ込める。キーの並びの上の、今の高さ（px）を返す。
    fn slide(&mut self, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        let state = ime::state(cx).cloned().unwrap_or_default();
        let (now, animated) = (design::drive::now(), design::drive::animated(cx));
        let bar = &mut self.candidates;
        // 変換の途中で候補が一度無くなっても、引っ込めない（打つたびに出入りさせない）。
        let kept = bar.open.target() > 0. || shows_preedit(self.mode);
        let wanted = !state.candidates.is_empty() || (kept && !state.preedit.is_empty());
        let open = wanted && self.above > 0.;
        bar.expanded &= !state.candidates.is_empty();
        // 候補が無くなった（確定した）ら、続きを頼んだことを忘れる。描かないうちに確定して、同じ読みの同じ候補がまた
        // 届いても（`seen` と同じなので入れ替わりとは見ない）、続きを読み足せるようにする。
        if state.candidates.is_empty() {
            bar.asked = 0;
        }
        if open || !state.candidates.is_empty() {
            bar.shown = state;
        }
        let go = |t: &mut Transition, on: bool| {
            let motion = if on { Motion::Enter } else { Motion::Exit };
            t.go(f32::from(u8::from(on)), motion, now, animated);
            t.at(now)
        };
        let (opened, opening) = go(&mut bar.open, open);
        let (_, growing) = go(&mut bar.grow, bar.expanded);
        if opening || growing {
            design::drive::keep_drawing(window, cx);
        }
        // 描いていない上の部分（開く途中と閉じる途中も、今の高さから求める）は、レーザーを後ろへ通す。
        let passed = self.above * (1. - opened);
        if self.candidates.passed != passed {
            self.candidates.passed = passed;
            crate::command(self.panel, PanelCommand::OpenTop(passed), cx);
        }
        self.above * opened
    }

    /// 候補欄（今の高さは `space`）。1 行に並べ、右端のボタンでキーの並びの上まで広げる。広げている間は、キーを押せない。
    fn candidates(
        &mut self,
        space: f32,
        theme: &design::Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let full = self.kind.height() * KEY_UNIT + space;
        let bar = &mut self.candidates;
        let state = bar.shown.clone();
        let grow = bar.grow.at(design::drive::now()).0;
        let open = bar.open.at(design::drive::now()).0;
        let seen = (&bar.seen.0, bar.seen.1);
        if seen != (&state.candidates, state.selected) {
            // 続きを読み足したのではなく、候補が入れ替わった。
            if !state.candidates.starts_with(&bar.seen.0) {
                bar.row.set_offset(point(px(0.), px(0.)));
                bar.grid.set_offset(point(px(0.), px(0.)));
                bar.asked = 0;
            }
            if let Some(i) = state.selected {
                bar.row.scroll_to_item(i);
            }
            bar.seen = (state.candidates.clone(), state.selected);
        }
        let expanded = bar.expanded;
        // 閉じるときも、1 行に戻り終えるまでは広げた並びのまま縮める。
        let grid = expanded || grow > 0.;
        if expanded && state.more && bar.asked < state.candidates.len() {
            // 下の端から 1 画面の内側まで来たら、続きを読む。
            let below = bar.grid.max_offset().y + bar.grid.offset().y;
            if below < bar.grid.bounds().size.height.max(px(1.)) {
                bar.asked = state.candidates.len();
                ime::more(cx);
            }
        }
        let items = state.candidates.iter().enumerate().map(|(i, text)| {
            let id = format!("candidate-{i}");
            let note = state.notes.get(i).filter(|n| !n.is_empty());
            let note_line = |note: &String| {
                div()
                    .max_w_full()
                    .truncate()
                    .text_size(px(font_size::XS))
                    .line_height(px(font_size::XS))
                    .text_color(rgba(theme.neutral_text_low))
                    .child(note.clone())
            };
            let candidate = text.clone();
            // 選んでいる候補は、キーと同じ色で地から浮かせる。
            let variant = match state.selected == Some(i) {
                true => Variant::Key,
                false => Variant::Ghost,
            };
            components::content_button(theme, id, variant)
                .flex_none()
                .max_w_full()
                .min_w(px(components::BUTTON_HEIGHT))
                // 説明は、字の下に小さく添え、字と一緒に左右の中央へそろえる（横に並べると幅を取る）。字の上には
                // 透明にした同じ説明を置き、説明があっても字は説明の無い候補と同じ高さ（上下の中央）に出す（固定の
                // 高さにすると、文字の倍率を変えたときに説明の行の高さとずれる）。文字の倍率が大きくて候補の高さに
                // 収まらないときは、上の空きだけが縮み、字を上へずらして説明を候補の中に残す。字の行の高さを詰めて
                // おき、倍率 1.5 でも字と説明が候補の高さに収まるようにする。
                .child(
                    div()
                        .h_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .children(note.map(|note| {
                            note_line(note)
                                .opacity(0.)
                                .min_h_0()
                                .flex_shrink(1.)
                                .overflow_hidden()
                        }))
                        .child(
                            div()
                                .debug_selector(move || format!("candidate-text-{i}"))
                                .flex_none()
                                .line_height(relative(1.2))
                                .max_w_full()
                                .truncate()
                                .child(text.clone()),
                        )
                        .children(note.map(|note| {
                            note_line(note)
                                .flex_none()
                                .debug_selector(move || format!("candidate-note-{i}"))
                        })),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    // 結果を待っている間は選べないので、開いた一覧を残す。
                    if ime::select(i, candidate.clone(), cx) {
                        this.candidates.expanded = false;
                    }
                    cx.notify();
                }))
        });
        let list = div().id("keyboard-candidates").flex().flex_1().min_w_0();
        let list = if grid {
            list.h_full()
                .flex_wrap()
                .content_start()
                .overflow_y_scroll()
                .track_scroll(&self.candidates.grid)
        } else {
            list.overflow_x_scroll().track_scroll(&self.candidates.row)
        };
        let (glyph, label) = match expanded {
            true => (&design::icons::CARET_UP, "keyboard.candidates_less"),
            false => (&design::icons::CARET_DOWN, "keyboard.candidates_more"),
        };
        let toggle = components::icon_button(
            theme,
            "candidates-toggle",
            glyph,
            i18n::t(cx, label),
            Variant::Ghost,
        )
        .flex_none()
        .on_click(cx.listener(|this, _, _, cx| {
            this.candidates.expanded ^= true;
            cx.notify();
        }));
        let filled = !state.candidates.is_empty();
        let composing = shows_preedit(self.mode) && !state.preedit.is_empty();
        let preedit = composing.then(|| preedit(theme, &state));
        div()
            .debug_selector(|| "candidate-bar".into())
            .absolute()
            .top(px(PADDING))
            .left(px(PADDING))
            .right(px(PADDING))
            .flex()
            .gap(px(design::spacing::SM))
            .opacity(open)
            .overflow_hidden()
            .h(px({
                let row = CANDIDATES.min(space);
                row + (full - row) * grow
            }))
            .when(grid, |d| d.bg(rgba(theme.key_deck)).occlude())
            .children(preedit)
            .child(list.children(items))
            .children(filled.then_some(toggle))
    }
}

/// 候補欄に、変換中の文字列も出すか（相手の入力欄に出せないとき）。
fn shows_preedit(mode: KeyboardMode) -> bool {
    mode == KeyboardMode::Persistent && !SHOWS_PREEDIT
}

/// 候補の左に出す、変換中の文字列とカーソル。候補の場所を残すよう半分の幅までにし、あふれたら変換の対象でない文節から省く。
/// カーソルの前は頭を、後ろは末尾を省き、カーソルの近くの字を残す。
fn preedit(theme: &design::Theme, state: &State) -> gpui::Div {
    let mut text = String::new();
    let highlights = ime::preedit_highlights(theme, &mut text, Some(state));
    let caret = ime::preedit_caret(state).filter(|at| text.is_char_boundary(*at));
    let mut row = div()
        .debug_selector(|| "candidate-preedit".into())
        .flex_none()
        .max_w(relative(0.5))
        .h(px(CANDIDATES))
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap();
    let mark = || {
        div()
            .debug_selector(|| "candidate-caret".into())
            .flex_none()
            .w(px(2.))
            .h(relative(0.5))
            .bg(rgba(theme.accent_solid))
    };
    for ((range, style), segment) in highlights.into_iter().zip(&state.preedit) {
        let cut = caret.unwrap_or(text.len()).clamp(range.start, range.end);
        for (part, before) in [(range.start..cut, true), (cut..range.end, false)] {
            if !before && caret == Some(cut) && cut < range.end {
                row = row.child(mark());
            }
            if part.is_empty() {
                continue;
            }
            let highlight = (0..part.len(), style);
            let piece = gpui::StyledText::new(text[part].to_owned());
            row = row.child(
                div()
                    .overflow_hidden()
                    .map(|d| match segment.focused {
                        true => d.flex_none().max_w_full(),
                        false => d.min_w_0(),
                    })
                    .map(|d| match before {
                        true => d.text_ellipsis_start(),
                        false => d.text_ellipsis(),
                    })
                    .child(piece.with_highlights([highlight])),
            );
        }
    }
    row.children((caret == Some(text.len())).then(mark))
}

/// 見本: 召喚したキーボードと同じ地（カードと余白）に `keys`（[`KeyboardView::preview`]）と押せない閉じるボタンを
/// 載せ、置かれた場所に収まるいちばん大きい縮尺（実寸まで）で、その中央に描く。場所の大きさは呼び出し側が決める。
/// 地は `keyboard-preview-card`。場所を測ってから組むので、種類や場所の幅が変わってもはみ出さない。
pub fn preview(keys: &gpui::Entity<KeyboardView>, cx: &App) -> impl IntoElement + use<> {
    let (theme, kind, keys) = (design::Theme::current(cx), keyboard_kind(cx), keys.clone());
    gpui::canvas(
        move |bounds, window, cx| {
            // 実寸の地（キー + 四方の余白）が場所に収まる倍率。場所が無ければ（開いた直後の窓など）描かない。
            let pad = PADDING;
            let fit =
                |room: gpui::Pixels, units: f32| f32::from(room) / (units * KEY_UNIT + 2. * pad);
            let (width, height) = (bounds.size.width, bounds.size.height);
            let units = keys.read(cx).width_for(kind, cx);
            let k = fit(width, units).min(fit(height, kind.height())).min(1.);
            if k.is_nan() || k <= 0. {
                return None;
            }
            let unit = k * KEY_UNIT;
            let appearance = keys.update(cx, |keys, cx| {
                keys.unit = unit;
                keys.appearance(cx)
            });
            // 召喚したキーボードと同じ所に閉じるボタンを描く（押せない見本）。
            let close = close_key(
                &theme,
                "keyboard-preview-close",
                units - kind.width(),
                appearance.gap * k,
                appearance.corner_radius * k,
                unit,
                (0., 0.),
            )
            .inert();
            let card = design::components::card(&theme)
                .bg(gpui::rgba(theme.key_deck))
                // キーボードの地は設定の背景に近い色のため、影で浮かせ、細い縁を添えて輪郭を見せる。
                .shadow(design::components::raised_shadow(
                    theme.neutral_border_subtle,
                ))
                .debug_selector(|| "keyboard-preview-card".into())
                .flex_none()
                .rounded(gpui::px(design::radius::XL * k))
                .p(gpui::px(pad * k))
                .child(
                    gpui::div()
                        .relative()
                        .w(gpui::px(units * unit))
                        .h(gpui::px(kind.height() * unit))
                        .child(keys)
                        .child(close),
                );
            let mut place = gpui::div()
                .w(width)
                .h(height)
                .flex()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element();
            place.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            Some(place)
        },
        |_, place, window, cx| {
            if let Some(mut place) = place {
                place.paint(window, cx)
            }
        },
    )
    .size_full()
}
