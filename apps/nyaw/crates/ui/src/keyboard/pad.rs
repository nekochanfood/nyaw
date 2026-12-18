//! 電話の 12 キーを並べて押させるビュー（[`KeyPad`]）。同じキーを続けて押すか、向きを付けて押して（フリック）字を選ぶ。
//! 打つのはトリガーで、向きはトリガーを引いたままコントローラを回して決める。英字だけは QWERTY に並べる。並びは Gboard に合わせる。
use super::{
    KeyAppearance, KeyboardInput, catalog, ime, send_key,
    sound::{key_sound, play},
    view::{KEY_UNIT, globe_legend, input_hand, key_colors, keyboard_list},
};
use design::{Theme, components, font_size, icons};
use gpui::{Context, MouseButton, Pixels, Point, Window, div, prelude::*, px, rgba};
use kernel::{
    Hand, PanelId,
    subsystems::{ime::keysym, keyboard::Stroke},
    vr::Vec3,
};
use preferences::KeyboardForm;
use std::time::Duration;

mod table;
#[cfg(test)]
mod tests;
mod typist;
pub(super) use table::Script;
use table::{Cell, Face, QWERTY};
use typist::{Act, Typist};

/// 列の幅、最上段と、その下の 4 段の高さ（1u）。高さの合計は、ほかのキーボードと同じ 6u。
pub(super) const COLUMN_U: f32 = 1.5;
const TOP_U: f32 = 1.;
const ROW_U: f32 = 1.25;
/// 全体の幅（1u）。
pub(super) const WIDTH_U: f32 = COLUMN_U * 5.;

/// トリガーを引いたときの向きから、コントローラをこれより回すとフリックにする（角度の正弦。約 4 度）。
// ponytail: 固定値。実機で 8 度は大きすぎた。手ブレで誤るか、まだ大きければここを調整する。
const TURN: f32 = 0.07;
/// 続けて押すのをやめたとみなし、出ている字に決めるまでの時間。
const SETTLE: Duration = Duration::from_millis(1000);
/// 長押しの繰り返し（[`super::KeyboardView`] と同じ）。
const REPEAT_AFTER: Duration = Duration::from_millis(500);
const REPEAT_EVERY: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    /// [`Script::cells`] の位置のキー。
    Cell(usize),
    Globe,
    /// 続けて押しているキーの字を、1 つ前に戻す。
    Undo,
    Face(Face),
    Shift,
    /// 字でないキー（Backspace など）の keysym。
    Key(u32),
    /// 英字の面の記号。
    Mark(char),
}

/// 置いたキー。位置と大きさは 1u。
struct Slot {
    id: String,
    action: Action,
    at: (f32, f32),
    size: (f32, f32),
}

#[derive(Clone, Copy, Default)]
struct Pointer {
    hover: Option<Action>,
    /// マウスの移動を配送している間に、指していると分かったキー（[`tracker`]）。
    seen: Option<Action>,
    press: Option<Press>,
}

/// 押しているキー。
#[derive(Clone, Copy)]
struct Press {
    action: Action,
    /// フリックの向き（[`DIRECTIONS`] の位置）。
    direction: usize,
    /// 押したときの、レーザーの向きと頭の上方向。
    aim: Vec3,
    up: Vec3,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Shift {
    #[default]
    Off,
    Once,
    Lock,
}

pub(super) struct KeyPad {
    panel: PanelId,
    pub(super) target: PanelId,
    pub(super) appearance: KeyAppearance,
    face: Face,
    shift: Shift,
    typist: Typist,
    /// 最後に打ったときの [`ime::breaks`]。違えば、直前に打った字はもう欄の最後の字ではない。
    breaks: u64,
    list_open: bool,
    /// 手ごと（左 0・右 1）の状態。
    pointers: [Pointer; 2],
    /// 長押しを繰り返している手と、繰り返しの番号。
    repeating: Option<(usize, u64)>,
    /// 打つか押すたびに増やす番号。続けて押すのをやめたかと、繰り返しが新しいかを見分ける。
    turn: u64,
}

impl KeyPad {
    pub(super) fn new(panel: PanelId, target: PanelId) -> Self {
        Self {
            panel,
            target,
            appearance: KeyAppearance::default(),
            face: Face::Main,
            shift: Shift::Off,
            typist: Typist::default(),
            breaks: 0,
            list_open: false,
            pointers: Default::default(),
            repeating: None,
            turn: 0,
        }
    }

    /// 選んでいる項目の字と、フリックだけで打つか。エンジンを調べ終えるまでは、字が `None` のことがある。
    fn script(&self, cx: &mut Context<Self>) -> (Option<Script>, bool) {
        let keyboards = catalog::keyboards(cx);
        let Some(keyboard) = keyboards.current() else {
            return (None, false);
        };
        let engine = catalog::engine_of(keyboard, cx);
        let flick = matches!(keyboard.form, KeyboardForm::TwelveKey { flick: true });
        (Script::of(&keyboard.language, engine.as_ref()), flick)
    }

    /// 出す面。伏せる欄（パスワードなど）と、言語の字を出せない間は、言語の字の代わりに英字を出す。
    fn face(&self, script: Option<Script>, cx: &Context<Self>) -> Face {
        match self.face {
            Face::Main if script.is_none() || ime::secret(cx) => Face::Latin,
            face => face,
        }
    }

    fn cells(&self, script: Option<Script>, cx: &Context<Self>) -> Vec<Cell> {
        // 英字と数字の面は、どの言語でも同じ。
        script.unwrap_or(Script::Kana).cells(self.face(script, cx))
    }

    /// 字 `c` の入力。言語の字の面では、エンジンが受け取る打鍵を添える。
    fn letter(&self, c: char, more: bool, cx: &mut Context<Self>) -> KeyboardInput {
        let script = self.script(cx).0;
        let main = self.face(script, cx) == Face::Main;
        let keys = script.filter(|_| main).map(|s| s.engine_keys(c));
        KeyboardInput {
            stroke: Stroke::of_keysym(keysym::of_char(c), &c.to_string()),
            keys: keys.unwrap_or_default(),
            more,
            ..KeyboardInput::default()
        }
    }

    /// 字でないキー `key` を打つ。
    fn key(&self, key: u32, more: bool, cx: &mut Context<Self>) {
        let text = if key == keysym::SPACE { " " } else { "" };
        let input = KeyboardInput {
            stroke: Stroke::of_keysym(key, text),
            more,
            ..KeyboardInput::default()
        };
        send_key(self.target, input, cx);
    }

    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        match act {
            Act::Nothing => {}
            Act::Type { erase, text } => {
                for _ in 0..erase {
                    self.key(keysym::BACKSPACE, true, cx);
                }
                let mut text = text.chars().peekable();
                while let Some(c) = text.next() {
                    let input = self.letter(c, text.peek().is_some(), cx);
                    send_key(self.target, input, cx);
                }
            }
            Act::Hold { c, replace } => {
                let input = self.letter(c, false, cx);
                // 打鍵（`send_key`）と同じく後で行い、順を保つ。
                cx.defer(move |cx| ime::hold(c.into(), Some(input), replace, cx));
            }
            Act::Dots { count } => {
                cx.defer(move |cx| ime::hold(dots(count), None, count > 1, cx));
            }
        }
    }

    /// 直前に打った字が、もう欄の最後の字でなければ忘れる。
    fn sync(&mut self, cx: &mut Context<Self>) {
        let breaks = ime::breaks(cx);
        if std::mem::replace(&mut self.breaks, breaks) != breaks {
            self.typist = Typist::default();
        }
    }

    /// キー `action` を、向き `direction` で打つ。選んでいる項目が外（設定など）で替わっていれば、先にエンジンを合わせる。
    fn strike(&self, action: Action, direction: usize, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            ime::follow(cx);
            let _ = this.update(cx, |this, cx| this.typed(action, direction, cx));
        });
    }

    fn typed(&mut self, action: Action, direction: usize, cx: &mut Context<Self>) {
        self.sync(cx);
        self.turn += 1;
        match action {
            Action::Cell(at) => {
                let (script, flick) = self.script(cx);
                let cells = self.cells(script, cx);
                let Some(cell) = cells.get(at) else {
                    return;
                };
                self.typist.recall(ime::last_typed(cx));
                let mut act = self.typist.press(at, cell, direction, flick);
                if let Act::Type { text, .. } = &mut act
                    && self.shift != Shift::Off
                {
                    *text = text.to_uppercase();
                    if self.shift == Shift::Once {
                        self.shift = Shift::Off;
                    }
                }
                self.act(act, cx);
                self.settle_later(cx);
            }
            Action::Undo => {
                let script = self.script(cx).0;
                let act = self.typist.back(&self.cells(script, cx));
                self.act(act, cx);
                self.settle_later(cx);
            }
            Action::Globe => {
                self.settle(cx);
                self.list_open = !self.list_open;
            }
            Action::Face(face) => {
                self.typist = Typist::default();
                (self.face, self.shift) = (face, Shift::Off);
                cx.defer(move |cx| ime::set_direct(face != Face::Main, cx));
            }
            Action::Shift => {
                self.shift = match self.shift {
                    Shift::Off => Shift::Once,
                    Shift::Once => Shift::Lock,
                    Shift::Lock => Shift::Off,
                };
            }
            // 続けて押している途中の → は、次の字へ進める（同じキーの字を続けて打てる）。
            Action::Key(keysym::RIGHT) if self.typist.cycling() => self.settle(cx),
            Action::Key(keysym::BACKSPACE) => match self.typist.erase() {
                Some(left) => cx.defer(move |cx| ime::hold(dots(left), None, true, cx)),
                None => self.key(keysym::BACKSPACE, false, cx),
            },
            Action::Key(key) => {
                self.typist = Typist::default();
                self.key(key, false, cx);
            }
            Action::Mark(c) => {
                self.typist = Typist::default();
                let input = self.letter(c, false, cx);
                send_key(self.target, input, cx);
            }
        }
        cx.notify();
    }

    /// 続けて押していた字に決める。
    fn settle(&mut self, cx: &mut Context<Self>) {
        self.typist.settle();
        // 続きを待つ ㆍ は、打つものが無いので見せたままにする。
        cx.defer(ime::release_letter);
    }

    /// しばらく打たなければ、続けて押していた字に決める。
    fn settle_later(&mut self, cx: &mut Context<Self>) {
        if !self.typist.cycling() {
            return;
        }
        let turn = self.turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                if this.turn == turn {
                    this.settle(cx);
                }
            });
        })
        .detach();
    }

    fn press_down(
        &mut self,
        action: Action,
        hand: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let control = cx.try_global::<crate::PanelControl>();
        let controller = control.and_then(|c| c.controllers.iter().find(|c| side(c.hand) == hand));
        self.pointers[hand].press = Some(Press {
            action,
            direction: 0,
            aim: controller.map_or(Vec3::ZERO, |c| c.aim.forward()),
            up: control.map_or(Vec3::Y, |c| c.hmd.orientation * Vec3::Y),
        });
        let sound = match action {
            Action::Key(keysym::BACKSPACE) => key_sound("BKSP"),
            Action::Key(keysym::RETURN) => key_sound("RTRN"),
            Action::Key(keysym::SPACE) => key_sound("SPCE"),
            _ => key_sound(""),
        };
        play(self.panel, sound, at, cx);
        // 字のキーは、フリックの向きが決まってから（離したときに）打つ。
        if !matches!(action, Action::Cell(_)) {
            self.strike(action, 0, cx);
        }
        let repeats = [keysym::BACKSPACE, keysym::LEFT, keysym::RIGHT].map(Action::Key);
        if repeats.contains(&action) {
            self.repeat(action, hand, cx);
        }
        cx.notify();
    }

    /// キー `action` を、手 `hand` が離すまで繰り返し打つ。
    fn repeat(&mut self, action: Action, hand: usize, cx: &mut Context<Self>) {
        self.turn += 1;
        let owner = Some((hand, self.turn));
        self.repeating = owner;
        cx.spawn(async move |this, cx| {
            let mut delay = REPEAT_AFTER;
            loop {
                cx.background_executor().timer(delay).await;
                let going = this.update(cx, |this, cx| {
                    let going = this.repeating == owner;
                    if going {
                        this.strike(action, 0, cx);
                    }
                    going
                });
                if !going.unwrap_or(false) {
                    break;
                }
                delay = REPEAT_EVERY;
            }
        })
        .detach();
    }

    fn stop_repeat(&mut self, hand: usize) {
        self.repeating = self.repeating.filter(|(owner, _)| *owner != hand);
    }

    /// 手 `hand` が離した。
    fn lift(&mut self, hand: usize, cx: &mut Context<Self>) {
        self.steer(cx);
        self.stop_repeat(hand);
        if let Some(press) = self.pointers[hand].press.take() {
            if matches!(press.action, Action::Cell(_)) {
                self.strike(press.action, press.direction, cx);
            }
            cx.notify();
        }
    }

    /// 押しているキーの向きを、コントローラの今の姿勢に合わせる。
    fn steer(&mut self, cx: &gpui::App) {
        let control = cx.try_global::<crate::PanelControl>();
        for c in control.iter().flat_map(|c| &c.controllers) {
            if let Some(press) = &mut self.pointers[side(c.hand)].press {
                press.direction = turned(press.aim, c.aim.forward(), press.up);
            }
        }
    }

    /// 手 `hand` がパネルの外へ出たか、パネルを掴んだ。押している間は外へ出ても届く（[`kernel::PanelCommand::Capture`]）ので、
    /// 押していたキーは打たない。
    fn leave(&mut self, hand: usize, cx: &mut Context<Self>) {
        self.pointers[hand] = Pointer::default();
        self.stop_repeat(hand);
        cx.notify();
    }
}

/// 続きを待つ `count` 個の ㆍ。
fn dots(count: usize) -> String {
    "ㆍ".repeat(count)
}

/// 手 `hand` の [`KeyPad::pointers`] の位置。
fn side(hand: Hand) -> usize {
    usize::from(hand == Hand::Right)
}

/// 中央からのずれ (`x`, `y`)（右と下が正）の向き。0 は中央（ずれが [`TURN`] 未満）、1 から左、上、右、下（[`Cell::flick`] の順）。
fn flicked(x: f32, y: f32) -> usize {
    match (x.hypot(y) < TURN, x.abs() > y.abs()) {
        (true, _) => 0,
        (_, true) if x < 0. => 1,
        (_, true) => 3,
        (_, false) if y < 0. => 2,
        (_, false) => 4,
    }
}

/// コントローラを、レーザーの向き `from` から `to` へ回した向き（[`flicked`]）。上下左右は、頭の上方向 `up` から決める。
fn turned(from: Vec3, to: Vec3, up: Vec3) -> usize {
    let right = from.cross(up).normalize_or_zero();
    let up = right.cross(from);
    flicked(to.dot(right), -to.dot(up))
}

/// 面 `face` のキーの並び。
fn slots(face: Face) -> Vec<Slot> {
    let mut slots = Vec::new();
    let mut put = |id: &str, action, at, size| {
        let id = format!("pad-{id}");
        slots.push(Slot {
            id,
            action,
            at,
            size,
        });
    };
    let row = |n: usize| TOP_U + n as f32 * ROW_U;
    let top = (COLUMN_U, TOP_U);
    put("globe", Action::Globe, (0., 0.), top);
    put("escape", Action::Key(keysym::ESCAPE), (COLUMN_U, 0.), top);
    if face == Face::Latin {
        latin_slots(&mut put);
        return slots;
    }
    let key = (COLUMN_U, ROW_U);
    const NAMES: [&str; 12] = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "star", "0", "hash",
    ];
    for (i, name) in NAMES.into_iter().enumerate() {
        let left = COLUMN_U * (1 + i % 3) as f32;
        put(name, Action::Cell(i), (left, row(i / 3)), key);
    }
    let other = match face {
        Face::Digits => ("main", Action::Face(Face::Main)),
        _ => ("digits", Action::Face(Face::Digits)),
    };
    let left = [
        ("undo", Action::Undo),
        ("left", Action::Key(keysym::LEFT)),
        other,
        ("latin", Action::Face(Face::Latin)),
    ];
    let right = [
        ("backspace", Action::Key(keysym::BACKSPACE)),
        ("right", Action::Key(keysym::RIGHT)),
        ("space", Action::Key(keysym::SPACE)),
        ("enter", Action::Key(keysym::RETURN)),
    ];
    for (x, column) in [(0., left), (WIDTH_U - COLUMN_U, right)] {
        for (n, (id, action)) in column.into_iter().enumerate() {
            put(id, action, (x, row(n)), key);
        }
    }
    slots
}

/// 英字の面のキーを、QWERTY に並べて `put` で置く。
fn latin_slots(put: &mut impl FnMut(&str, Action, (f32, f32), (f32, f32))) {
    let row = |n: usize| TOP_U + n as f32 * ROW_U;
    let top = (COLUMN_U, TOP_U);
    let arrows = [("left", keysym::LEFT), ("right", keysym::RIGHT)];
    for (i, (id, key)) in arrows.into_iter().enumerate() {
        put(id, Action::Key(key), (COLUMN_U * (2 + i) as f32, 0.), top);
    }
    let key = WIDTH_U / 10.;
    let mut at = 0;
    for (n, letters) in QWERTY.iter().enumerate() {
        let left = (WIDTH_U - letters.len() as f32 * key) / 2.;
        for (i, c) in letters.chars().enumerate() {
            let place = (left + i as f32 * key, row(n));
            put(&c.to_string(), Action::Cell(at), place, (key, ROW_U));
            at += 1;
        }
    }
    // 下の段の左右に残る幅。
    let side = (WIDTH_U - QWERTY[2].len() as f32 * key) / 2.;
    let erase = Action::Key(keysym::BACKSPACE);
    put("shift", Action::Shift, (0., row(2)), (side, ROW_U));
    put("backspace", erase, (WIDTH_U - side, row(2)), (side, ROW_U));
    let bottom = [
        ("digits", Action::Face(Face::Digits), side),
        ("main", Action::Face(Face::Main), side),
        ("comma", Action::Mark(','), key),
        (
            "space",
            Action::Key(keysym::SPACE),
            WIDTH_U - 3. * side - 2. * key,
        ),
        ("period", Action::Mark('.'), key),
        ("enter", Action::Key(keysym::RETURN), side),
    ];
    let mut left = 0.;
    for (id, action, width) in bottom {
        put(id, action, (left, row(3)), (width, ROW_U));
        left += width;
    }
}

/// [`Cell::flick`] の順の、中央からの向き（右と下が正）。
const DIRECTIONS: [(f32, f32); 5] = [(0., 0.), (-1., 0.), (0., -1.), (1., 0.), (0., 1.)];
/// フリックで打つ字の吹き出しの大きさと、キーを指す三角の高さ（幅はその 2 倍。px）。
const BALLOON: f32 = 64.;
const TAIL: f32 = 10.;

/// 向き `direction` の吹き出しの輪郭。押しているキーの側の辺に、キーの中心 `key` を指す三角を付ける。
fn balloon_outline(direction: usize, key: (f32, f32), radius: f32) -> Vec<(f32, f32)> {
    let body = [(0., 0.), (BALLOON, 0.), (BALLOON, BALLOON), (0., BALLOON)];
    let mut outline = components::rounded_polygon(&body, radius);
    // 三角を付ける辺。上、右、下、左の順で、角を右回りにたどる。
    let side = direction % 4;
    let along = if matches!(side, 0 | 2) { key.0 } else { key.1 };
    let along = along.clamp(radius + TAIL, BALLOON - radius - TAIL);
    let tail = [(-TAIL, 0.), (0., TAIL), (TAIL, 0.)].map(|(by, out)| match side {
        0 => (along + by, -out),
        1 => (BALLOON + out, along + by),
        2 => (along - by, BALLOON + out),
        _ => (-out, along - by),
    });
    let after = outline.len() / 4 * (side + 1);
    outline.splice(after..after, tail);
    outline
}

impl KeyPad {
    /// キーに出す字かアイコン。`cell` は、字のキーの中身。
    fn legend(
        &self,
        slot: &Slot,
        cell: Option<&Cell>,
        script: Option<Script>,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let low = rgba(theme.neutral_text_low);
        let glyph = |icon| {
            let icon = design::icon(icon).size(px(font_size::LG));
            icon.color(low).into_any_element()
        };
        let word = |text: gpui::SharedString| {
            let text = div().text_size(px(font_size::MD)).child(text);
            text.into_any_element()
        };
        match slot.action {
            Action::Cell(_) => cell.map_or_else(
                || gpui::Empty.into_any_element(),
                |cell| self.letters(slot, cell, theme),
            ),
            Action::Globe => globe_legend(theme, 1.),
            Action::Undo => glyph(&icons::ARROW_COUNTER_CLOCKWISE),
            Action::Face(Face::Main) => word(script.map_or("", Script::name).into()),
            Action::Face(Face::Latin) => word("ABC".into()),
            Action::Face(Face::Digits) => word("?123".into()),
            Action::Shift => design::icon(&icons::ARROW_FAT_UP)
                .size(px(font_size::LG))
                .weight(match self.shift {
                    Shift::Off => design::Weight::Regular,
                    _ => design::Weight::Fill,
                })
                .color(match self.shift {
                    Shift::Lock => rgba(theme.accent_text),
                    _ => low,
                })
                .into_any_element(),
            Action::Key(keysym::BACKSPACE) => glyph(&icons::BACKSPACE),
            Action::Key(keysym::LEFT) => glyph(&icons::ARROW_LEFT),
            Action::Key(keysym::RIGHT) => glyph(&icons::ARROW_RIGHT),
            Action::Key(keysym::RETURN) => glyph(&icons::ARROW_ELBOW_DOWN_LEFT),
            Action::Key(keysym::ESCAPE) => word("Esc".into()),
            Action::Key(_) => word(i18n::t(cx, "keyboard.space")),
            Action::Mark(c) => word(c.to_string().into()),
        }
    }

    /// 字のキーの刻印。中央の字の周りに、フリックで打つ字を小さく置く。
    fn letters(&self, slot: &Slot, cell: &Cell, theme: &Theme) -> gpui::AnyElement {
        let (width, height) = self.inner(slot);
        let center = match (cell.label, cell.flick[0]) {
            (Some(label), _) => label.to_owned(),
            (None, Some(c)) if self.shift != Shift::Off => c.to_uppercase().collect(),
            (None, c) => c.map(String::from).unwrap_or_default(),
        };
        let place = |direction: usize, text: String| {
            let size = match direction {
                0 if text.chars().count() > 1 => font_size::MD,
                0 => font_size::LG,
                _ => font_size::SM,
            };
            // 周りの字は、キーの縁から少し内側に中心を置く。
            let (x, y) = DIRECTIONS[direction];
            div()
                .absolute()
                .left(px(x * width * 0.36))
                .top(px(y * height * 0.34))
                .w(px(width))
                .h(px(height))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(size))
                .when(direction > 0, |d| {
                    d.text_color(rgba(theme.neutral_text_low))
                        .font_weight(gpui::FontWeight::NORMAL)
                })
                .child(text)
        };
        let around = (1..5).filter_map(|i| Some(place(i, cell.flick[i]?.into())));
        div()
            .relative()
            .size_full()
            .child(place(0, center))
            .children(around.filter(|_| cell.label.is_none()))
            .into_any_element()
    }

    /// 押しているキーの隣に、回した向き `direction` の字を、キーを指す吹き出しで出す。
    fn balloon(
        &self,
        slot: &Slot,
        cell: &Cell,
        direction: usize,
        theme: &Theme,
    ) -> Option<impl IntoElement + use<>> {
        let c = cell.flick[direction].filter(|_| direction > 0)?;
        let (x, y) = DIRECTIONS[direction];
        let center = |at: f32, size: f32| (at + size / 2.) * KEY_UNIT;
        let key = (
            center(slot.at.0, slot.size.0),
            center(slot.at.1, slot.size.1),
        );
        let reach = |size: f32| (size * KEY_UNIT + BALLOON) / 2. + TAIL;
        // 端のキーでも、キーの並びからはみ出さない所に置く。
        let room = |at: f32, all: f32| (at - BALLOON / 2.).clamp(0., all * KEY_UNIT - BALLOON);
        let left = room(key.0 + x * reach(slot.size.0), WIDTH_U);
        let top = room(key.1 + y * reach(slot.size.1), TOP_U + 4. * ROW_U);
        let radius = self.appearance.corner_radius;
        let outline = balloon_outline(direction, (key.0 - left, key.1 - top), radius);
        let balloon = components::shaped_button(theme, format!("flick-{direction}"), outline, 0.)
            .inert()
            .colors([theme.accent_solid; 3])
            .content(c.to_string())
            .absolute()
            .left(px(left))
            .top(px(top))
            .size(px(BALLOON))
            .rounded(px(radius))
            .shadow(components::raised_shadow(theme.neutral_border_subtle))
            .text_color(rgba(theme.on_accent))
            .text_size(px(font_size::LG));
        Some(balloon)
    }

    /// キーの塗りの大きさ（px。隙間を除く）。
    fn inner(&self, slot: &Slot) -> (f32, f32) {
        let gap = self.appearance.gap;
        (slot.size.0 * KEY_UNIT - gap, slot.size.1 * KEY_UNIT - gap)
    }

    /// キー `slot`。押す場所は、隙間を含むキーのセル全体にする（ほかのキーボードと同じ）。
    fn slot(
        &self,
        slot: &Slot,
        cell: Option<&Cell>,
        script: Option<Script>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let action = slot.action;
        let (width, height) = self.inner(slot);
        let KeyAppearance { gap, corner_radius } = self.appearance;
        let pointers = self.pointers.iter();
        let hovered = pointers.clone().any(|p| p.hover == Some(action));
        let pressed = pointers.filter_map(|p| p.press).any(|p| p.action == action);
        let selected = match action {
            Action::Shift => self.shift != Shift::Off,
            Action::Globe => self.list_open,
            _ => false,
        };
        let outline = vec![(0., 0.), (width, 0.), (width, height), (0., height)];
        let face = components::shaped_button(theme, slot.id.clone(), outline, corner_radius)
            .colors(key_colors(theme, cell.is_some()))
            .pointer(hovered, pressed)
            .selected(selected)
            .content(self.legend(slot, cell, script, theme, cx))
            .absolute()
            .left(px(gap / 2.))
            .top(px(gap / 2.))
            .w(px(width))
            .h(px(height));
        let sound: gpui::SharedString = slot.id.clone().into();
        div()
            .absolute()
            .left(px(slot.at.0 * KEY_UNIT))
            .top(px(slot.at.1 * KEY_UNIT))
            .w(px(slot.size.0 * KEY_UNIT))
            .h(px(slot.size.1 * KEY_UNIT))
            .child(face)
            .on_mouse_move(cx.listener(move |this, _, window, cx| {
                if let Some(hand) = input_hand(window, cx) {
                    this.pointers[hand].seen = Some(action);
                }
                design::cue::hover(&sound, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    if let Some(hand) = input_hand(window, cx) {
                        this.press_down(action, hand, e.position, cx);
                    }
                }),
            )
    }
}

/// 手ごとの移動、解放、退出を受け取る見えない要素。押したまま、キーの外へ動かしても受け取る。
fn tracker(view: gpui::WeakEntity<KeyPad>) -> impl IntoElement {
    let listen = move |_, _, window: &mut Window, _: &mut gpui::App| {
        let moved = view.clone();
        window.on_mouse_event(move |_: &gpui::MouseMoveEvent, phase, window, cx| {
            let Some(hand) = input_hand(window, cx) else {
                return;
            };
            let _ = moved.update(cx, |this, cx| match phase {
                // この後に、指されているキーが `seen` に入る。
                gpui::DispatchPhase::Capture => this.pointers[hand].seen = None,
                gpui::DispatchPhase::Bubble => {
                    let pointer = &mut this.pointers[hand];
                    if pointer.hover != pointer.seen {
                        pointer.hover = pointer.seen;
                        cx.notify();
                    }
                }
            });
        });
        let lifted = view.clone();
        window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Capture
                && e.button == MouseButton::Left
                && let Some(hand) = input_hand(window, cx)
            {
                let _ = lifted.update(cx, |this, cx| this.lift(hand, cx));
            }
        });
        let left = view.clone();
        window.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Bubble
                && let Some(hand) = input_hand(window, cx)
            {
                let _ = left.update(cx, |this, cx| this.leave(hand, cx));
            }
        });
    };
    gpui::canvas(|_, _, _| {}, listen).absolute().size_0()
}

impl Render for KeyPad {
    // ponytail: キーは 40 個ほどなので、指すキーが変わるたびに全体を組み直す。重ければ KeyboardView のように層を分ける。
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.steer(cx);
        // 押している間は、コントローラの姿勢を毎フレーム読む。
        if self.pointers.iter().any(|p| p.press.is_some()) {
            design::drive::keep_drawing(window, cx);
        }
        let theme = Theme::current(cx);
        let script = self.script(cx).0;
        let cells = self.cells(script, cx);
        let (mut keys, mut balloons) = (Vec::new(), Vec::new());
        for slot in slots(self.face(script, cx)) {
            let cell = match slot.action {
                Action::Cell(at) => cells.get(at),
                _ => None,
            };
            for press in self.pointers.iter().filter_map(|p| p.press) {
                if press.action == slot.action
                    && let Some(cell) = cell.filter(|c| c.label.is_none())
                {
                    balloons.extend(self.balloon(&slot, cell, press.direction, &theme));
                }
            }
            keys.push(self.slot(&slot, cell, script, &theme, cx));
        }
        let open = self.list_open;
        let list = keyboard_list(&theme, window, cx, open, false, |this, picked, cx| {
            this.list_open = false;
            if picked == Some(true) {
                *this = Self {
                    appearance: this.appearance,
                    ..Self::new(this.panel, this.target)
                };
                ime::set_direct(false, cx);
            }
        });
        div()
            .debug_selector(|| "key-pad".into())
            .relative()
            .flex_none()
            .w(px(WIDTH_U * KEY_UNIT))
            .h(px((TOP_U + 4. * ROW_U) * KEY_UNIT))
            // キーの字の大きさは、キーの大きさに合わせて決めてある。
            .text_exact()
            .text_color(rgba(theme.neutral_text))
            .child(tracker(cx.weak_entity()))
            .children(keys)
            .children(balloons)
            .child(
                div()
                    .absolute()
                    .w(px(COLUMN_U * KEY_UNIT))
                    .h(px(TOP_U * KEY_UNIT))
                    .child(list),
            )
    }
}
