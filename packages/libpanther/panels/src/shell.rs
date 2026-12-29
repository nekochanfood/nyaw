//! アプリがフレームループに差し込む動作（[`Shell`]）。UI の基盤は、見た目、素材、アプリ固有の設定と画面をここを通して扱い、
//! 直接は参照しない。

use std::rc::Rc;

use super::*;

/// アプリがフレームループに差し込む動作。どのメソッドも既定では何もしないため、アプリは必要なものだけを実装する。
/// [`set_shell`] で差し込む。差し込まなければ、すべて既定の動作になる。
pub trait Shell: 'static {
    /// アプリ側の終了要求（シグナルなど）。フレームループが毎フレーム確認する。
    fn termination_requested(&self) -> bool {
        false
    }

    /// フレームループの開始時に一度呼ぶ（最初の設定の反映の後、パネルを開く前）。フォントの登録などを行う。
    fn start(&self, cx: &mut App) {
        let _ = cx;
    }

    /// アプリの設定を反映する。`app` は `kernel` が解釈しない設定のテーブル、`store` は共有の保存担当（テスト用の
    /// カーネルでは `None`）。値が変わった場合は `true` を返す。毎フレーム、パネルごとに呼ぶ。
    fn sync_settings(
        &self,
        app: &toml::Table,
        store: Option<&kernel::config::Store>,
        cx: &mut App,
    ) -> bool {
        let _ = (app, store, cx);
        false
    }

    /// 文字の変換の結果が届いた（[`kernel::Request::Ime`] への返答）。届いた順に、どのウィンドウも更新していないときに
    /// 呼ぶ（入力欄のあるウィンドウを更新できる）。
    fn ime_event(&self, event: kernel::subsystems::ime::Event, cx: &mut App) {
        let _ = (event, cx);
    }

    /// 変換した文字を OS の入力欄へ出す部品の状態か、入力欄が変わった（[`kernel::Request::DesktopIme`]）。
    /// [`Self::ime_event`] と同じときに呼ぶ。
    fn desktop_ime_event(&self, event: kernel::subsystems::ime::desktop::Event, cx: &mut App) {
        let _ = (event, cx);
    }

    /// パネルの動きと寸法。カーネルは、パネルの出入りや移動にこの値を使う。寸法は、アプリが描くパネルに合わせる。
    fn style(&self) -> kernel::overlay::Style {
        kernel::overlay::Style::default()
    }

    /// アプリの操作（[`kernel::overlay::Gesture`]）と画面の間で、状態を受け渡す。操作は `gestures.get::<G>()` で差し込まれる。
    /// 毎フレーム、パネルごとに呼ぶ。
    fn sync_gestures(&self, gestures: &mut kernel::overlay::Gestures, cx: &mut App) {
        let _ = (gestures, cx);
    }

    /// ミラーリングに差し込む操作（[`kernel::StreamGesture`]）と画面の間で、状態を受け渡す。[`Shell::sync_gestures`] と同じときに呼ぶ。
    fn sync_stream_gestures(&self, gestures: &mut kernel::StreamGestures, cx: &mut App) {
        let _ = (gestures, cx);
    }

    /// 画面のアニメーションを無効化するか（全体設定）。`true` の間、カーネルは全パネルの表示・非表示などのアニメーションを停止する。
    fn reduced_motion(&self, cx: &App) -> bool {
        let _ = cx;
        false
    }

    /// ツールチップを表示するか。
    fn tooltips_shown(&self, cx: &App) -> bool {
        let _ = cx;
        true
    }

    /// テーマの切り替えの途中のように、表示中の全パネルを毎フレーム再描画するか。
    fn redraws_all(&self, cx: &App) -> bool {
        let _ = cx;
        false
    }

    /// パネルのコンテンツ `view` を包む要素（共通のフォント、覆いなど）。`panel` は、表示専用のパネル（レーザーなど）では `None`。
    fn root(
        &self,
        panel: Option<PanelId>,
        view: AnyView,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let _ = (panel, window, cx);
        div().size_full().child(view).into_any_element()
    }

    /// パネル `owner` に付けるナビゲーションバーの起動仕様。付けなければ `None`。
    fn nav_bar(&self, owner: PanelId, bar: Bar) -> Option<PanelSpec> {
        let _ = (owner, bar);
        None
    }

    /// プロファイラーパネルのタイトル。
    fn profiler_title(&self) -> Title {
        Title::Text("Profiler".into())
    }

    /// `panel` を暗くするか（[`PanelCommand::Dim`]。表示専用のパネルには適用しない）。
    fn dims(&self, panel: PanelId, cx: &App) -> bool {
        let _ = (panel, cx);
        false
    }

    /// ナビゲーションバー `panel` を、指していなくても表示し続けるか（[`PanelCommand::StayAwake`]）。
    fn keeps_awake(&self, panel: PanelId, cx: &App) -> bool {
        let _ = (panel, cx);
        false
    }

    /// `panel` の状態か全体設定が変わった（`before` と `after` は状態。全体設定だけが変わった場合は同じ値）。
    fn panel_changed(
        &self,
        panel: PanelId,
        before: &PanelStatus,
        after: &PanelStatus,
        cx: &mut App,
    ) {
        let _ = (panel, before, after, cx);
    }

    /// 画面 `panel` が、ドックに吸着した（`docked` が `true`）か、抜けた。グラブして動かしたときのほか、見えている独立した画面か
    /// 手に持った画面を、ボタンやメニューでドッキングしたときも通知する（[`Kernel::take_dock_snaps`]）。
    fn dock_snapped(&self, panel: PanelId, docked: bool, cx: &mut App) {
        let _ = (panel, docked, cx);
    }

    /// 手 `hand` で、`panel` にミラーリング中の画面をクリックした（[`Kernel::take_desktop_presses`]）。この入力は
    /// [`Self::before_input`] と [`Self::after_input`] には届かない。
    fn desktop_pressed(&self, panel: PanelId, hand: Hand, cx: &mut App) {
        let _ = (panel, hand, cx);
    }

    /// `panel` に入力を配送する直前に呼ぶ。
    fn before_input(&self, panel: PanelId, input: &PlatformInput, cx: &mut App) {
        let _ = (panel, input, cx);
    }

    /// `panel` の状態を書き戻した後、描く前に毎フレーム呼ぶ。
    fn after_sync(&self, panel: PanelId, window: &mut Window, cx: &mut App) {
        let _ = (panel, window, cx);
    }

    /// `panel` に手 `hand` の入力を配送した直後に呼ぶ。コンポーネントが登録した要求（`requests`）を取り出す。
    fn after_input(&self, panel: PanelId, hand: Hand, window: &mut Window, cx: &mut App) {
        let _ = (panel, hand, window, cx);
    }
}

/// ナビゲーションバーに表示する内容と操作（[`PanelSpec`] の指定）。
pub struct Bar {
    /// タイトル（[`PanelSpec::titled`] / [`PanelSpec::titled_text`]）。
    pub title: Option<Title>,
    /// タイトルを押せるボタンにする（[`PanelSpec::title_menu`]）。
    pub title_menu: Option<TitleMenu>,
    /// OS キーボードのトグルを表示する（[`PanelSpec::with_os_keyboard`]）。
    pub os_keyboard: bool,
    /// ドックの着脱を操作できる（[`PanelSpec::dockable`]）。
    pub dockable: bool,
    /// 閉じる操作の代わりに最小化する（[`PanelSpec::minimizable`]）。
    pub minimize: Option<Minimize>,
    /// 閉じる操作に加えて最小化する（[`PanelSpec::source_minimizable`]）。
    pub source_minimize: Option<Minimize>,
    /// 閉じる操作で、ミラーリング中のウィンドウを閉じるようアプリに要求する（[`PanelSpec::closes_source`]）。
    pub close_source: bool,
}

/// すべて既定の動作の [`Shell`]。
struct Plain;

impl Shell for Plain {}

/// 差し込まれた [`Shell`]（GPUI のグローバル）。
struct Installed(Rc<dyn Shell>);

impl gpui::Global for Installed {}

/// アプリの動作を差し込む。パネルを開く前に呼ぶ。
pub fn set_shell(shell: impl Shell, cx: &mut App) {
    cx.set_global(Installed(Rc::new(shell)));
}

/// 差し込まれた [`Shell`]。呼び出し側が `cx` を可変で渡せるように、参照ではなく複製を返す。
pub(crate) fn shell(cx: &App) -> Rc<dyn Shell> {
    cx.try_global::<Installed>()
        .map_or_else(|| Rc::new(Plain) as Rc<dyn Shell>, |s| s.0.clone())
}
