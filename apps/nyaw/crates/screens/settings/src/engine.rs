//! 変換エンジンの設定（キーボードの一覧から、エンジンごとに開く詳細画面）。項目は、エンジンから届いたもの
//! （[`kernel::subsystems::ime::Settings`]）を並べる。エンジンを足しても、画面は変えなくてよい。
//!
//! - `page`: 好みの設定、ユーザー辞書（`words_page`）への行、学習した内容の消去。
//! - `words_page`: 単語を登録する欄と、登録した単語の一覧。

use std::{cell::OnceCell, collections::HashMap};

use design::components::{self, Variant};
use design::{Theme, font_size, spacing};
use gpui::{
    App, Context, Div, FocusHandle, SharedString, UniformListScrollHandle, Window, div, prelude::*,
    px, rgba,
};
use kernel::subsystems::ime::{Choice, Dictionary, Edit, Engine, Learning, OFF, ON, Reading, Word};
use ui::keyboard::{
    composing, edit_engine, engine_answer, engine_answered, engine_settings, keep_engine_answer,
};

use crate::{Page, Settings, confirm::Confirm, keyboards};

/// 開いているエンジンと、登録する単語の欄の状態。
#[derive(Default)]
pub struct Opened {
    pub id: String,
    pub name: SharedString,
    /// 選択肢を開いている行。
    menu: Option<SharedString>,
    /// 変更を要求した好みの値と、その変更の番号（項目の ID ごと）。その変更の結果が届くまでは、画面はこの値を見せ、
    /// 次の操作もこの値から決める（結果を待つ間にスイッチを2回押しても、同じ値を2回送らない）。届いた後は、届いた
    /// 設定の値を使う（変えられなかったときは元の値に戻る。後でほかの変更を待つ間も、この値には戻らない）。
    sent: HashMap<String, (u64, String)>,
    text: Field,
    reading: Field,
    /// 単語の種類（[`Dictionary::kinds`] の位置）。
    kind: usize,
    /// 登録を要求して、結果を待っている単語。
    adding: Option<Adding>,
    pub(crate) scroll: UniformListScrollHandle,
}

/// 登録を要求した単語と、その変更の番号（[`edit_engine`]）、そのときの欄の文字列。
struct Adding {
    word: Word,
    edit: u64,
    text: String,
    reading: String,
}

impl Opened {
    /// 辞書の欄に打った単語と読み。
    pub fn typed(&self) -> (&str, &str) {
        (&self.text.value, &self.reading.value)
    }
}

#[derive(Default)]
struct Field {
    value: String,
    focus: OnceCell<FocusHandle>,
}

impl Settings {
    pub(crate) fn open_engine(&mut self, engine: Engine, cx: &mut Context<Self>) {
        ui::keyboard::open_engine_settings(engine.id.clone(), cx);
        self.engine = Opened {
            id: engine.id,
            name: engine.name.into(),
            ..Opened::default()
        };
        self.push(Page::Engine);
        cx.notify();
    }
}

/// 登録を要求した単語の結果が届いていれば、登録できたときだけ欄を空にする。登録できなかったときは、打ち直さずに
/// 登録し直せるように残す。待つ間に欄を打ち直していれば、新しく打った方は消さない。成否は、その登録への結果で決める
/// （待つ間に要求した削除などの結果では決めない）。
pub(crate) fn settle_added(s: &mut Settings, cx: &App) {
    let Some(adding) = &s.engine.adding else {
        return;
    };
    let Some(settings) = engine_answer(adding.edit, cx) else {
        return;
    };
    // 保存できた後にエンジンを再起動できなかったときは、単語の一覧が届かないが、登録はできている。
    let words = settings.dictionary.as_ref().map(|d| &d.words);
    let added = !settings.failed
        && (settings.unavailable || words.is_some_and(|words| words.contains(&adding.word)));
    let unchanged = s.engine.text.value == adding.text && s.engine.reading.value == adding.reading;
    if added && unchanged {
        s.engine.text.value.clear();
        s.engine.reading.value.clear();
    }
    s.engine.adding = None;
}

/// エンジンの `kind`（項目、値、単語の種類）の翻訳。翻訳が無いもの（Linux でユーザーが導入したエンジンなど）は `name` のまま出す。
fn named(kind: &str, id: &str, name: &str, cx: &App) -> SharedString {
    let text = i18n::get(i18n::current(cx), &format!("settings.engine.{kind}.{id}"));
    text.map_or_else(|| name.to_owned().into(), SharedString::new_static)
}

/// 前の変更を反映できなかったか、エンジンを起動できなかったことの知らせ。どちらも無ければ空。
fn failures(settings: &kernel::subsystems::ime::Settings, theme: &Theme, cx: &App) -> Vec<Div> {
    let card = |selector: &'static str, key| {
        components::card(theme)
            .debug_selector(move || selector.into())
            .p(px(spacing::LG))
            .text_color(rgba(theme.danger_text))
            .child(i18n::t(cx, key))
    };
    let failed = settings
        .failed
        .then(|| card("engine-failed", "settings.engine.failed"));
    let unavailable = settings
        .unavailable
        .then(|| card("engine-unavailable", "settings.engine.unavailable"));
    failed.into_iter().chain(unavailable).collect()
}

pub(crate) fn page(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Div> {
    let Some(settings) = engine_settings(&s.engine.id, cx).cloned() else {
        let spinner = components::spinner(theme, font_size::LG);
        return vec![div().flex().justify_center().child(spinner)];
    };
    let mut page = failures(&settings, theme, cx);
    let options = settings.options.iter();
    let options: Vec<_> = options.map(|o| option(s, theme, o, window, cx)).collect();
    if !options.is_empty() {
        page.push(components::list(theme, options));
    }
    if let Some(dictionary) = &settings.dictionary {
        let count = dictionary.words.len();
        let label = i18n::tf(cx, "settings.engine.words_count", &[("count", &count)]);
        let words =
            components::list_item(theme, "engine-words", &design::icons::BOOK_BOOKMARK, label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.push(Page::EngineWords);
                    cx.notify();
                }));
        page.push(components::list(theme, [words]));
    }
    match settings.learning {
        Learning::Own => {
            let body = match settings.learned_together {
                true => "settings.engine.forget_body_together",
                false => "settings.engine.forget_body",
            };
            let forget = components::menu_item(
                theme,
                "engine-forget",
                &design::icons::TRASH,
                i18n::t(cx, "settings.engine.forget"),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let engine = this.engine.id.clone();
                let confirm = Confirm {
                    icon: &design::icons::TRASH,
                    title: i18n::t(cx, "settings.engine.forget_title"),
                    body: i18n::t(cx, body),
                    ok: i18n::t(cx, "settings.keyboards.forget_ok"),
                    variant: Variant::Danger,
                    action: std::rc::Rc::new(move |cx| {
                        edit_engine(engine.clone(), Edit::Forget, cx);
                    }),
                };
                confirm.open(this.panel, window, cx);
            }));
            page.push(components::list(theme, [forget]));
        }
        Learning::Shared => page.push(note(theme, "engine-shared", "settings.engine.shared", cx)),
        Learning::Unknown => {}
    }
    if page.is_empty() {
        page.push(note(theme, "engine-empty", "settings.engine.empty", cx));
    }
    page
}

fn note(theme: &Theme, id: &'static str, key: &str, cx: &App) -> Div {
    components::card(theme)
        .debug_selector(|| id.into())
        .p(px(spacing::LG))
        .text_color(rgba(theme.neutral_text_low))
        .child(i18n::t(cx, key))
}

/// 好みの項目 `choice` の行。
fn option(
    s: &Settings,
    theme: &Theme,
    choice: &Choice,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> components::Button {
    let id = format!("engine-option-{}", choice.id);
    let label = named("option", &choice.id, &choice.name, cx);
    let glyph = &design::icons::SLIDERS_HORIZONTAL;
    // 結果を待っている間は、最後に要求した値を示す（続けて押すと、その値から変える）。結果が届いた値は使わない。
    let sent = s.engine.sent.get(&choice.id);
    let sent = sent.filter(|(edit, _)| !engine_answered(*edit, cx));
    let now = sent.map_or(&choice.value, |(_, value)| value);
    let set = |row: components::Button, value: &str, cx: &mut Context<Settings>| {
        let (id, value) = (choice.id.clone(), value.to_owned());
        row.on_click(cx.listener(move |this, _, _, cx| {
            let edit = Edit::Set {
                id: id.clone(),
                value: value.clone(),
            };
            let edit = edit_engine(this.engine.id.clone(), edit, cx);
            this.engine.sent.insert(id.clone(), (edit, value.clone()));
            this.engine.menu = None;
            cx.notify();
        }))
    };
    if choice.values.is_empty() {
        let on = now == ON;
        let to = if on { OFF } else { ON };
        return set(components::switch_item(theme, id, glyph, label, on), to, cx);
    }
    let name = |(value, name): &(String, String), cx: &App| {
        named(&format!("value.{}", choice.id), value, name, cx)
    };
    let chosen = now.clone();
    let now = choice.values.iter().find(|(v, _)| *v == chosen);
    let now = now.map_or_else(|| chosen.clone().into(), |v| name(v, cx));
    let items = choice.values.iter().enumerate().map(|(i, value)| {
        let chosen = value.0 == chosen;
        let id = format!("{id}-{i}");
        let row = components::select_option(theme, id, name(value, cx), chosen);
        set(row, &value.0, cx)
    });
    let items: Vec<_> = items.collect();
    select(s, theme, id.into(), label, now, items, window, cx)
}

/// 選択肢 `items` を開く行。
#[allow(clippy::too_many_arguments)]
fn select(
    s: &Settings,
    theme: &Theme,
    id: SharedString,
    label: SharedString,
    now: SharedString,
    items: Vec<components::Button>,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> components::Button {
    let open = s.engine.menu.as_ref() == Some(&id);
    let dismiss = cx.listener(|this: &mut Settings, _, _, cx| {
        this.engine.menu = None;
        cx.notify();
    });
    let popover = components::menu_popover(theme, window, cx, id.clone(), open, items, dismiss);
    let glyph = &design::icons::SLIDERS_HORIZONTAL;
    components::select(theme, id.clone(), glyph, label, now)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.engine.menu = Some(id.clone());
            cx.notify();
        }))
        .child(popover)
}

/// ユーザー辞書の画面。
pub(crate) fn words_page(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Div> {
    let Some(settings) = engine_settings(&s.engine.id, cx).cloned() else {
        return Vec::new();
    };
    let failed = failures(&settings, theme, cx);
    let Some(dictionary) = settings.dictionary else {
        return failed;
    };
    let form = form(s, theme, &dictionary, window, cx);
    let count = dictionary.words.len();
    let list = match count {
        0 => note(theme, "engine-no-words", "settings.engine.no_words", cx),
        _ => keyboards::long_list(
            theme,
            &s.engine.scroll,
            &s.hero(Some(crate::Page::EngineWords)),
            count,
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                let theme = Theme::current(cx);
                range.map(|i| word(&theme, &dictionary, i, cx)).collect()
            }),
        ),
    };
    failed.into_iter().chain([form, list]).collect()
}

/// 登録した `i` 番目の単語の行。新しいものを上に出す。
fn word(theme: &Theme, dictionary: &Dictionary, i: usize, cx: &mut Context<Settings>) -> Div {
    let word = &dictionary.words[dictionary.words.len() - 1 - i];
    let mut detail = word.reading.clone();
    if !word.kind.is_empty() {
        detail = format!("{detail} · {}", named("kind", &word.kind, &word.kind, cx));
    }
    let removed = word.clone();
    let remove = components::icon_button(
        theme,
        format!("engine-word-remove-{i}"),
        &design::icons::TRASH,
        i18n::t(cx, "settings.keyboards.remove"),
        Variant::Ghost,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        let edit = Edit::Remove(removed.clone());
        edit_engine(this.engine.id.clone(), edit, cx);
    }));
    let line = if i == 0 {
        0
    } else {
        theme.neutral_border_subtle
    };
    div()
        .debug_selector(move || format!("engine-word-{i}"))
        .w_full()
        .h(px(components::BUTTON_HEIGHT + spacing::SM * 2.0))
        .flex()
        .items_center()
        .gap(px(spacing::MD))
        .px(px(spacing::LG))
        .border_t_1()
        .border_color(rgba(line))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(word.text.clone()))
                .child(
                    div()
                        .truncate()
                        .text_size(px(font_size::SM))
                        .text_color(rgba(theme.neutral_text_low))
                        .child(detail),
                ),
        )
        .child(remove)
}

/// 単語を登録する欄。登録できない間は、ボタンを押せない。
fn form(
    s: &Settings,
    theme: &Theme,
    dictionary: &Dictionary,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Div {
    let reading = match dictionary.reading {
        Reading::Kana => "settings.engine.reading_kana",
        Reading::Letters => "settings.engine.reading_letters",
        Reading::Zhuyin => "settings.engine.reading_zhuyin",
    };
    let field = |id: &'static str,
                 key: &str,
                 field: &Field,
                 edit: fn(&mut Settings) -> &mut String,
                 cx: &mut Context<Settings>| {
        let focus = field.focus.get_or_init(|| cx.focus_handle());
        keyboards::text_field(
            id,
            None,
            &field.value,
            i18n::t(cx, key),
            focus,
            theme,
            edit,
            cx,
        )
    };
    let text = field(
        "engine-word-text",
        "settings.engine.word",
        &s.engine.text,
        |s| &mut s.engine.text.value,
        cx,
    );
    let reading = field(
        "engine-word-reading",
        reading,
        &s.engine.reading,
        |s| &mut s.engine.reading.value,
        cx,
    );
    let kind = dictionary.kinds.get(s.engine.kind).cloned();
    let kinds = kind.clone().map(|kind| {
        let now = named("kind", &kind, &kind, cx);
        let items = dictionary.kinds.iter().enumerate().map(|(i, kind)| {
            let name = named("kind", kind, kind, cx);
            let id = format!("engine-word-kind-{i}");
            components::select_option(theme, id, name, i == s.engine.kind).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.engine.kind = i;
                    this.engine.menu = None;
                    cx.notify();
                },
            ))
        });
        let items = items.collect();
        let label = i18n::t(cx, "settings.engine.word_kind");
        let id = "engine-word-kind".into();
        select(s, theme, id, label, now, items, window, cx)
    });
    let kind = kind.unwrap_or_default();
    let word = dictionary.word(&s.engine.text.value, &s.engine.reading.value, &kind);
    let add = components::button(
        theme,
        "engine-word-add",
        i18n::t(cx, "settings.engine.add_word"),
        Variant::Primary,
    );
    // 変換中の文字列は、確定して欄に入るまで単語に含まれない。登録を待っている間も、もう一度は押せない。
    let waiting = composing(cx) || s.engine.adding.is_some();
    let add = match word {
        Some(word) if !waiting => add.on_click(cx.listener(move |this, _, _, cx| {
            let edit = edit_engine(this.engine.id.clone(), Edit::Add(word.clone()), cx);
            keep_engine_answer(edit, cx);
            this.engine.adding = Some(Adding {
                word: word.clone(),
                edit,
                text: this.engine.text.value.clone(),
                reading: this.engine.reading.value.clone(),
            });
            cx.notify();
        })),
        _ => add.disabled(),
    };
    components::card(theme)
        .p(px(spacing::LG))
        .flex()
        .flex_col()
        .gap(px(spacing::MD))
        .child(text)
        .child(reading)
        .children(kinds)
        .child(div().flex().justify_end().child(add))
}
