//! アプリ終了確認ダイアログ（[`QuitDialog`]）。ダッシュボードのメニュー、セットアップの初期画面、アップデートから起動する。
//!
//! nyaw の中のコンポジタで他のアプリが動いていれば（`desktop::embedded_apps`。Linux だけ）、それらを一覧にして、一緒に
//! 終了するかを確認する。了承されたら 1 つずつ閉じるよう頼む。閉じないアプリには「未保存の変更があります」と表示し、
//! ボタンを強制終了に替える。強制終了は 2 回押して初めて実行する。

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::{Duration, Instant},
};

use design::{Theme, components, components::Variant, font_size, icons, radius, spacing};
use gpui::{
    App, Context, Render, RenderImage, ScrollHandle, Window, div, img, prelude::*, px, rgba,
};
use kernel::desktop::{self, EmbeddedApp};
use kernel::{PanelCommand, PanelId, Vec2};

use crate::{PanelControl, PanelSpec};

/// 閉じるよう頼んでから、閉じないアプリとみなすまでの時間。
const CLOSE_WAIT: Duration = Duration::from_secs(5);
/// 閉じるよう頼んだ後にダイアログが出ても、この間は閉じるのを待つ（すぐ消えるダイアログがある）。
const DIALOG_WAIT: Duration = Duration::from_secs(1);
/// 強制終了で SIGTERM を送ってから SIGKILL を送るまでの時間。SIGKILL の後も同じだけ待つ。
const KILL_WAIT: Duration = Duration::from_secs(3);
/// アプリの一覧を調べ直す間隔。
const TICK: Duration = Duration::from_millis(100);
/// 一覧のうち、スクロールせずに見える行の数。
const ROWS: usize = 4;
/// 一覧の 1 行の高さ（px。文字の倍率が 1 のとき）。
const ROW_HEIGHT: f32 = 56.0;

/// 終了の手順で次にすること。
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Close(String),
    Terminate(String),
    Kill(String),
    Wait,
    /// 頼めるアプリは残っていない。
    Done,
}

/// 閉じるよう頼んで、結果を待っているアプリ。
#[derive(Debug)]
struct Current {
    id: String,
    since: Instant,
    /// 頼んだ時点のダイアログの数。
    dialogs: usize,
    killed: bool,
}

/// アプリを 1 つずつ終了させる手順。画面と OS から切り離して、状態の変化だけを持つ。
#[derive(Debug, Default)]
struct Sequence {
    /// 閉じるよう頼んでも閉じなかったアプリ。
    refused: BTreeSet<String>,
    /// 利用者が強制終了を了承したアプリ。
    forced: BTreeSet<String>,
    /// 強制終了もできなかったアプリ。nyaw の終了で表示先を失う。
    gave_up: BTreeSet<String>,
    current: Option<Current>,
}

impl Sequence {
    /// 今の一覧 `apps` を見て、次にすることを返す。
    fn step(&mut self, apps: &[EmbeddedApp], now: Instant) -> Step {
        if let Some(current) = &mut self.current {
            let waited = now.saturating_duration_since(current.since);
            if let Some(app) = apps.iter().find(|a| a.id == current.id) {
                if self.forced.contains(&app.id) {
                    if waited >= KILL_WAIT && !current.killed {
                        current.killed = true;
                        return Step::Kill(app.id.clone());
                    }
                    if waited < KILL_WAIT * 2 {
                        return Step::Wait;
                    }
                    self.gave_up.insert(app.id.clone());
                } else {
                    let asked = app.dialogs > current.dialogs && waited >= DIALOG_WAIT;
                    if !asked && waited < CLOSE_WAIT {
                        return Step::Wait;
                    }
                    self.refused.insert(app.id.clone());
                }
            }
            self.current = None;
        }
        let next = apps.iter().find(|a| {
            !self.gave_up.contains(&a.id)
                && (self.forced.contains(&a.id) || !self.refused.contains(&a.id))
        });
        let Some(app) = next else {
            return Step::Done;
        };
        self.current = Some(Current {
            id: app.id.clone(),
            since: now,
            dialogs: app.dialogs,
            killed: false,
        });
        if self.forced.contains(&app.id) {
            Step::Terminate(app.id.clone())
        } else {
            Step::Close(app.id.clone())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// 終了するかを確認している。
    Ask,
    /// アプリを順に終了させている。
    Closing,
    /// 閉じないアプリが残り、強制終了するかを確認している。
    Refused,
    /// 終了の処理（`then`）を呼んだ。
    Done,
}

/// アプリを終了する（[`quit_dialog`] の `then`）。
pub fn quit_app(cx: &mut App) {
    cx.default_global::<PanelControl>().quit = true;
}

/// [`quit_dialog`] が `open` に渡す、ダイアログのビューを作る処理。
pub type QuitDialogBuild =
    Box<dyn FnOnce(PanelId, &mut Window, &mut Context<QuitDialog>) -> QuitDialog>;

/// アプリ終了確認ダイアログの起動仕様。表示方法（[`PanelSpec::spawn`] / [`PanelSpec::child`] と配置位置）は
/// `open` が指定されたファクトリで決定する。サイズはテキストと一覧に合わせ、ナビゲーションバーは付けない（応答後に閉じる
/// ダイアログ）。`then` は、利用者が了承し、nyaw の中のアプリがすべて終了した後に呼ぶ（終了なら [`quit_app`]）。
pub fn quit_dialog(
    window: &Window,
    cx: &App,
    then: fn(&mut App),
    open: impl FnOnce(QuitDialogBuild) -> PanelSpec,
) -> PanelSpec {
    let apps = desktop::embedded_apps();
    let width = components::DIALOG_WIDTH;
    let bodies: &[&str] = if apps.is_empty() {
        &["quit.body"]
    } else {
        &[
            "quit.apps_body",
            "quit.closing_body",
            "quit.refused_body",
            "quit.force_body",
        ]
    };
    // 手順が進むと説明が変わるので、いちばん長い説明に合わせる。
    let height = bodies
        .iter()
        .map(|&body| {
            components::dialog_height(window, &i18n::t(cx, "quit.title"), &i18n::t(cx, body))
        })
        .max()
        .unwrap_or_default()
        + list_height(apps.len()).map_or(0, |h| (h + spacing::XL).ceil() as u32);
    open(Box::new(move |panel, _, cx: &mut Context<QuitDialog>| {
        cx.spawn(async move |dialog, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let ticked = dialog.update(cx, |dialog, cx| {
                    dialog.advance(desktop::embedded_apps(), Instant::now(), cx)
                });
                if ticked.is_err() {
                    break;
                }
            }
        })
        .detach();
        QuitDialog::new(panel, then, apps)
    }))
    .sized(
        Vec2::new(width as f32 / 1000.0, height as f32 / 1000.0),
        (width, height),
    )
    .without_nav_bar()
}

/// `apps` 件の一覧の高さ（無ければ一覧を出さない。[`ROWS`] 件を超える分はスクロールする）。
fn list_height(apps: usize) -> Option<f32> {
    (apps > 0).then(|| apps.min(ROWS) as f32 * ROW_HEIGHT * gpui::text_scale())
}

/// アプリ終了確認ダイアログ。`quit-confirm` で終了し、`quit-cancel` ならダイアログのみ閉じる。閉じないアプリがあると
/// `quit-confirm` の代わりに `quit-force`（2 回押すと強制終了）を出す。
pub struct QuitDialog {
    panel: PanelId,
    then: fn(&mut App),
    apps: Vec<EmbeddedApp>,
    /// アプリのアイコンの画像（一覧に出たときに 1 回だけ変換する）。
    icons: HashMap<String, Option<Arc<RenderImage>>>,
    /// 一覧に出す行数の上限。パネルの高さは開いた時点の件数で決めているので、それより高くしない。
    rows: usize,
    sequence: Sequence,
    phase: Phase,
    /// 強制終了のボタンを 1 回押した。
    armed: bool,
    scroll: ScrollHandle,
}

impl QuitDialog {
    fn new(panel: PanelId, then: fn(&mut App), apps: Vec<EmbeddedApp>) -> Self {
        let mut dialog = Self {
            panel,
            then,
            rows: apps.len().clamp(1, ROWS),
            apps: Vec::new(),
            icons: HashMap::new(),
            sequence: Sequence::default(),
            phase: Phase::Ask,
            armed: false,
            scroll: ScrollHandle::new(),
        };
        dialog.show(apps);
        dialog
    }

    fn show(&mut self, apps: Vec<EmbeddedApp>) {
        for app in &apps {
            self.icons.entry(app.id.clone()).or_insert_with(|| {
                let icon = app.icon.as_ref()?;
                crate::render_image(icon.width, icon.height, icon.rgba.to_vec())
            });
        }
        self.apps = apps;
    }

    /// 一覧を `apps` に合わせ、手順を進める。
    fn advance(&mut self, apps: Vec<EmbeddedApp>, now: Instant, cx: &mut Context<Self>) {
        let before = (self.phase, self.current().map(str::to_owned));
        let changed = self.apps != apps;
        if changed {
            self.show(apps);
        }
        match self.phase {
            Phase::Closing => match self.sequence.step(&self.apps, now) {
                Step::Close(id) => desktop::close_embedded_app(&id),
                Step::Terminate(id) => desktop::terminate_embedded_app(&id, false),
                Step::Kill(id) => desktop::terminate_embedded_app(&id, true),
                Step::Wait => {}
                Step::Done => {
                    let gave_up = &self.sequence.gave_up;
                    if self.apps.iter().all(|a| gave_up.contains(&a.id)) {
                        self.finish(cx);
                    } else {
                        self.phase = Phase::Refused;
                    }
                }
            },
            Phase::Refused => {
                // 一覧が変わったら、了承をもう一度求める。
                self.armed &= !changed;
                let apps = &self.apps;
                self.sequence
                    .refused
                    .retain(|id| apps.iter().any(|a| a.id == *id));
                // 利用者がアプリの画面で保存して閉じたら、普通の確認に戻る。
                if self.sequence.refused.is_empty() {
                    (self.sequence, self.phase, self.armed) =
                        (Sequence::default(), Phase::Ask, false);
                }
            }
            Phase::Ask | Phase::Done => {}
        }
        if changed || before != (self.phase, self.current().map(str::to_owned)) {
            crate::notify(self.panel, cx);
        }
    }

    fn current(&self) -> Option<&str> {
        self.sequence.current.as_ref().map(|c| c.id.as_str())
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Done;
        (self.then)(cx);
        crate::command(self.panel, PanelCommand::Close, cx);
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.apps.is_empty() {
            self.finish(cx);
        } else {
            self.phase = Phase::Closing;
            crate::notify(self.panel, cx);
        }
    }

    fn force(&mut self, cx: &mut Context<Self>) {
        if self.armed {
            self.armed = false;
            self.sequence.forced = self.sequence.refused.clone();
            self.phase = Phase::Closing;
        } else {
            self.armed = true;
        }
        crate::notify(self.panel, cx);
    }

    /// アプリの一覧。閉じないアプリには、名前の下にその理由を表示する。
    fn list(&self, theme: &Theme, height: f32, cx: &App) -> impl IntoElement {
        let rows = self.apps.iter().map(|app| {
            let status = if self.sequence.refused.contains(&app.id) {
                Some(("quit-unsaved", "quit.unsaved", theme.danger_text))
            } else if self.current() == Some(app.id.as_str()) {
                Some(("quit-closing", "quit.closing", theme.neutral_text_low))
            } else {
                None
            };
            let icon = match self.icons.get(&app.id).cloned().flatten() {
                Some(image) => img(image).size(px(font_size::LG)).into_any_element(),
                None => design::icon(&icons::APP_WINDOW)
                    .size(px(font_size::LG))
                    .into_any_element(),
            };
            let row = format!("quit-app-{}", app.id);
            let name = div().truncate().child(app.name.clone());
            div()
                .debug_selector(move || row)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(spacing::MD))
                .h(px(ROW_HEIGHT * gpui::text_scale()))
                .px(px(spacing::LG))
                .child(icon)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(name)
                        .children(status.map(|(selector, key, color)| {
                            let selector = format!("{selector}-{}", app.id);
                            div()
                                .debug_selector(move || selector)
                                .truncate()
                                .text_size(px(font_size::SM))
                                .text_color(rgba(color))
                                .child(i18n::t(cx, key))
                        })),
                )
        });
        let bars = components::scrollbars(theme, "quit-apps-bars", &self.scroll);
        // 続きがあることが分かるよう、はみ出すときはスクロールバーを出したままにする。
        let bars = if self.apps.len() > self.rows {
            bars.always_visible()
        } else {
            bars
        };
        div()
            .relative()
            .h(px(height))
            .child(
                div()
                    .id("quit-apps")
                    .size_full()
                    .flex()
                    .flex_col()
                    .rounded(px(radius::LG))
                    // 一覧の地はダイアログと同じ色なので、薄い線で範囲を示す。
                    .border_1()
                    .border_color(rgba(theme.neutral_border_subtle))
                    .text_color(rgba(theme.neutral_text))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .child(bars)
    }
}

impl Render for QuitDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let panel = self.panel;
        let body = match self.phase {
            _ if self.apps.is_empty() => "quit.body",
            Phase::Ask => "quit.apps_body",
            Phase::Closing | Phase::Done => "quit.closing_body",
            Phase::Refused if self.armed => "quit.force_body",
            Phase::Refused => "quit.refused_body",
        };
        let cancel = components::button(
            &theme,
            "quit-cancel",
            i18n::t(cx, "common.cancel"),
            Variant::Default,
        )
        .on_click(move |_, _, cx| crate::command(panel, PanelCommand::Close, cx));
        let confirm = match self.phase {
            Phase::Ask => components::button(
                &theme,
                "quit-confirm",
                i18n::t(cx, "quit.confirm"),
                Variant::Danger,
            )
            .on_click(cx.listener(|dialog, _, _, cx| dialog.confirm(cx))),
            Phase::Closing | Phase::Done => components::button(
                &theme,
                "quit-busy",
                i18n::t(cx, "quit.closing"),
                Variant::Default,
            )
            .disabled(),
            Phase::Refused => components::button(
                &theme,
                "quit-force",
                i18n::t(
                    cx,
                    if self.armed {
                        "quit.force_confirm"
                    } else {
                        "quit.force"
                    },
                ),
                Variant::Danger,
            )
            .on_click(cx.listener(|dialog, _, _, cx| dialog.force(cx))),
        };
        let dialog = components::dialog(
            &theme,
            "quit-dialog",
            &icons::POWER,
            i18n::t(cx, "quit.title"),
            i18n::t(cx, body),
            [cancel, confirm],
        )
        // 電源アイコンは塗りでは形が潰れて判別しにくいため、線描画にする。
        .weight(design::Weight::Regular);
        match list_height(self.apps.len().min(self.rows)) {
            Some(height) => dialog.content(self.list(&theme, height, cx)),
            None => dialog,
        }
    }
}

#[cfg(test)]
mod tests;
