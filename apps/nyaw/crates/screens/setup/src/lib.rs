//! Layer 5画面: セットアップウィザード。初回起動およびデバッグからの再実行時に、必要な設定を順に決定する。
//! 外観と遷移は `design::components` のウィザード（`wizard_*` + `navigation`）。パネルの背景は設定画面のコンテンツ側と同じ背景色で、
//! アクセシビリティ・外観・文字盤・スタイルは設定画面と同一のコンポーネント（`ui::prefs`）をそのまま配置する。選択内容は即座に全体設定へ反映する。
//! 最初の画面はウェブサイトのランディングページを再現し、ブランド化されたテーマ（[`design::Theme::branded`]）で、
//! ロゴと背景の丸のイントロ（[`Intro`]）を出す。

mod bubbles;
mod intro;
mod wipe;

use std::{cell::Cell, rc::Rc};

use design::animation::{Motion as Ease, Transition};
use design::components::{self, Reveal, Variant, WIZARD_CONTENT, WIZARD_MARGIN, Wizard};
use design::{Icon, Theme, drive, icons, spacing};
use gpui::{
    App, ClickEvent, Context, Div, Entity, IntoElement, MouseDownEvent, Render, SharedString,
    Window, canvas, div, linear_color_stop, linear_gradient, prelude::*, px, rgba,
};
use guide::{Control, Controller, Model};
use kernel::vr::{Pose, Quat, Vec2, Vec3};
use kernel::{DominantHand, Hand, LazyFollow, PanelCommand, PanelId, Setting, Settings};
use preferences::Preference;
use ui::{PanelControl, PanelSpec};

use intro::{Intro, Stage};

/// パネルサイズ（1px = 1mm）。オーバーレイの既定と同じ4:3で、最も高さのある文字盤ステップ（見出し・設定画面と同一の
/// コンポーネント・フッター）が収まるよう、既定（0.8m × 0.6m）より拡大する。
const SIZE: Vec2 = Vec2::new(1.152, 0.864);
const PX: (u32, u32) = (1152, 864);
/// 一枚目のロゴの高さ。サイトのイントロのロゴ（幅 34rem = 544px、縦横比 352.49:150.19）と同じ大きさ。
const LOGO_HEIGHT: f32 = 544.0 * 150.19 / 352.49;
/// イントロの後でほかの要素が現れるときに動く距離（サイトのページのフェードインと同じ）。メッセージは下から上へ、下の帯は上から下へ動く。
const REVEAL_RISE: f32 = 40.0;
/// 選択肢（[`components::choice`]）の図にするアイコンのサイズ。
const CHOICE_ICON: f32 = 48.0;
/// 利き手のアイコンを手のひらの画像にする、手のひらと HMD の方向のなす角の cos（約45°以内）。手の甲の画像へは [`PALM_OUT`]
/// （60°）を超えてから戻す。コントローラーを自然に構えると手のひらは横を向くので、その構えでは手の甲の画像になり、境目でもちらつかない。
const PALM_IN: f32 = 0.7;
const PALM_OUT: f32 = 0.5;
/// 頭部から水平にこの距離（m）を保って追従する。パネルが大きいため、近すぎると視界が覆われ、UI スケール（面サイズ最大
/// 1.5倍）を適用すると視野から逸脱する。1.5m なら等倍で横幅が視野の42°、1.5倍で60° 程度。
const FOLLOW_DISTANCE: f32 = 1.5;
/// 正面（頭部から [`FOLLOW_DISTANCE`] 先）。
const IN_FRONT: Pose = Pose::new(Vec3::new(0.0, 0.0, -FOLLOW_DISTANCE), Quat::IDENTITY);
/// 完了画面で、下に寄って映すコントローラーの枠の高さ（画面の高さに対する割合）と、その上端で背景へフェードする高さ（枠に対する割合）。
/// 文字が大きく見出しが下へ伸びても、フェードした部分に重なるだけで読める。
const ZOOM_H: f32 = 0.68;
const ZOOM_FADE: f32 = 0.3;
/// 完了画面の見出しを置く上の帯（画面の高さに対する割合）。
const DONE_HEAD_H: f32 = 0.34;
/// 開発ビルドだけ、完了画面の右上にコントローラーを切り替えるドロップダウンを出す（機種ごとの映り方を確認する）。
const CONTROLLER_PICKER: bool = cfg!(debug_assertions);

/// ステップ。[`STEPS`] の順に遷移する。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// ウェルカム画面（言語もここで変更可能）。
    Welcome,
    /// 利き手。
    Hand,
    /// アクセシビリティ（文字サイズ・UI スケール・太字）。視認性を先に決定してから外観を選択する。
    Accessibility,
    /// 外観（テーマとパーソナルカラー）。
    Appearance,
    /// wrist の文字盤。
    Wrist,
    /// ダッシュボードのスタイル（正面にバーを出すか、手首の周りにボタンを出すか）。
    Style,
    /// SteamVR との自動起動設定。OpenVR の場合のみ表示する（[`shown`]）。
    AutoLaunch,
    /// 完了。
    Done,
}

pub const STEPS: [Step; 8] = [
    Step::Welcome,
    Step::Hand,
    Step::Accessibility,
    Step::Appearance,
    Step::Wrist,
    Step::Style,
    Step::AutoLaunch,
    Step::Done,
];

/// 現在のランタイムでステップ `step` を表示するか。自動起動を切り替え可能なのは OpenVR のみ（他は `auto_launch` が `None`）。
pub fn shown(step: Step, now: &Settings) -> bool {
    step != Step::AutoLaunch || now.auto_launch.is_some()
}

/// 頭部の向き（水平のみ）と歩行に追従する設定。本番の起動仕様とテストで共通使用する。
pub fn follow() -> LazyFollow {
    LazyFollow::new(FOLLOW_DISTANCE)
}

/// 初回起動で正面に表示するウィザードの起動仕様。
pub fn spec() -> PanelSpec {
    // 親パネルのないルートパネルのため、頭部の正面に表示する。
    PanelSpec::root(IN_FRONT, |id, _, cx| SetupWizard::build(id, cx))
        .in_view(IN_FRONT)
        .sized(SIZE, PX)
        // 閉じ不可（ロックダウン中は閉じる要求も無視される）のため、ナビゲーションバーを付与しない。
        .without_nav_bar()
        .lockdown()
        .lazy_follow(follow())
}

/// デバッグからの強制再実行: パネル `from` の隣に開く。
pub fn spawn_spec(from: PanelId) -> PanelSpec {
    PanelSpec::spawn(from, |id, _, cx| SetupWizard::build(id, cx))
        .sized(SIZE, PX)
        .without_nav_bar()
        .lockdown()
        .lazy_follow(follow())
}

pub struct SetupWizard {
    panel: PanelId,
    pub wizard: Wizard,
    /// 最初の画面の言語ドロップダウンを展開中。
    pub language_open: bool,
    /// 文字盤の部品（`ui::prefs`）の状態。
    pub watch: ui::prefs::WatchFaces,
    /// 完了画面に映すコントローラー（開発ビルドのドロップダウンで選ぶ）。`None` は左手で使用中の機種。
    pub preview: Option<Model>,
    pub preview_open: bool,
    /// HMD に手のひらを向けている手（左、右）。利き手のアイコンの向きに使う。
    palms: [bool; 2],
    /// 反映したショートカットの二回押しの回数（[`kernel::PanelStatus::double_press`]）。
    presses: u32,
    /// 完了画面でロックダウンを解いている（ダッシュボードを開けるように）。
    unlocked: bool,
    /// 完了画面に入室した時刻（コントローラーが下から現れる動きの起点。`design::drive::now` の時計）。
    pub done_at: Option<std::time::Instant>,
    /// 最初の画面のイントロ。
    intro: Intro,
    /// 画面のテーマの、ブランド化されたテーマの割合（1で全部）。最初の画面から始めるので、はじめから1。
    /// 最初の画面では、これにイントロの進み（[`Stage::brand`]）を掛ける。
    brand: Transition,
    /// ロゴの配置位置の中心から、画面の中央までの下向きの距離（直前の描画で測った値）。
    logo_drop: Rc<Cell<f32>>,
}

impl SetupWizard {
    pub fn new(panel: PanelId) -> Self {
        Self {
            panel,
            wizard: Wizard::new(STEPS.len()),
            language_open: false,
            watch: Default::default(),
            preview: None,
            preview_open: false,
            palms: [false; 2],
            presses: 0,
            unlocked: false,
            done_at: None,
            intro: Intro::default(),
            brand: Transition::rest(1.0),
            logo_drop: Default::default(),
        }
    }

    /// パネルとして開くウィザード: ショートカットの二回押し（[`kernel::PanelStatus::double_press`]）を見る。
    pub fn build(panel: PanelId, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<PanelControl>(|v, cx| {
            v.sync(cx);
            v.watch_hands(cx);
        })
        .detach();
        let mut v = Self::new(panel);
        v.presses = presses(panel, cx);
        v
    }

    /// 完了画面ではロックダウンを解き、ショートカットの二回押しでダッシュボードを開けるようにする（開くのは wrist）。
    /// その二回押しで完了する。ほかの画面ではロックダウンを保つ。押した回数が変わるたび・画面を移るたびに呼ぶ。
    fn sync(&mut self, cx: &mut Context<Self>) {
        let n = presses(self.panel, cx);
        let pressed = n != self.presses;
        self.presses = n;
        let done = self.step() == Step::Done;
        if done != self.unlocked {
            self.unlocked = done;
            self.done_at = done.then(design::drive::now);
            ui::command(self.panel, PanelCommand::Lockdown(!done), cx);
        }
        if done && pressed {
            finish(self.panel, cx);
        }
    }

    /// 手のひらと手の甲のどちらを HMD に向けているかを手ごとに見て、変わったら再描画する。
    fn watch_hands(&mut self, cx: &mut Context<Self>) {
        let control = cx.global::<PanelControl>();
        let palms = [Hand::Left, Hand::Right].map(|hand| {
            let controller = control.controllers.iter().find(|c| c.hand == hand);
            controller.is_some_and(|c| {
                palm_shown(
                    self.palms[hand as usize],
                    c.palm_toward(control.hmd.position),
                )
            })
        });
        if palms != self.palms {
            self.palms = palms;
            cx.notify();
        }
    }

    /// 現在のステップ。
    pub fn step(&self) -> Step {
        STEPS[self.wizard.step()]
    }

    /// 次（`forward`）または前方の、表示対象ステップへ移動する。非表示ステップはスキップする（最初と最後は常に表示するため、端では移動しない）。
    pub fn go(&mut self, forward: bool, now: &Settings) {
        let mut w = self.wizard;
        loop {
            let moved = if forward { w.next() } else { w.back() };
            if !moved {
                return;
            }
            if shown(STEPS[w.step()], now) {
                self.wizard = w;
                if self.step() == Step::Welcome {
                    self.intro.replay();
                }
                return;
            }
        }
    }
}

/// 手のひらを HMD に向けている度合い `toward` から、手のひらの画像にするか。`was` は直前の結果。
fn palm_shown(was: bool, toward: f32) -> bool {
    toward > if was { PALM_OUT } else { PALM_IN }
}

/// `hand` のアイコンを左右反転するか。元の画像は親指が左にあり、右手の甲か左手のひらを見たときの形にあたる。
fn flipped(hand: Hand, palm: bool) -> bool {
    (hand == Hand::Left) != palm
}

/// パネル `panel` から見たショートカットの二回押しの回数。
fn presses(panel: PanelId, cx: &App) -> u32 {
    cx.try_global::<PanelControl>()
        .and_then(|c| c.panels.get(&panel))
        .map_or(0, |p| p.status.double_press)
}

/// 左手で使用中のコントローラー（無ければ Quest Touch Plus）。ショートカットは左手のボタン。
fn left_controller(cx: &App) -> Controller {
    cx.try_global::<PanelControl>()
        .and_then(|c| c.controllers.iter().find(|c| c.hand == Hand::Left))
        .and_then(|c| c.controller)
        .unwrap_or(Controller::of(Model::QuestPlus))
}

/// 完了を設定に記録し、ロックダウンを解除してからこのパネルを閉じる（同一パネルのコマンドはキュー順に処理される）。
/// 同じ押下で開くダッシュボードに、チュートリアルを要求する（`ui::tour::start`）。
fn finish(panel: PanelId, cx: &mut App) {
    ui::tour::start(cx);
    preferences::set(Preference::SetupDone(true), cx);
    let control = cx.default_global::<PanelControl>();
    let commands = &mut control.panels.entry(panel).or_default().commands;
    commands.push(PanelCommand::Lockdown(false));
    commands.push(PanelCommand::Close);
}

/// ウィザードの状態を更新して再描画するハンドラーを生成する（コンポーネントの `set` やクリックハンドラーに渡す）。
fn update<T: 'static>(
    wizard: &Entity<SetupWizard>,
    apply: fn(&mut SetupWizard, T),
) -> impl Fn(T, &mut Window, &mut App) + Clone + 'static {
    let wizard = wizard.clone();
    move |value, _, cx| {
        wizard.update(cx, |v, cx| {
            apply(v, value);
            cx.notify();
        })
    }
}

/// 1回の描画の見た目。画面の遷移の間に並ぶ2枚は、同じ値で描画する。
#[derive(Clone, Copy)]
struct Look {
    /// ウィザード全体のテーマ（ブランド化されたテーマと通常のテーマの間）。
    theme: Theme,
    /// 最初の画面のイントロの進み具合。
    stage: Stage,
    /// `theme` か `stage` が、時刻で変わっている途中か。
    changing: bool,
}

/// ステップ `step` の画面1枚。現在の設定（[`PanelControl::settings`]）から選択中の項目を示す。
fn page(
    step: Step,
    look: Look,
    wizard: &Entity<SetupWizard>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let Look { theme, stage, .. } = look;
    let now = ui::settings(cx);
    let (panel, language_open, watch, preview, preview_open, palms, done_at) = {
        let v = wizard.read(cx);
        (
            v.panel,
            v.language_open,
            v.watch,
            v.preview,
            v.preview_open,
            v.palms,
            v.done_at,
        )
    };
    let go = |forward: bool| {
        let wizard = wizard.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let now = ui::settings(cx);
            wizard.update(cx, |v, cx| {
                v.go(forward, &now);
                v.sync(cx);
                cx.notify();
            })
        }
    };
    // 2枚目以降の画面: アイコン・見出し・説明・選択肢・「戻る」「次へ」。
    let choose = |glyph: &'static Icon, title: &str, description: &str, body: Div, cx: &App| {
        components::wizard_step(
            &theme,
            "setup",
            components::wizard_icon(&theme, glyph),
            i18n::t(cx, title),
            i18n::t(cx, description),
            body,
            Some(
                components::wizard_back(&theme, "setup-back", i18n::t(cx, "setup.back"))
                    .on_click(go(false)),
            ),
            components::wizard_next(&theme, "setup-next", i18n::t(cx, "setup.next"))
                .on_click(go(true)),
        )
    };
    match step {
        Step::Welcome => {
            // 言語は左下のドロップダウン（上方向に展開）で変更する。名前はその言語自体で表示する。
            let open = update(wizard, |v: &mut SetupWizard, open| v.language_open = open);
            let language = preferences::get(cx).language;
            let options = i18n::Lang::ALL.map(|l| {
                let close = open.clone();
                let id = format!("setup-lang-{}", l.code());
                let selected = l == language;
                components::select_option(&theme, id, l.native_name(), selected).on_click(
                    move |_, window, cx| {
                        preferences::set(Preference::Language(l), cx);
                        close(false, window, cx)
                    },
                )
            });
            let (show, dismiss) = (open.clone(), open);
            let popover = components::dropdown_popover(
                &theme,
                window,
                cx,
                "setup-language",
                language_open,
                true,
                options,
                move |_: &MouseDownEvent, window, cx| dismiss(false, window, cx),
            );
            let mut langs = i18n::Lang::ALL.into_iter();
            let current = langs.find(|&l| l == language);
            let languages = components::dropdown(
                &theme,
                "setup-language",
                Variant::OnBackground,
                Some(&icons::GLOBE),
                current.unwrap_or_default().native_name(),
            )
            .on_click(move |_, window, cx| show(true, window, cx))
            .child(popover);
            // 言語ドロップダウンの左にアプリ終了ボタン（確認ダイアログをウィザードの子として表示）。ロックダウン中はダッシュボードの
            // メニューを表示できないため、ここから終了可能にする。
            let quit = components::icon_button(
                &theme,
                "setup-quit",
                &icons::POWER,
                i18n::t(cx, "quit.label"),
                Variant::OnBackground,
            )
            .on_click(move |_, window, cx| {
                let spec = ui::quit_dialog(window, cx, ui::quit_app, |build| {
                    PanelSpec::child(panel, true, build)
                });
                cx.default_global::<PanelControl>().spawns.push(spec);
            });
            let others = div()
                .flex()
                .gap(px(spacing::SM))
                .child(quit)
                .child(languages);
            let start = components::wizard_next(&theme, "setup-next", i18n::t(cx, "setup.next"))
                .on_click(go(true));
            let (logo, logo_drop) = {
                let v = wizard.read(cx);
                (v.intro.logo.clone(), v.logo_drop.clone())
            };
            let shift = REVEAL_RISE * (1.0 - stage.reveal);
            let welcome = components::wizard_welcome_revealing(
                &theme,
                "setup",
                hero(logo.clone(), logo_drop.clone(), stage.settle),
                i18n::t(cx, "setup.welcome_title"),
                i18n::t(cx, "setup.welcome_description"),
                Some(others),
                start,
                Reveal {
                    opacity: stage.reveal,
                    // ロゴもまだ下にいるので、その分を足す（ロゴに重ならず、ロゴに近づきながら上がる）
                    rise: shift + logo_drop.get() * (1.0 - stage.settle),
                },
                Reveal {
                    opacity: stage.reveal,
                    rise: -shift,
                },
            );
            // 背景色は、通常のテーマのカードの色から、中央から広がる円でブランドの色へ塗り替わる。円はブランドの色の側にだけ見せる
            let (from, to) = (Theme::current(cx).card, theme.background);
            div()
                .relative()
                .size_full()
                .child(wipe::Wipe {
                    from,
                    to,
                    progress: stage.brand,
                    veil: false,
                })
                .child(bubbles::Bubbles {
                    color: theme.neutral_border,
                    start: stage.bubbles,
                    interactive: !stage.hidden,
                    logo,
                })
                .child(wipe::Wipe {
                    from,
                    to,
                    progress: stage.brand,
                    veil: true,
                })
                // 下の帯（電源、言語の選択、「次へ」）の後ろは、円と色が紛れるので、パネルの背景色へフェードして円を弱める
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .w_full()
                        .h(px(WIZARD_MARGIN * 2.0 + components::BUTTON_HEIGHT))
                        // 塗り替えが四隅に届くころに現れる（地が塗り替わる前に、ブランドの色の帯が見えないように）
                        .opacity(((stage.brand - 0.9) * 10.0).clamp(0.0, 1.0))
                        .bg(linear_gradient(
                            0.0,
                            linear_color_stop(rgba(to), 0.0),
                            linear_color_stop(rgba(to & !0xff), 1.0),
                        )),
                )
                .child(welcome)
                // 隠している要素は見えなくても押せるので、現れ始めるまで画面を覆う
                .when(stage.hidden, |d| {
                    d.child(
                        div()
                            .debug_selector(|| "setup-intro-cover".into())
                            .absolute()
                            .inset_0()
                            .occlude(),
                    )
                })
        }
        Step::Hand => {
            let hands = [
                (DominantHand::Left, "setup-hand-left", "settings.input.left"),
                (
                    DominantHand::Right,
                    "setup-hand-right",
                    "settings.input.right",
                ),
            ];
            let choices = hands.map(|(hand, id, label)| {
                let selected = now.dominant_hand == hand;
                let side = hand.hand();
                let flip = flipped(side, palms[side as usize]);
                components::choice(
                    &theme,
                    id,
                    selected,
                    design::icon(&icons::HAND)
                        .size(px(CHOICE_ICON))
                        .when(flip, |i| i.flip_x()),
                    i18n::t(cx, label),
                )
                .on_click(move |_, _, cx| ui::set(Setting::DominantHand(hand), cx))
            });
            choose(
                &icons::HAND,
                "setup.hand_title",
                "setup.hand_description",
                components::choice_grid(&theme, 2, choices),
                cx,
            )
        }
        Step::Accessibility => {
            // 操作中の値は部品が保持するため、ここに状態は不要。
            let body = ui::prefs::accessibility(panel, window, cx);
            choose(
                &icons::PERSON_ARMS_SPREAD,
                "setup.accessibility_title",
                "setup.accessibility_description",
                body,
                cx,
            )
        }
        Step::Appearance => {
            // 選べるのは組み込みのテーマだけ。プラグインのテーマは、設定画面の一覧で選ぶ。
            let body = div()
                .flex()
                .flex_col()
                .gap(px(spacing::XL))
                .child(ui::prefs::themes(ui::prefs::built_in_themes(cx), cx))
                .children(ui::prefs::personal_colors(panel, cx));
            choose(
                &icons::PALETTE,
                "setup.appearance_title",
                "setup.appearance_description",
                body,
                cx,
            )
        }
        Step::Wrist => {
            let set = update(wizard, |v: &mut SetupWizard, state| v.watch = state);
            let body = ui::prefs::watch_faces(panel, watch, set, cx);
            choose(
                &icons::WATCH,
                "setup.wrist_title",
                "setup.wrist_description",
                body,
                cx,
            )
        }
        Step::Style => {
            let body = ui::prefs::dashboard_styles(window, cx);
            choose(
                &icons::LAYOUT,
                "setup.style_title",
                "setup.style_description",
                body,
                cx,
            )
        }
        Step::AutoLaunch => {
            // 選択するまで無効のまま（SteamVR には何も登録しない）。同一項目を再選択しても SteamVR を操作しない。
            let on = now.auto_launch == Some(true);
            let options = [
                (
                    true,
                    "setup-auto-launch-on",
                    &icons::ROCKET_LAUNCH,
                    "settings.general.auto_launch",
                ),
                (
                    false,
                    "setup-auto-launch-off",
                    &icons::HAND_TAP,
                    "setup.auto_launch_off",
                ),
            ];
            let choices = options.map(|(value, id, glyph, label)| {
                components::choice(
                    &theme,
                    id,
                    on == value,
                    design::icon(glyph).size(px(CHOICE_ICON)),
                    i18n::t(cx, label),
                )
                .on_click(move |_, _, cx| {
                    if on != value {
                        ui::set(Setting::AutoLaunch(value), cx)
                    }
                })
            });
            choose(
                &icons::ROCKET_LAUNCH,
                "setup.auto_launch_title",
                "setup.auto_launch_description",
                components::choice_grid(&theme, 2, choices),
                cx,
            )
        }
        Step::Done => {
            // 下に左手のコントローラーを寄って映し、ショートカットのボタンをダブルタップの波紋で示す。それを押してダッシュボードを
            // 開くと完了する（[`SetupWizard::sync`]）。「完了」ボタンは置かない。
            let hand = Hand::Left;
            let controller = preview.map_or_else(|| left_controller(cx), Controller::of);
            let model = controller.model;
            let shortcut: Vec<&'static str> = controller
                .parts(Control::Shortcut, hand)
                .into_iter()
                .filter(|p| guide::parts(model, hand, p).iter().any(|q| q.visible))
                .collect();
            let description = match shortcut.first() {
                Some(p) => i18n::tf(
                    cx,
                    "setup.done_description",
                    &[("button", &guide::part_name(cx, p))],
                ),
                None => i18n::t(cx, "setup.done_description_any"),
            };
            let view = window.viewport_size();
            let (w, h) = (view.width, view.height * ZOOM_H);
            let zoom = guide::zoom(model, hand)
                .size(w, h)
                .parts(shortcut)
                .fade(h * ZOOM_FADE)
                .enter(done_at);
            let back = components::wizard_back(&theme, "setup-back", i18n::t(cx, "setup.back"))
                .on_click(go(false));
            let head = components::heading(
                &theme,
                "setup",
                components::wizard_icon(&theme, &icons::CHECK_CIRCLE),
                i18n::t(cx, "setup.done_title"),
                Some(description),
            )
            .max_w(px(WIZARD_CONTENT))
            .items_center()
            .text_center();
            div()
                .relative()
                .size_full()
                .child(div().absolute().left_0().bottom_0().child(zoom))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(view.height * DONE_HEAD_H)
                        .px(px(WIZARD_MARGIN))
                        .flex()
                        .items_end()
                        .justify_center()
                        .child(head),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(WIZARD_MARGIN))
                        .bottom(px(WIZARD_MARGIN))
                        .child(back),
                )
                .when(CONTROLLER_PICKER, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(WIZARD_MARGIN))
                            .right(px(WIZARD_MARGIN))
                            .child(controller_picker(wizard, preview, preview_open, window, cx)),
                    )
                })
        }
    }
}

/// 最初の画面のロゴ。イントロを再生し、再生し終えたら文字や耳やしっぽを押すと反応する。`settle` が0の間は画面の
/// 中央に出し、1で配置位置に収める。配置位置は変えずに描画位置だけをずらすので、中央までの距離は配置位置を計測して
/// `drop` に保持する（次の描画で使う。イントロの間は背景の円が再描画し続け、最初のフレームのロゴは空なので、1回目の
/// ずれがなくても見えない）。
fn hero(logo: design::IntroWatch, drop: Rc<Cell<f32>>, settle: f32) -> Div {
    let offset = drop.get() * (1.0 - settle);
    let measure = canvas(
        move |bounds, window, _| {
            drop.set(f32::from(
                window.viewport_size().height / 2.0 - bounds.center().y,
            ));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full();
    div().relative().child(measure).child(
        div().relative().top(px(offset)).child(
            design::intro_logo("setup-logo")
                .height(px(LOGO_HEIGHT))
                .watch(logo),
        ),
    )
}

/// 完了画面に映すコントローラーを選ぶドロップダウン（`setup-controller`。開発ビルドのみ）。先頭は使用中の機種、続いて全機種。
fn controller_picker(
    wizard: &Entity<SetupWizard>,
    preview: Option<Model>,
    open: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let theme = Theme::current(cx);
    let set_open = update(wizard, |v: &mut SetupWizard, open| v.preview_open = open);
    let pick = update(wizard, |v: &mut SetupWizard, model| {
        v.preview = model;
        v.preview_open = false;
    });
    let in_use = i18n::t(cx, "setup.controller_in_use");
    let choices = std::iter::once((None, "in-use".to_owned(), in_use.clone()))
        .chain(Model::ALL.map(|m| (Some(m), m.render_model(Hand::Left), m.name().into())));
    let options: Vec<_> = choices
        .map(|(model, id, label)| {
            let pick = pick.clone();
            components::select_option(
                &theme,
                format!("setup-controller-{id}"),
                label,
                preview == model,
            )
            .on_click(move |_, window, cx| pick(model, window, cx))
        })
        .collect();
    let dismiss = set_open.clone();
    let popover = components::dropdown_popover(
        &theme,
        window,
        cx,
        "setup-controller",
        open,
        false,
        options,
        move |_: &MouseDownEvent, window, cx| dismiss(false, window, cx),
    );
    let label: SharedString = preview.map_or(in_use, |m| m.name().into());
    components::dropdown(
        &theme,
        "setup-controller",
        Variant::OnBackground,
        None,
        label,
    )
    .on_click(move |_, window, cx| set_open(true, window, cx))
    .child(popover)
}

impl SetupWizard {
    /// この描画の見た目を決め、動いていれば再描画を要求する。
    fn look(&mut self, window: &mut Window, cx: &mut App) -> Look {
        let now = drive::now();
        let animated = drive::animated(cx);
        // 最初の画面はブランド化されたテーマ、ほかの画面は通常のテーマ。画面を移るときは、色を滑らかに混ぜる
        let branded = self.step() == Step::Welcome;
        self.brand
            .go(f32::from(u8::from(branded)), Ease::Morph, now, animated);
        let (brand, fading) = self.brand.at(now);
        let mode = design::Scheme::current(cx).mode;
        let stage = self.intro.stage(now, animated);
        // 最初の画面では、ブランド化されたテーマへ、背景の丸と一緒に移る
        let theme = Theme::current(cx).blend(Theme::branded(mode), brand);
        // 背景色は、ブランド化されたテーマのまま、円が広がって塗り替わる（`wipe::Wipe`）
        let blending = branded && stage.brand < 1.0 && animated;
        let changing = fading || stage.moving || blending;
        if changing {
            drive::keep_drawing(window, cx);
        }
        Look {
            theme,
            stage,
            changing,
        }
    }
}

impl Render for SetupWizard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look(window, cx);
        let theme = look.theme;
        let this = cx.entity();
        let now = ui::settings(cx);
        let stack: Vec<usize> = (0..=self.wizard.step())
            .filter(|&i| shown(STEPS[i], &now))
            .collect();
        let draw = move |&index: &usize, window: &mut Window, cx: &mut App| {
            page(STEPS[index], look, &this, window, cx).into_any_element()
        };
        // 戻る操作は「戻る」ボタンのみ。ページ自体はスワイプで移動しない（色や文字盤の選択中に横スワイプで戻るのを防止する）。
        components::wizard_panel(&theme).child(
            components::navigation(&theme, "setup-nav", &stack, draw, |_, _| {})
                .without_swipe_back()
                .changing(look.changing),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 最初の画面から移る間、画面の内容の色も、枠と同じく毎フレーム混ざっていく。
    #[gpui::test]
    fn the_page_fades_with_the_frame_around_it(cx: &mut gpui::TestAppContext) {
        drive::hold();
        let (wizard, cx) = cx.add_window_view(|_, _| SetupWizard::new(0));
        // 時計を止めたまま待つと、ロゴの再生が次のフレームを作り続ける。動かすのは開いた後からにし、以後は待たない。
        cx.update(|_, cx| cx.set_global(design::Motion::default()));
        let step = std::time::Duration::from_millis(40);
        wizard.update(cx, |v, cx| {
            v.go(true, &Settings::default());
            cx.notify();
        });
        // 本番のフレームループと同じく、再描画を要求したビューだけを再描画する。`refresh` なら全体を組み立て直す。
        let mut colors = |refresh: bool| {
            cx.update(|window, cx| {
                match refresh {
                    true => window.refresh(),
                    false => window.redraw_view(wizard.entity_id()),
                }
                window.draw(cx).clear(cx);
                let quads = window.painted_quads();
                let of = |q: &gpui::Quad| (q.background.as_solid(), q.border_color);
                quads.iter().map(of).collect::<Vec<_>>()
            })
        };
        let mut last = Vec::new();
        for i in 0..4 {
            drive::advance(step);
            let drawn = colors(false);
            assert_ne!(drawn, last, "frame {i} is still fading");
            assert_eq!(drawn, colors(true), "frame {i}");
            last = drawn;
        }
    }

    /// 利き手のアイコンは、手の甲を見せていれば親指が内側、手のひらを見せていれば外側に来る。左右はいつも逆を向く。
    #[test]
    fn hand_icons_follow_the_side_facing_the_hmd() {
        assert!(flipped(Hand::Left, false) && !flipped(Hand::Right, false));
        assert!(!flipped(Hand::Left, true) && flipped(Hand::Right, true));
        // 境目では直前の画像を保つ。
        let between = (PALM_IN + PALM_OUT) / 2.0;
        assert!(palm_shown(true, between) && !palm_shown(false, between));
        assert!(palm_shown(false, 1.0) && !palm_shown(true, 0.0));
    }

    #[test]
    fn steps_start_with_the_welcome_and_end_with_done() {
        assert_eq!(STEPS.first(), Some(&Step::Welcome));
        assert_eq!(STEPS.last(), Some(&Step::Done));
        assert_eq!(SetupWizard::new(0).step(), Step::Welcome);
    }

    /// アクセシビリティは、外観選択ステップの直前に位置する。
    #[test]
    fn accessibility_comes_right_before_appearance() {
        let at = |step| STEPS.iter().position(|&s| s == step).expect("a step");
        assert_eq!(at(Step::Accessibility) + 1, at(Step::Appearance));
        assert!(at(Step::Hand) < at(Step::Accessibility));
    }

    /// SteamVR の自動起動ステップは、切り替え可能なランタイム（OpenVR）の場合のみ通過する。他では前後ともスキップする。
    #[test]
    fn auto_launch_step_is_only_shown_on_openvr() {
        let openvr = Settings {
            auto_launch: Some(false),
            ..Default::default()
        };
        let other = Settings::default();
        let mut v = SetupWizard::new(0);
        for _ in 0..5 {
            v.go(true, &other);
        }
        assert_eq!(v.step(), Step::Style);
        v.go(true, &other);
        assert_eq!(v.step(), Step::Done);
        v.go(false, &other);
        assert_eq!(v.step(), Step::Style);
        v.go(true, &openvr);
        assert_eq!(v.step(), Step::AutoLaunch);
        v.go(true, &openvr);
        assert_eq!(v.step(), Step::Done);
        // 末端では移動しない。
        v.go(true, &openvr);
        assert_eq!(v.step(), Step::Done);
    }
}
