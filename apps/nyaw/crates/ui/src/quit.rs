//! アプリ終了確認ダイアログ（[`QuitDialog`]）。ダッシュボードのメニュー、セットアップの初期画面、アップデートから起動する。
//!
//! nyaw の中のコンポジターで他のアプリが動いていれば（`desktop::embedded_apps`。Linux だけ）、それらを一覧にして、一緒に
//! 終了するかを確認する。了承されたら1つずつ閉じるよう要求する。閉じないアプリが残ったら、ボタンを強制終了に替える。
//! 「強制終了」は1回押すと実行する（失う内容は説明に出す）。閉じない理由（未保存の内容など）は nyaw からは分からないので、表示しない。

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::{Duration, Instant},
};

use design::{Theme, components, components::Variant, font_size, icons, radius, spacing};
use gpui::{
    App, Context, Render, RenderImage, ScrollHandle, Window, div, img, prelude::*, px, rgba,
};
use kernel::desktop::EmbeddedApp;
use kernel::{PanelCommand, PanelId, Vec2};

use crate::{PanelControl, PanelSpec};

/// 閉じるよう要求してから、閉じないアプリとみなすまでの時間。
const CLOSE_WAIT: Duration = Duration::from_secs(5);
/// 閉じるよう要求した後にダイアログが出ても、この間は閉じるのを待つ（すぐ消えるダイアログがある）。
const DIALOG_WAIT: Duration = Duration::from_secs(1);
/// 強制終了で SIGTERM を送ってから SIGKILL を送るまでの時間。SIGKILL の後も同じだけ待つ。
const KILL_WAIT: Duration = Duration::from_secs(3);
/// アプリの一覧を調べ直す間隔。
const TICK: Duration = Duration::from_millis(100);
/// 一覧のうち、スクロールせずに見える行の数。
const ROWS: usize = 4;
/// 一覧の1行の高さ（px。文字の倍率が1のとき）。
const ROW_HEIGHT: f32 = 56.0;
/// 一覧の「開く」ボタンの高さ（px。ダイアログの下のボタンより小さくする）。
const OPEN_HEIGHT: f32 = 32.0;

/// [`ShowEmbeddedApp`] の処理。
pub type ShowApp = std::rc::Rc<dyn Fn(String, &mut App)>;

/// 終了ダイアログの一覧の「開く」で、nyaw の中のアプリ（識別子は [`EmbeddedApp::id`]）のウィンドウを独立したパネルで
/// 開く処理（ダッシュボードが登録する）。ユーザーはそのパネルで保存したり閉じたりする。
pub struct ShowEmbeddedApp(pub ShowApp);

impl gpui::Global for ShowEmbeddedApp {}

/// 終了の手順で次にすること。
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Close(String),
    Terminate(String),
    Kill(String),
    Wait,
    /// 要求できるアプリは残っていない。
    Done,
}

/// 閉じるよう要求して、結果を待っているアプリ。
#[derive(Debug)]
struct Current {
    id: String,
    since: Instant,
    /// 要求した時点のダイアログの数。
    dialogs: usize,
    killed: bool,
}

/// アプリを1つずつ終了させる手順。画面と OS から切り離して、状態の変化だけを持つ。
#[derive(Debug, Default)]
struct Sequence {
    /// 閉じるよう要求しても閉じなかったアプリ。
    refused: BTreeSet<String>,
    /// ユーザーが強制終了を了承したアプリ。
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
/// ダイアログ）。`then` は、ユーザーが了承し、nyaw の中のアプリがすべて終了した後に呼ぶ（終了なら [`quit_app`]）。
pub fn quit_dialog(
    window: &Window,
    cx: &App,
    then: fn(&mut App),
    open: impl FnOnce(QuitDialogBuild) -> PanelSpec,
) -> PanelSpec {
    let apps = crate::apps::running(cx);
    let width = components::DIALOG_WIDTH;
    let body = if apps.is_empty() {
        "quit.body"
    } else {
        "quit.apps_body"
    };
    // 開いた後は、表示する説明と一覧に合わせて大きさを変える（[`QuitDialog::render`]）。
    let height = height(window, cx, body, apps.len());
    open(Box::new(move |panel, _, cx: &mut Context<QuitDialog>| {
        cx.spawn(async move |dialog, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let ticked = dialog.update(cx, |dialog, cx| {
                    dialog.advance(crate::apps::running(cx), Instant::now(), cx)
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

/// 説明 `body` と `apps` 件の一覧を出すダイアログの高さ（px）。
fn height(window: &Window, cx: &App, body: &str, apps: usize) -> u32 {
    components::dialog_height(window, &i18n::t(cx, "quit.title"), &i18n::t(cx, body))
        + list_height(apps.min(ROWS)).map_or(0, |h| (h + spacing::XL).ceil() as u32)
}

/// `apps` 件の一覧の高さ（無ければ一覧を出さない。[`ROWS`] 件を超える分はスクロールする）。
fn list_height(apps: usize) -> Option<f32> {
    (apps > 0).then(|| apps.min(ROWS) as f32 * ROW_HEIGHT * gpui::text_scale())
}

/// アプリ終了確認ダイアログ。`quit-confirm` で終了し、`quit-cancel` ならダイアログのみ閉じる。閉じないアプリがあると
/// `quit-confirm` の代わりに `quit-force`を出す。
pub struct QuitDialog {
    panel: PanelId,
    then: fn(&mut App),
    apps: Vec<EmbeddedApp>,
    /// アプリのアイコンの画像（一覧に出たときに1回だけ変換する）。
    icons: HashMap<String, Option<Arc<RenderImage>>>,
    /// パネルに要求した高さ（px。まだ要求していなければ `None`）。
    height: Option<u32>,
    sequence: Sequence,
    phase: Phase,
    scroll: ScrollHandle,
}

impl QuitDialog {
    fn new(panel: PanelId, then: fn(&mut App), apps: Vec<EmbeddedApp>) -> Self {
        let mut dialog = Self {
            panel,
            then,
            height: None,
            apps: Vec::new(),
            icons: HashMap::new(),
            sequence: Sequence::default(),
            phase: Phase::Ask,
            scroll: ScrollHandle::new(),
        };
        dialog.show(apps);
        dialog
    }

    fn show(&mut self, apps: Vec<EmbeddedApp>) {
        for app in &apps {
            if !self.icons.contains_key(&app.id) {
                let icon = app.icon.as_ref().and_then(|icon| {
                    crate::render_image(icon.width, icon.height, icon.rgba.to_vec())
                });
                self.icons.insert(app.id.clone(), icon);
            }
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
                Step::Close(id) => crate::apps::close(&id, cx),
                Step::Terminate(id) => crate::apps::terminate(&id, false, cx),
                Step::Kill(id) => crate::apps::terminate(&id, true, cx),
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
                let apps = &self.apps;
                self.sequence
                    .refused
                    .retain(|id| apps.iter().any(|a| a.id == *id));
                // ユーザーがアプリの画面で保存して閉じたら、普通の確認に戻る。
                if self.sequence.refused.is_empty() {
                    (self.sequence, self.phase) = (Sequence::default(), Phase::Ask);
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
        self.sequence.forced = self.sequence.refused.clone();
        self.phase = Phase::Closing;
        crate::notify(self.panel, cx);
    }

    /// アプリの一覧。閉じるのを待っているアプリには、名前の下にそのことを表示する。
    fn list(&self, theme: &Theme, height: f32, cx: &App) -> impl IntoElement {
        let rows = self.apps.iter().map(|app| {
            let closing = self.current() == Some(app.id.as_str());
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
                        .children(closing.then(|| {
                            let selector = format!("quit-closing-{}", app.id);
                            div()
                                .debug_selector(move || selector)
                                .truncate()
                                .text_size(px(font_size::SM))
                                .text_color(rgba(theme.neutral_text_low))
                                .child(i18n::t(cx, "quit.closing"))
                        })),
                )
                .child({
                    let id = app.id.clone();
                    components::button(
                        theme,
                        format!("quit-open-{}", app.id),
                        i18n::t(cx, "quit.open"),
                        Variant::Default,
                    )
                    .h(px(OPEN_HEIGHT * gpui::text_scale()))
                    .px(px(spacing::MD))
                    .flex_none()
                    .text_size(px(font_size::SM))
                    .on_click(move |_, _, cx| {
                        let show = cx.try_global::<ShowEmbeddedApp>().map(|s| s.0.clone());
                        if let Some(show) = show {
                            show(id.clone(), cx);
                        }
                    })
                })
        });
        let bars = components::scrollbars(theme, "quit-apps-bars", &self.scroll);
        // 続きがあることが分かるよう、はみ出すときはスクロールバーを出したままにする。
        let bars = if self.apps.len() > ROWS {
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let panel = self.panel;
        let body = match self.phase {
            _ if self.apps.is_empty() => "quit.body",
            Phase::Ask => "quit.apps_body",
            Phase::Closing | Phase::Done => "quit.closing_body",
            Phase::Refused => "quit.refused_body",
        };
        // 説明と一覧の増減に合わせて、パネルの高さを変える（下のボタンが常に下端に来る）。
        let height = height(window, cx, body, self.apps.len());
        if self.height != Some(height) {
            self.height = Some(height);
            crate::command(
                panel,
                PanelCommand::Resize(components::DIALOG_WIDTH, height),
                cx,
            );
        }
        let cancel = components::button(
            &theme,
            "quit-cancel",
            i18n::t(cx, "common.cancel"),
            Variant::Default,
        )
        .secondary(&theme)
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
                i18n::t(cx, "quit.force"),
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
        match list_height(self.apps.len().min(ROWS)) {
            Some(height) => dialog.content(self.list(&theme, height, cx)),
            None => dialog,
        }
    }
}

#[cfg(test)]
mod tests;
