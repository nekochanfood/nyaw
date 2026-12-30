//! nyaw の [`Shell`]: フレームループに、nyaw のフォント、テーマと言語、ナビゲーションバー、効果音、仮想キーボード、案内を差し込む。

use design::cue::Cue;
use kernel::StreamGestures;
use kernel::overlay::{Area, Gestures, Style};

use super::*;

/// ドックへの装着音と取り外し音。
pub(crate) const DOCK_SOUND: &[u8] = include_bytes!("../assets/dock/dock.wav");
pub(crate) const UNDOCK_SOUND: &[u8] = include_bytes!("../assets/dock/undock.wav");

/// パネルを掴んだときと離したときの音。
/// パネルを掴む・放す音（QR コードリーダーの枠を出す・放す音にも使う）。
pub const HOLD_SOUND: &[u8] = include_bytes!("../assets/grab/hold.wav");
pub const RELEASE_SOUND: &[u8] = include_bytes!("../assets/grab/release.wav");

/// 両手のグリップで出す枠（[`gestures::TwoHandFrame`]）と画面の間の状態。
#[derive(Default)]
pub struct FrameGesture {
    /// 枠を出せるようにする（QR コードリーダーが読んでいる間。画面が書く）。
    pub on: bool,
    /// 今出している枠（出していなければ `None`）と、最後に見せた枠の中心。フレームループが書き、音に使う。
    pub area: Option<Area>,
    pub center: Option<kernel::vr::Vec3>,
}

impl gpui::Global for FrameGesture {}

/// ドッキング先のプレビューパネルと、それに出す1行（[`gestures::DockMagnet::hints`]）。フレームループが書く。
#[derive(Default)]
pub struct DockHints(Vec<(PanelId, gestures::DockHint)>);

impl gpui::Global for DockHints {}

impl DockHints {
    /// プレビュー `ghost` に出す1行。
    pub fn of(ghost: PanelId, cx: &App) -> Option<gestures::DockHint> {
        let hints = &cx.try_global::<Self>()?.0;
        hints.iter().find(|h| h.0 == ghost).map(|h| h.1)
    }
}

/// ミラーリングから運んでいるもの（[`gestures::GameDrag`]）。フレームループが、変わったときだけ書く。
#[derive(Default)]
pub struct Dragged {
    /// 左手と右手が運んでいるもの。
    carried: [Option<gestures::Forwarding>; 2],
    /// 内容をゲームへ送ったミラーリングパネル。案内を出すか決めるまで残す。
    drops: Vec<PanelId>,
}

impl gpui::Global for Dragged {}

impl Dragged {
    /// `hand` が指先で運んでいるもの。
    pub fn by(hand: Hand, cx: &App) -> Option<&gestures::Forwarding> {
        let [left, right] = &cx.try_global::<Self>()?.carried;
        match hand {
            Hand::Left => left.as_ref(),
            Hand::Right => right.as_ref(),
        }
    }
}

/// nyaw の動作。
pub struct Nyaw;

impl Shell for Nyaw {
    fn termination_requested(&self) -> bool {
        kernel::desktop::termination_requested()
    }

    fn start(&self, cx: &mut App) {
        design::font::install(cx);
        design::corner::install();
        // キーボード初回表示時にディスクから配列を読み始めると、完了までキーのないカードが表示される。事前に読み込む。
        kernel::subsystems::keyboard::preload();
    }

    /// テーマと言語は GPUI グローバルにも設定する（画面は `design::Theme::current` / `i18n::t` で参照する）。
    fn sync_settings(
        &self,
        app: &toml::Table,
        store: Option<&kernel::config::Store>,
        cx: &mut App,
    ) -> bool {
        keyboard::sync_click_modifiers(cx);
        keyboard::sync_summon(cx);
        let changed = preferences::sync(app, store, cx);
        let preferences = preferences::get(cx);
        // 文字サイズと太字化は GPUI 側（スレッド単位）に保持する。不整合があれば、設定未変更でも同期する。
        design::font::set_text(preferences.text_scale, preferences.bold_text, cx);
        // 言語ごとの優先フォント（languages.json の font）を反映する。
        design::font::set_locale_font(preferences.language.font_family(), cx);
        // 動きを止める設定も GPUI 側（グローバル）に保持する。部品の遷移は `design::drive::animated` が参照する。
        design::drive::set_reduced(preferences.reduce_motion, cx);
        if !changed {
            return false;
        }
        // プラグインのテーマは、テーマを持っている `plugins` が当てる。
        if let Some(scheme) = crate::prefs::built_in(preferences.theme) {
            scheme.set(cx);
        }
        let accent = preferences
            .personal_color
            .map(|c| design::Accent::new(c.lightness, c.chroma, c.hue));
        design::Theme::set_accent(accent.unwrap_or_default(), cx);
        i18n::set_current(cx, preferences.language);
        true
    }

    fn ime_event(&self, event: kernel::subsystems::ime::Event, cx: &mut App) {
        keyboard::ime_event(event, cx);
    }

    fn desktop_ime_event(&self, event: kernel::subsystems::ime::desktop::Event, cx: &mut App) {
        keyboard::desktop_ime_event(event, cx);
    }

    fn style(&self) -> Style {
        style()
    }

    fn sync_gestures(&self, gestures: &mut Gestures, cx: &mut App) {
        let frame = gestures.get::<gestures::TwoHandFrame>();
        let state = cx.default_global::<FrameGesture>();
        frame.set_enabled(state.on);
        (state.area, state.center) = (frame.framing(), frame.center());
        gestures.get::<gestures::HandPortal>();
        let hints = gestures.get::<gestures::DockMagnet>().hints();
        let before = &mut cx.default_global::<DockHints>().0;
        if before != hints {
            let before = std::mem::replace(before, hints.to_vec());
            for &(ghost, _) in before.iter().chain(hints) {
                redraw(ghost, cx);
            }
        }
    }

    fn sync_stream_gestures(&self, gestures: &mut StreamGestures, cx: &mut App) {
        let drag = gestures.get::<gestures::GameDrag>();
        // 拡張が動いているかの確認は、ミラーリングの内容を運んでいる間だけ行う（確認は別スレッドで、D-Bus を待つ）。
        drag.set_blocked(drag.active() && agent::missing(cx).is_some());
        // 初めての確認が終わるまでは、離した操作を保持する（確認を始めるのは `missing` なので、その後に問う）。
        drag.set_checking(drag.active() && agent::checking(cx));
        let carried = [Hand::Left, Hand::Right].map(|hand| drag.carried(hand));
        let drops = drag.take_drops();
        // 変わったときだけ書く（書くたびに、表示が再描画される）。
        let before = cx.try_global::<Dragged>();
        if !drops.is_empty() || before.map_or(&[None, None], |d| &d.carried) != &carried {
            let dragged = cx.default_global::<Dragged>();
            dragged.carried = carried;
            dragged.drops.extend(drops);
        }
    }

    fn reduced_motion(&self, cx: &App) -> bool {
        preferences::get(cx).reduce_motion
    }

    fn tooltips_shown(&self, cx: &App) -> bool {
        preferences::get(cx).tooltips
    }

    fn redraws_all(&self, cx: &App) -> bool {
        design::Theme::fading(cx)
    }

    /// 全パネル共通のフォント設定（子要素が継承する）と、案内（[`crate::tour`]）の覆い。覆いはコンテンツの後に置く
    /// （後の要素ほど上になり、先に入力を受ける）。
    fn root(
        &self,
        panel: Option<PanelId>,
        view: AnyView,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mask = panel.and_then(|panel| tour::mask(panel, window, cx));
        div()
            .size_full()
            .font(design::font::font())
            .child(view)
            .children(mask)
            .into_any_element()
    }

    fn nav_bar(&self, owner: PanelId, bar: Bar) -> Option<PanelSpec> {
        Some(nav_bar::spec(owner, bar))
    }

    fn profiler_title(&self) -> Title {
        Title::Key("profiler.title")
    }

    fn dims(&self, panel: PanelId, cx: &App) -> bool {
        tour::dims(panel, cx)
    }

    /// 案内がナビゲーションバーのボタンを説明している間は、指していなくてもバーを消さない。
    fn keeps_awake(&self, panel: PanelId, cx: &App) -> bool {
        tour::lights(panel, cx)
    }

    fn panel_changed(
        &self,
        panel: PanelId,
        before: &PanelStatus,
        after: &PanelStatus,
        cx: &mut App,
    ) {
        // 掴んだ・離した音は、手で動かすパネル（`PanelStatus::grabbed`）から次のフレームで鳴らす。
        if before.grabbed != after.grabbed {
            let wav = if after.grabbed {
                HOLD_SOUND
            } else {
                RELEASE_SOUND
            };
            let sound = kernel::audio::Sound::Wav(wav);
            command(panel, PanelCommand::Play(sound, false), cx);
            let cue = if after.grabbed {
                Cue::Grab
            } else {
                Cue::Release
            };
            let hand = after.grabbed_by.or(before.grabbed_by);
            let vibrate = hand.and_then(|hand| cue::vibrate(cue, 1., hand, cx));
            commands(panel, vibrate, cx);
        }
        // 手に付いた・手から離れたら、その手を振動させる。開くときに付いている（時計など）のは数えない。
        if before.runtime.is_some() && before.attached != after.attached {
            for (device, attached) in [(&before.attached, false), (&after.attached, true)] {
                if let Some(Device::Controller(hand)) = device {
                    let vibrate = cue::vibrate_attach(attached, *hand, cx);
                    commands(panel, vibrate, cx);
                }
            }
        }
        if after.closed {
            keyboard::panel_closed(panel, cx);
        } else if after.hidden {
            keyboard::panel_hidden(panel, cx);
        } else if before.hidden {
            keyboard::panel_shown(panel, cx);
        }
    }

    fn dock_snapped(&self, panel: PanelId, docked: bool, cx: &mut App) {
        dock_sound(panel, docked, cx);
    }

    /// クリックの反応を、画面のボタンと揃える（音は、クリックしたアプリが自分で鳴らす）。
    fn desktop_pressed(&self, panel: PanelId, hand: Hand, cx: &mut App) {
        let vibrate = cue::vibrate(Cue::Click, 1., hand, cx);
        commands(panel, vibrate, cx);
    }

    fn before_input(&self, panel: PanelId, input: &PlatformInput, cx: &mut App) {
        if matches!(input, PlatformInput::MouseDown(_)) {
            keyboard::pointer_selected(Some(panel), cx);
        }
    }

    fn after_sync(&self, panel: PanelId, window: &mut Window, cx: &mut App) {
        keyboard::after_sync(panel, window, cx);
        // 読むだけなら、書き換えとして知らせない。
        if cx
            .try_global::<Dragged>()
            .is_none_or(|d| d.drops.is_empty())
        {
            return;
        }
        for source in std::mem::take(&mut cx.global_mut::<Dragged>().drops) {
            game_drop::dropped(source, window, cx);
        }
    }

    fn after_input(&self, panel: PanelId, hand: Hand, window: &mut Window, cx: &mut App) {
        cue::flush(panel, hand, window, cx);
        link::flush(panel, window, cx);
    }
}

/// nyaw のパネルの動きと寸法。
pub fn style() -> Style {
    use design::animation::Motion;
    Style {
        panel: design::PANEL,
        enter: Motion::Enter.curve(),
        exit: Motion::Exit.curve(),
        restore: Motion::Return.curve(),
        shift: Motion::Move.curve(),
        morph: Motion::Morph.curve(),
        fade: Motion::Fade.curve(),
        // どちらも少し行き過ぎてから収まる
        dock: Motion::Pop.curve(),
        // 子に注目させつつ、親も読める程度に抑える
        dim: 0.45,
        stand_in: 0.6,
    }
}

/// nyaw の動作を差し込む。フレームループ（[`run`]）は自分で差し込むため、フレームループを使わないテストが呼ぶ。
pub fn install(cx: &mut App) {
    set_shell(Nyaw, cx);
}

/// nyaw のパネルを実行する（[`run_shell`]）。
pub fn run(kernel: Kernel, panels: Vec<PanelSpec>, profiler: Option<Profiler>) {
    run_with(kernel, panels, profiler, Hooks::default())
}

/// [`run`] にテスト用フック（[`Hooks`]）を追加したもの。
pub fn run_with(kernel: Kernel, panels: Vec<PanelSpec>, profiler: Option<Profiler>, hooks: Hooks) {
    kernel::desktop::handle_termination_signals();
    run_shell(Nyaw, kernel, panels, profiler, hooks);
    kernel::desktop::shutdown_embedded_apps();
}

/// ドッキング / ドッキング解除した `panel` から、装着音（`docked` が `true`）か取り外し音を再生し、グラブしている手（ボタンや
/// メニューなら、押した手）を振動させる。
/// 装着音は、オーバーレイが通知したとき（[`Shell::dock_snapped`]）に鳴らす。手でグラブしたパネルがスロットに吸着したとき
/// （離したときではない）と、見えている独立したパネルや手に持ったパネルを、バーのボタンやメニューで呼び戻したとき。
/// どこから呼び戻しても鳴るよう、[`dock`] を呼ぶ側では鳴らさない。隠れているパネル（ドッキング解除して隠したミラーリング）や開いたばかりのパネルを
/// ドッキングするとき（バーのボタンによる画面の切り替え）は、オーバーレイが通知しないので無音になる。
/// 取り外し音は、掴んで抜いたときと、メニューで取り外したときに鳴らす（[`undock`] 自体は鳴らさない）。
pub(crate) fn dock_sound(panel: PanelId, docked: bool, cx: &mut App) {
    let wav = if docked { DOCK_SOUND } else { UNDOCK_SOUND };
    let sound = kernel::audio::Sound::Wav(wav);
    command(panel, PanelCommand::Play(sound, false), cx);
    let state = cx.default_global::<PanelControl>().panels.get(&panel);
    let hand = state
        .and_then(|p| p.status.grabbed_by)
        .or_else(|| cx.try_global::<cue::LastClick>().map(|p| p.0));
    let vibrate = hand.and_then(|hand| cue::vibrate_attach(docked, hand, cx));
    commands(panel, vibrate, cx);
}

#[cfg(test)]
mod tests;
