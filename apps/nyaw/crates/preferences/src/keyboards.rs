//! nyaw のキーボードの一覧（`keyboard.list` と `keyboard.selected`）。nyaw の入力欄に出すキーボードが使う。デスクトップへ打つ
//! OS キーボードは OS の配列に従い、この一覧を使わない。

use gpui::App;
use kernel::config;
use serde::{Deserialize, Serialize};

use crate::{State, Write};

/// 一覧の 1 項目。言語とキーボードの種類、変換エンジンの組。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LanguageKeyboard {
    /// 言語のコード（`ja`、`en`、`zh-Hans`）。
    pub language: String,
    /// 文字を変換するエンジンの ID（`subsystems::ime::Engine::id`。OS ごとに異なる）。変換しないキーボードでは `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(flatten)]
    pub form: KeyboardForm,
}

/// キーボードの種類（`form`）。種類ごとに、キーを決めるのに要るものを持つ。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "form", rename_all = "snake_case")]
pub enum KeyboardForm {
    /// XKB の配列の、物理キーボードと同じ並び。
    Xkb {
        layout: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        variant: String,
    },
    /// 電話の 12 キー。キーに並ぶ字は、言語と変換エンジンで決まる。
    TwelveKey {
        /// 同じキーを続けて押しても、次の字に替えない（フリックで選ぶ）。
        #[serde(default)]
        flick: bool,
    },
}

/// キーボードの一覧と、選んでいる項目。
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Keyboards {
    list: Vec<LanguageKeyboard>,
    selected: usize,
    /// 読み取れない項目（新しい版で足した種類など）。使わずに、書き戻すときに残す。
    pub(crate) unknown: Vec<toml::Value>,
}

impl Keyboards {
    /// 末尾に `list` を足した一覧。同じ項目は 1 つにする。
    pub fn with(mut self, list: impl IntoIterator<Item = LanguageKeyboard>) -> Self {
        for keyboard in list {
            self.add(keyboard);
        }
        self
    }

    pub(crate) fn read(entries: Vec<toml::Value>, selected: usize) -> Self {
        let mut keyboards = Self::default();
        // `selected` はファイルの一覧での位置。使わない項目と重複を除いた一覧での位置に直す。
        let mut current = selected;
        for (i, entry) in entries.into_iter().enumerate() {
            match entry.clone().try_into::<LanguageKeyboard>() {
                Ok(keyboard) => {
                    keyboards.add(keyboard.clone());
                    if i == selected {
                        let at = keyboards.list.iter().position(|k| *k == keyboard);
                        current = at.unwrap_or_default();
                    }
                }
                Err(e) => {
                    logger::warn!("unknown keyboard in settings, kept but unused", error = e);
                    keyboards.unknown.push(entry);
                }
            }
        }
        keyboards.select(current);
        keyboards
    }

    /// 設定ファイルに書き込む内容。
    pub(crate) fn writes(&self) -> Vec<Write> {
        let known = self.list.iter().map(config::value);
        let list = known.chain(self.unknown.iter().cloned()).collect();
        vec![
            ("keyboard", "list", toml::Value::Array(list)),
            ("keyboard", "selected", config::value(self.selected)),
        ]
    }

    pub fn list(&self) -> &[LanguageKeyboard] {
        &self.list
    }

    /// 選んでいる項目の、一覧の中の位置。
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// 選んでいる項目。一覧を決めていなければ `None`。
    pub fn current(&self) -> Option<&LanguageKeyboard> {
        self.list.get(self.selected)
    }

    /// 末尾に足す。同じ項目があれば何もしない。
    pub fn add(&mut self, keyboard: LanguageKeyboard) {
        if !self.list.contains(&keyboard) {
            self.list.push(keyboard);
        }
    }

    /// `i` 番目を選ぶ。範囲の外なら最後の項目を選ぶ。
    pub fn select(&mut self, i: usize) {
        self.selected = i.min(self.list.len().saturating_sub(1));
    }

    /// `i` 番目を外す。最後の 1 つは外さない（キーボードの無い状態を作らない）。選んでいる項目は変えず、選んでいるものを外したら
    /// その次を選ぶ。
    pub fn remove(&mut self, i: usize) {
        if self.list.len() > 1 && i < self.list.len() {
            self.list.remove(i);
            self.select(self.selected - usize::from(i < self.selected));
        }
    }

    /// `from` 番目を `to` 番目へ移し、間の項目を詰める。選んでいる項目は変えない。
    pub fn move_to(&mut self, from: usize, to: usize) {
        if from.max(to) < self.list.len() {
            let moved = self.list.remove(from);
            self.list.insert(to, moved);
            self.selected = match self.selected {
                s if s == from => to,
                s if from < s && s <= to => s - 1,
                s if to <= s && s < from => s + 1,
                s => s,
            };
        }
    }
}

/// キーボードの一覧。まだ決めていなければ空。
pub fn keyboards(cx: &App) -> Keyboards {
    cx.try_global::<State>()
        .map(|s| s.keyboards.clone())
        .unwrap_or_default()
}

/// キーボードの一覧を変える。すぐに反映し、フレームループが次の [`crate::sync`] で保存する。
pub fn edit_keyboards(cx: &mut App, edit: impl FnOnce(&mut Keyboards)) {
    let state = cx.default_global::<State>();
    let before = state.keyboards.clone();
    edit(&mut state.keyboards);
    state.keyboards_changed |= state.keyboards != before;
}
