//! キーボードの言語（入力 → キーボード（`settings-keyboard`）から開く `settings-keyboards`）: nyaw の入力欄に出すキーボード。1 項目は言語と
//! キーボードの種類の組で、1 行目に言語、2 行目に種類を出す。行の「…」のメニューで並べ替えと削除をし、変換するキーボードなら変換エンジンの設定を開く。追加は、言語を選ぶ
//! 画面（[`Page::AddKeyboard`]）と、その言語のキーボードを選ぶ画面（[`Page::AddKeyboardForm`]）の順に進む。

use design::components::{self, Button, Variant};
use design::{Theme, font_size, radius, spacing};
use gpui::{
    Context, Div, KeyDownEvent, SharedString, UniformListScrollHandle, Window, div, prelude::*, px,
    rgba, uniform_list,
};
use preferences::LanguageKeyboard;
use ui::keyboard::{
    LanguageEntry, can_convert, edit_keyboards, engine_of, field_text, forget_failed,
    forget_learned, form_name, language_autonym, language_keyboards, language_name,
    languages_by_name, registered_keyboards,
};

use crate::{Page, Settings, confirm::Confirm};

/// 追加の画面の状態。
#[derive(Default)]
pub struct Adding {
    /// 選んだ言語のコード。
    pub language: String,
    /// 言語の検索欄の文字列。
    query: String,
    /// デスクトップの入力メソッド（Linux の fcitx5）に登録されている項目。推奨言語に並べる。
    pub registered: Vec<kernel::subsystems::ime::Registered>,
    /// 画面を開いた回数。読み終えた `registered` を、読み始めたときの画面にだけ入れる。
    load: u64,
    focus: std::cell::OnceCell<gpui::FocusHandle>,
    pub(crate) scroll: UniformListScrollHandle,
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
    let keyboards = ui::keyboard::keyboards(cx);
    let count = keyboards.list().len();
    let mut rows = Vec::new();
    for (i, keyboard) in keyboards.list().iter().enumerate() {
        rows.push(row(s, theme, (i, count), keyboard, window, cx));
    }
    let moved = cx.listener(|this: &mut Settings, &(from, to): &(usize, usize), _, cx| {
        edit_keyboards(cx, |k| k.move_to(from, to));
        this.keyboard_menu = None;
        cx.notify();
    });
    // 掴んでいる間に、行のメニューなどで並びが替わったら、掴みを取り消す（離すときにも確かめる）。
    let order = |cx: &mut gpui::App| {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        BuildHasherDefault::<DefaultHasher>::default().hash_one(ui::keyboard::keyboards(cx).list())
    };
    let rows = components::reorder_list(theme, window, cx, "keyboard-list", rows, order, moved);
    let add = components::list_item(
        theme,
        "keyboard-add",
        &design::icons::PLUS,
        i18n::t(cx, "settings.keyboards.add"),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        let load = this.adding.load.wrapping_add(1);
        this.adding = Adding {
            load,
            ..Adding::default()
        };
        this.push(Page::AddKeyboard);
        // 登録の一覧は設定のファイルを読むので、画面を先に開き、読み終えてから推奨言語に加える。
        let read = cx
            .background_executor()
            .spawn(async { kernel::subsystems::ime::registered() });
        cx.spawn(async move |this, cx| {
            let registered = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.adding.load == load {
                    this.adding.registered = registered;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }));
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
        components::card(theme).child(rows),
        components::list(theme, [add]),
    ];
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
            |k, i| k.move_to(i, i - 1),
        )
    });
    let down = (i + 1 < count).then(|| {
        item(
            "down",
            &design::icons::ARROW_DOWN,
            i18n::t(cx, "settings.keyboards.move_down"),
            |k, i| k.move_to(i, i + 1),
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
    // 変換するキーボードは、そのエンジンの設定（好みの項目、ユーザー辞書、学習内容）を開ける。
    let engine = engine_of(keyboard, cx).map(|engine| {
        let id = format!("keyboard-engine-{i}");
        let label = i18n::t(cx, "settings.keyboards.engine");
        components::menu_item(theme, id, &design::icons::TRANSLATE, label).on_click(cx.listener(
            move |this: &mut Settings, _, _, cx| {
                this.keyboard_menu = None;
                this.open_engine(engine.clone(), cx);
            },
        ))
    });
    let items: Vec<_> = [engine, up, down, remove].into_iter().flatten().collect();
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
        // 右端のボタンの周りの余白を、上下と右で揃える。つまみがあれば、左の余白はつまみが持つ。
        .when(count == 1, |row| row.pl(px(spacing::LG)))
        .pr(px(spacing::SM))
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

/// 言語を選ぶ画面: 検索欄、推奨言語（表示言語と、デスクトップの入力メソッドに登録されているキーボード）、すべての言語の一覧。推奨言語は、検索していないときだけ出す。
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
        &s.hero(Some(crate::Page::AddKeyboard)),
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
    let mut page = vec![div().child(search(s, theme, cx))];
    let registered = registered_keyboards(&s.adding.registered, cx);
    if s.adding.query.trim().is_empty() && !(recommended.is_empty() && registered.is_empty()) {
        let added = ui::keyboard::keyboards(cx);
        let languages = recommended.into_iter().map(|(language, name)| {
            language_row(theme, "recommended", language, name, cx).rounded(px(radius::LG))
        });
        let mut rows: Vec<_> = languages.collect();
        for (i, keyboard) in registered.into_iter().enumerate() {
            let taken = added.list().contains(&keyboard);
            rows.push(registered_row(theme, i, keyboard, taken, cx));
        }
        let title = label(theme, i18n::t(cx, "settings.keyboards.recommended"));
        page.push(
            div()
                .flex()
                .flex_col()
                .gap(px(spacing::SM))
                .child(title)
                .child(components::list(theme, rows)),
        );
    }
    let title = label(theme, i18n::t(cx, "settings.keyboards.all_languages"));
    // 推奨言語が多くてパネルの高さを使い切っても、すべての言語の一覧に見出しと数行を残す（外側のスクロールで届く）。
    page.push(
        div()
            .flex_1()
            .min_h(px(components::BUTTON_HEIGHT * 4.))
            .flex()
            .flex_col()
            .gap(px(spacing::SM))
            .child(title)
            .child(list),
    );
    page
}

/// デスクトップの入力メソッドに登録されている、`i` 番目のキーボード `keyboard` の行。言語の名前の右に、配列とエンジンの名前を薄く
/// 出す。選ぶと、そのまま一覧に足して一覧の画面へ戻る。足してあるもの（`taken`）は選べず、チェックを付ける。
fn registered_row(
    theme: &Theme,
    i: usize,
    keyboard: LanguageKeyboard,
    taken: bool,
    cx: &mut Context<Settings>,
) -> Button {
    let form = div()
        .flex_shrink_0()
        .max_w(gpui::relative(0.6))
        .truncate()
        .text_color(rgba(theme.neutral_text_low))
        .child(form_name(&keyboard, cx));
    let name = language_name(&keyboard.language, cx);
    let id = format!("registered-{i}");
    let check = taken.then(|| design::icon(&design::icons::CHECK).size(px(font_size::MD)));
    components::menu_item(theme, id, &design::icons::KEYBOARD, name)
        .rounded(px(radius::LG))
        .child(form)
        .children(check)
        .when(!taken, |row| {
            row.on_click(cx.listener(move |this, _, _, cx| {
                edit_keyboards(cx, |k| k.add(keyboard.clone()));
                this.pages.pop();
                cx.notify();
            }))
        })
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

/// 一覧の見出し。
fn label(theme: &Theme, text: SharedString) -> Div {
    div()
        .px(px(spacing::LG))
        .text_size(px(font_size::SM))
        .text_color(rgba(theme.neutral_text_low))
        .child(text)
}

/// 選んだ言語のキーボードを選ぶ画面。選ぶと一覧に足して、一覧の画面へ戻る。足してあるものは選べない。IME（変換エンジン）のある
/// 言語では、IME ありとなしを見出しを付けて分ける。
pub(crate) fn forms_page(s: &Settings, theme: &Theme, cx: &mut Context<Settings>) -> Vec<Div> {
    let added = ui::keyboard::keyboards(cx);
    let (mut converts, mut plain) = (Vec::new(), Vec::new());
    for (i, keyboard) in language_keyboards(&s.adding.language, cx)
        .into_iter()
        .enumerate()
    {
        let rows = match keyboard.engine {
            Some(_) => &mut converts,
            None => &mut plain,
        };
        rows.push({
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
        });
    }
    if converts.is_empty() {
        return vec![components::list(theme, plain)];
    }
    let sections = [
        ("settings.keyboards.with_ime", converts),
        ("settings.keyboards.without_ime", plain),
    ];
    let sections = sections.into_iter().filter(|(_, rows)| !rows.is_empty());
    let sections = sections.map(|(title, rows)| {
        div()
            .debug_selector(move || title.into())
            .flex()
            .flex_col()
            .gap(px(spacing::SM))
            .child(label(theme, i18n::t(cx, title)))
            .child(components::list(theme, rows))
    });
    sections.collect()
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

/// 数百行の一覧のカード。見える行だけを組み、カードの中でスクロールする。`hero` は載せる画面の大きな見出し。
pub(crate) fn long_list(
    theme: &Theme,
    scroll: &UniformListScrollHandle,
    hero: &crate::hero::Hero,
    count: usize,
    rows: impl Fn(std::ops::Range<usize>, &mut Window, &mut gpui::App) -> Vec<Div> + 'static,
) -> Div {
    let bars = scroll.0.borrow().base_handle.clone();
    div().flex_1().min_h_0().child(
        components::card(theme)
            .debug_selector(|| "long-list-card".into())
            .relative()
            .size_full()
            .child(
                uniform_list("long-list", count, rows)
                    .track_scroll(scroll)
                    .size_full(),
            )
            .child(hero.receiver(&bars, true))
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
