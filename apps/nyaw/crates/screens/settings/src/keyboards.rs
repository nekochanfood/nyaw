//! キーボードの言語（入力 → キーボード（`settings-keyboard`）から開く `settings-keyboards`）: nyaw の入力欄に出すキーボード。1 項目は言語と
//! キーボードの種類の組で、1 行目に言語、2 行目に種類を出す。行の「…」のメニューで並べ替えと削除をする。追加は、言語を選ぶ
//! 画面（[`Page::AddKeyboard`]）と、その言語のキーボードを選ぶ画面（[`Page::AddKeyboardForm`]）の順に進む。

use design::components::{self, Button, Variant};
use design::{Theme, font_size, radius, spacing};
use gpui::{
    Context, Div, KeyDownEvent, SharedString, UniformListScrollHandle, Window, div, prelude::*, px,
    rgba, uniform_list,
};
use preferences::LanguageKeyboard;
use ui::keyboard::{
    LanguageEntry, can_convert, edit_keyboards, field_text, forget_failed, forget_learned,
    form_name, language_autonym, language_keyboards, language_name, languages_by_name,
    used_engines,
};

use crate::{Page, Settings, confirm::Confirm};

/// 追加の画面の状態。
#[derive(Default)]
pub struct Adding {
    /// 選んだ言語のコード。
    pub language: String,
    /// 言語の検索欄の文字列。
    query: String,
    focus: std::cell::OnceCell<gpui::FocusHandle>,
    scroll: UniformListScrollHandle,
}

impl Adding {
    /// 選んだ言語の名前（[`Page::AddKeyboardForm`] の見出し）。
    pub(crate) fn title(&self, cx: &gpui::App) -> SharedString {
        language_name(&self.language, cx)
    }
}

/// 配列のデータベースを読み込み終える前に開いたときは、終わってから描きなおす（言語の一覧と配列の名前が揃う）。
pub(crate) fn redraw_when_loaded(cx: &mut Context<Settings>) {
    use kernel::subsystems::keyboard;
    if keyboard::loaded().is_some() {
        return;
    }
    let load = cx.background_executor().spawn(async {
        let _ = keyboard::shared();
    });
    cx.spawn(async move |this, cx| {
        load.await;
        let _ = this.update(cx, |_, cx| cx.notify());
    })
    .detach();
}

pub(crate) fn page(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Div> {
    let low = rgba(theme.neutral_text_low);
    let intro = components::card(theme)
        .p(px(spacing::LG))
        .text_color(low)
        .child(i18n::t(cx, "settings.keyboards.intro"));
    let keyboards = ui::keyboard::keyboards(cx);
    let count = keyboards.list().len();
    let mut rows = Vec::new();
    for (i, keyboard) in keyboards.list().iter().enumerate() {
        if i > 0 {
            rows.push(div().h(px(1.0)).bg(rgba(theme.neutral_border_subtle)));
        }
        rows.push(row(s, theme, (i, count), keyboard, window, cx));
    }
    let add = components::list_item(
        theme,
        "keyboard-add",
        &design::icons::PLUS,
        i18n::t(cx, "settings.keyboards.add"),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.adding = Adding::default();
        this.push(Page::AddKeyboard);
        cx.notify();
    }));
    // 足してあるキーボードの変換エンジンの設定。
    let engines: Vec<_> = used_engines(cx)
        .into_iter()
        .enumerate()
        .map(|(i, engine)| {
            let label = i18n::tf(
                cx,
                "settings.keyboards.engine",
                &[
                    ("language", &language_name(&engine.language, cx)),
                    ("engine", &engine.name),
                ],
            );
            let id = format!("keyboard-engine-{i}");
            components::list_item(theme, id, &design::icons::TRANSLATE, label)
                .on_click(cx.listener(move |this, _, _, cx| this.open_engine(engine.clone(), cx)))
        })
        .collect();
    let forget = can_convert(cx).then(|| {
        // 画面を移らない操作なので、`list_item` の「>」は付けない。
        let forget = components::menu_item(
            theme,
            "keyboard-forget",
            &design::icons::TRASH,
            i18n::t(cx, "settings.keyboards.forget"),
        )
        .rounded(px(0.0))
        .px(px(spacing::LG))
        .on_click(cx.listener(|this, _, window, cx| confirm_forget(this.panel, window, cx)));
        let failed = forget_failed(cx).then(|| {
            div()
                .debug_selector(|| "keyboard-forget-failed".into())
                .px(px(spacing::LG))
                .pb(px(spacing::MD))
                .text_color(rgba(theme.danger_text))
                .child(i18n::t(cx, "settings.keyboards.forget_failed"))
        });
        components::list(theme, [forget]).children(failed)
    });
    let mut page = vec![
        intro,
        components::card(theme).flex().flex_col().children(rows),
        components::list(theme, [add]),
    ];
    if !engines.is_empty() {
        page.push(components::list(theme, engines));
    }
    page.extend(forget);
    page
}

/// 学習した内容を消す前に確かめる（元に戻せない）。
fn confirm_forget(panel: kernel::PanelId, window: &mut Window, cx: &mut gpui::App) {
    let confirm = Confirm {
        icon: &design::icons::TRASH,
        title: i18n::t(cx, "settings.keyboards.forget_title"),
        body: i18n::t(cx, "settings.keyboards.forget_body"),
        ok: i18n::t(cx, "settings.keyboards.forget_ok"),
        variant: Variant::Danger,
        action: std::rc::Rc::new(forget_learned),
    };
    confirm.open(panel, window, cx);
}

/// 一覧の `i` 番目（全部で `count` 個）の行。
fn row(
    s: &Settings,
    theme: &Theme,
    (i, count): (usize, usize),
    keyboard: &LanguageKeyboard,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Div {
    let item =
        |what: &str, glyph, label: SharedString, edit: fn(&mut preferences::Keyboards, usize)| {
            components::menu_item(theme, format!("keyboard-{what}-{i}"), glyph, label).on_click(
                cx.listener(move |this: &mut Settings, _, _, cx| {
                    edit_keyboards(cx, |k| edit(k, i));
                    this.keyboard_menu = None;
                    cx.notify();
                }),
            )
        };
    let up = (i > 0).then(|| {
        item(
            "up",
            &design::icons::ARROW_UP,
            i18n::t(cx, "settings.keyboards.move_up"),
            |k, i| k.swap(i, i - 1),
        )
    });
    let down = (i + 1 < count).then(|| {
        item(
            "down",
            &design::icons::ARROW_DOWN,
            i18n::t(cx, "settings.keyboards.move_down"),
            |k, i| k.swap(i, i + 1),
        )
    });
    let remove = (count > 1).then(|| {
        item(
            "remove",
            &design::icons::TRASH,
            i18n::t(cx, "settings.keyboards.remove"),
            |k, i| k.remove(i),
        )
    });
    let items: Vec<_> = [up, down, remove].into_iter().flatten().collect();
    let menu = (!items.is_empty()).then(|| {
        let id = format!("keyboard-menu-{i}");
        let open = s.keyboard_menu == Some(i);
        let dismiss = cx.listener(|this: &mut Settings, _, _, cx| {
            this.keyboard_menu = None;
            cx.notify();
        });
        let popover = components::menu_popover(theme, window, cx, id.clone(), open, items, dismiss);
        components::icon_button(
            theme,
            id,
            &design::icons::DOTS_THREE,
            i18n::t(cx, "settings.keyboards.more"),
            Variant::Ghost,
        )
        .relative()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.keyboard_menu = Some(i);
            cx.notify();
        }))
        .child(popover)
    });
    div()
        .debug_selector(move || format!("keyboard-row-{i}"))
        .min_h(px(components::BUTTON_HEIGHT))
        .flex()
        .items_center()
        .gap(px(spacing::MD))
        .px(px(spacing::LG))
        .py(px(spacing::SM))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .child(language_name(&keyboard.language, cx)),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(font_size::SM))
                        .text_color(rgba(theme.neutral_text_low))
                        .child(form_name(keyboard, cx)),
                ),
        )
        .children(menu)
}

/// 言語を選ぶ画面: 検索欄、推奨言語（表示言語）、すべての言語の一覧。推奨言語は、検索していないときだけ出す。
pub(crate) fn languages_page(s: &Settings, theme: &Theme, cx: &mut Context<Settings>) -> Vec<Div> {
    let named = languages_by_name(cx);
    let display = i18n::current(cx).code();
    let recommended: Vec<_> = named
        .iter()
        .filter(|(l, _)| l.code == display)
        .cloned()
        .collect();
    let found: Vec<(&'static LanguageEntry, SharedString)> = named
        .into_iter()
        .filter(|(l, _)| l.matches(&s.adding.query))
        .collect();
    let count = found.len();
    let list = long_list(
        theme,
        &s.adding.scroll,
        count,
        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
            let theme = Theme::current(cx);
            let rows = found[range.clone()].iter().zip(range);
            rows.map(|((language, name), i)| {
                let row = language_row(&theme, "language", language, name.clone(), cx);
                list_row(&theme, i, count, row)
            })
            .collect()
        }),
    );
    let label = |text: SharedString| {
        div()
            .px(px(spacing::LG))
            .text_size(px(font_size::SM))
            .text_color(rgba(theme.neutral_text_low))
            .child(text)
    };
    let mut page = vec![div().child(search(s, theme, cx))];
    if s.adding.query.trim().is_empty() && !recommended.is_empty() {
        let rows = recommended.into_iter().map(|(language, name)| {
            language_row(theme, "recommended", language, name, cx).rounded(px(radius::LG))
        });
        let rows: Vec<_> = rows.collect();
        let title = label(i18n::t(cx, "settings.keyboards.recommended"));
        page.push(
            div()
                .flex()
                .flex_col()
                .gap(px(spacing::SM))
                .child(title)
                .child(components::list(theme, rows)),
        );
    }
    let title = label(i18n::t(cx, "settings.keyboards.all_languages"));
    page.push(
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(spacing::SM))
            .child(title)
            .child(list),
    );
    page
}

/// 言語の行。表示言語での名前と、違えばその言語での名前（右に薄く）を出す。選ぶと、その言語のキーボードを選ぶ画面へ進む。
fn language_row(
    theme: &Theme,
    group: &str,
    language: &'static LanguageEntry,
    name: SharedString,
    cx: &mut Context<Settings>,
) -> Button {
    let autonym = language_autonym(&language.code);
    let autonym = (autonym != name).then(|| {
        div()
            .flex_shrink_0()
            .max_w(gpui::relative(0.45))
            .truncate()
            .text_color(rgba(theme.neutral_text_low))
            .child(autonym)
    });
    let id = format!("{group}-{}", language.code);
    components::menu_item(theme, id, &design::icons::GLOBE, name)
        .children(autonym)
        .on_click(cx.listener(|this, _, _, cx| {
            this.adding.language = language.code.clone();
            this.push(Page::AddKeyboardForm);
            cx.notify();
        }))
}

/// 選んだ言語のキーボードを選ぶ画面。選ぶと一覧に足して、一覧の画面へ戻る。足してあるものは選べない。
pub(crate) fn forms_page(s: &Settings, theme: &Theme, cx: &mut Context<Settings>) -> Vec<Div> {
    let added = ui::keyboard::keyboards(cx);
    let rows: Vec<_> = language_keyboards(&s.adding.language, cx)
        .into_iter()
        .enumerate()
        .map(|(i, keyboard)| {
            let taken = added.list().contains(&keyboard);
            let id = format!("keyboard-form-{i}");
            let row = components::select_option(theme, id, form_name(&keyboard, cx), taken)
                .rounded(px(0.0))
                .px(px(spacing::LG));
            row.when(!taken, |row| {
                row.on_click(cx.listener(move |this, _, _, cx| {
                    edit_keyboards(cx, |k| k.add(keyboard.clone()));
                    this.pages.truncate(this.pages.len().saturating_sub(2));
                    cx.notify();
                }))
            })
        })
        .collect();
    vec![components::list(theme, rows)]
}

/// 言語の検索欄。
fn search(s: &Settings, theme: &Theme, cx: &mut Context<Settings>) -> impl IntoElement + use<> {
    let focus = s.adding.focus.get_or_init(|| cx.focus_handle());
    text_field(
        "keyboard-search",
        Some(&design::icons::MAGNIFYING_GLASS),
        &s.adding.query,
        i18n::t(cx, "settings.keyboards.search"),
        focus,
        theme,
        |s| {
            let top = gpui::ScrollStrategy::Top;
            s.adding.scroll.scroll_to_item(0, top);
            &mut s.adding.query
        },
        cx,
    )
}

/// 1 行の入力欄。打った字を `edit` の返す文字列に反映する（打つたびに呼ぶ）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_field(
    id: &'static str,
    glyph: Option<&'static design::Icon>,
    value: &str,
    hint: SharedString,
    focus: &gpui::FocusHandle,
    theme: &Theme,
    edit: fn(&mut Settings) -> &mut String,
    cx: &mut Context<Settings>,
) -> impl IntoElement + use<> {
    let text = field_text(value.to_owned(), hint, Some(focus));
    let focus = focus.clone();
    div()
        .id(id)
        .debug_selector(|| id.into())
        .track_focus(&focus)
        .h(px(components::BUTTON_HEIGHT))
        .flex()
        .items_center()
        .gap(px(spacing::SM))
        .px(px(spacing::LG))
        .rounded(px(radius::FULL))
        .bg(rgba(theme.control))
        .on_click(cx.listener(move |this, _, window, cx| {
            ui::keyboard::focus_input(this.panel, &focus, window, cx)
        }))
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
            let key = &event.keystroke;
            if key.modifiers.control || key.modifiers.platform {
                return;
            }
            match (key.key.as_str(), &key.key_char) {
                ("backspace", _) => {
                    edit(this).pop();
                }
                ("enter" | "tab" | "escape", _) | (_, None) => return,
                (_, Some(text)) => edit(this).push_str(text),
            }
            cx.notify();
        }))
        .children(glyph.map(|g| design::icon(g).size(px(font_size::LG))))
        .child(text)
}

/// 数百行の一覧のカード。見える行だけを組み、カードの中でスクロールする。
pub(crate) fn long_list(
    theme: &Theme,
    scroll: &UniformListScrollHandle,
    count: usize,
    rows: impl Fn(std::ops::Range<usize>, &mut Window, &mut gpui::App) -> Vec<Div> + 'static,
) -> Div {
    let bars = scroll.0.borrow().base_handle.clone();
    div().flex_1().min_h_0().child(
        components::card(theme)
            .relative()
            .size_full()
            .child(
                uniform_list("long-list", count, rows)
                    .track_scroll(scroll)
                    .size_full(),
            )
            .child(
                components::scrollbars(theme, "long-list-bars", &bars).corner_radius(radius::LG),
            ),
    )
}

/// [`long_list`] の `i` 番目（全部で `count` 行）の行。端の行はカードの角丸に合わせ、行の高さを揃えるため、先頭の行にも
/// 見えない区切り線を付ける。
pub(crate) fn list_row(theme: &Theme, i: usize, count: usize, row: Button) -> Div {
    let line = if i == 0 {
        0
    } else {
        theme.neutral_border_subtle
    };
    div().border_t_1().border_color(rgba(line)).child(
        row.when(i == 0, |row| row.rounded_t(px(radius::LG)))
            .when(i + 1 == count, |row| row.rounded_b(px(radius::LG))),
    )
}
