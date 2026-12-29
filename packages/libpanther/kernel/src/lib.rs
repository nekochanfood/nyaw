//! カーネル: 一点集中型の中枢。ブートローダー（`main`）が初期化し、UI や画面はこれだけを相手にする。
//!
//! 最下部の [`subsystems`] が OS・ランタイム・入力・描画の差を吸収し、その上で設定とパネル管理を行う。
//! フレームの進行（[`Kernel::tick`]）・パネルへの操作（[`Kernel::apply`]）・描画結果の受け取り
//! （[`Kernel::submit`]）を提供する。UI や画面は下位層を直接組み立てない。

mod audio_panels;
mod capture;
pub use capture::Capture;
pub mod config;
mod desktop_panels;
mod os_keyboard;
pub use audio_panels::AudioStatus;
pub use desktop_panels::{
    DesktopStats, StreamGesture, StreamGestures, StreamInput, Streams, touch,
};
pub use subsystems::{self, Subsystems};
pub use subsystems::{apps, audio, desktop, rendering, vr, wm};

use std::sync::Arc;
use std::time::{Duration, Instant};
use subsystems::os;

pub use config::{
    BRIGHTNESS_MAX, BRIGHTNESS_MIN, BRIGHTNESS_STEP, CURSOR_SCALE_MAX, CURSOR_SCALE_MIN, Config,
    DominantHand, LodQuality, PointerMode, SCALE_STEP, UI_SCALE_MAX, UI_SCALE_MIN,
};
pub use overlay::{
    self, Anchor, Carry, LazyFollow, Overlay, Panel, PanelId, Parent, Pointer, PointerEvent,
    ResizeLimits, UiEvent,
};
pub use subsystems::ControllerState;
pub use vr::{Device, Fov, Hand, Pose, Runtime, Vec2, VrBackend, VrError};

/// [`Kernel::tick`] 1回の内訳。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TickTiming {
    /// ランタイムの `poll`（VSync 待ち・合成を含む）。
    pub poll: Duration,
    /// オーバーレイ層（追従・交差判定・ポインターの配置・アニメーション）。
    pub overlay: Duration,
    /// `poll` のうち、ランタイムがこのスレッドで合成・表示にかけた時間（novr のエミュレーターのみ）。
    pub compositor: Duration,
}

/// 上位層（ビュー）からパネルへの操作要求。
#[derive(Debug, Clone, PartialEq)]
pub enum PanelCommand {
    Attach(Device, Pose),
    /// その手のコントローラーに、レーザーの射出点から前方へ伸ばしてアタッチする（手を起こすと立って見える。大きければ縮小する。
    /// `Overlay::attach_to_hand`）。
    AttachToHand(Hand),
    Detach,
    Lock(bool),
    /// 頭の向き（左右だけ）と歩きに緩く追従する（[`overlay::LazyFollow`]。`None` で外す）。
    LazyFollow(Option<LazyFollow>),
    /// このパネルがロックダウンを取得・解放する。取得中のパネルは自ら解放するまで閉じられず（[`PanelCommand::Close`] は無視される）、
    /// カーネルはロックダウン状態（[`Settings::lockdown`]）となる。シェル（ダッシュボードなど）はこの状態を参照して開閉を控える。
    /// 取得元は複数パネルでもよく、全パネルが解放（または閉鎖）するまでロックダウンは継続する。閉じる前に解放する場合は、同一パネルのコマンドに
    /// `Lockdown(false)`、`Close` の順でエンキューする。設定ファイルには永続化しない。
    Lockdown(bool),
    /// 表示をこのパネルと指定したパネル（とその子）に限る（`None` で戻す。`Overlay::set_isolation`）。限っている間は、
    /// ほかのパネルを隠し、残したパネルも含めてレーザー、パネルの操作、差し込まれたジェスチャーを止める。後から送った方で置き換える。
    /// 設定ファイルには永続化しない。
    Isolate(Option<Vec<PanelId>>),
    /// 呼び出しを始める・終える（`Overlay::set_summoned`。どのパネルから送っても同じ）。終えると、呼び出しに従うパネル
    /// （[`PanelCommand::FollowSummon`]）を隠し、始めると今の頭の前に同じ配置で出す。設定ファイルには永続化しない。
    Summon(bool),
    /// このパネルを、呼び出しに従うパネルにする（`Overlay::set_follow_summon`）。
    FollowSummon(bool),
    /// グラブしてサイズを変更できるか（`Overlay::set_resizable`）。
    Resizable(bool),
    /// 角をグラブして縦横の解像度を変更できるようにする（`Overlay::set_corner_resize`。`None` で戻す）。
    /// 1m あたりのピクセル数を保つので、UI の表示領域が変わる。変更後の解像度は範囲に収める。
    CornerResize(Option<ResizeLimits>),
    /// このパネルの上端を、パネルをドッキングするスロットにする（上端からの傾斜角度。`None` で解除。`Overlay::set_dock_slot`）。
    DockSlot(Option<f32>),
    /// ドッキングスロットからグラブしてドッキング解除・近づけて離すとドッキングするパネルにする（`Overlay::set_dockable`）。
    Dockable(bool),
    /// アタッチしたままグラブして動かせる、アタッチ先からの距離上限（m。`Overlay::set_reach`。`None` で無制限）。
    Reach(Option<f32>),
    /// このパネルだけ、全体設定によらずこの方式でポインターを流す（[`Kernel::panel_pointer_mode`]）。
    PointerMode(PointerMode),
    /// このパネルには右・中クリックもそのまま流す（[`Kernel::panel_mouse_buttons`]）。
    MouseButtons,
    /// グラブ時に、手で動かして頭へ向ける基準（このパネルから見た姿勢。`Overlay::set_grab_anchor`）。
    GrabAnchor(Option<Pose>),
    /// グラブして動かすときに表面を HMD（頭）方向へ向けるか（`Overlay::set_grab_face_hmd`。既定は `true`）。
    /// `false` のときは HMD の方向を考慮せず、グラブ中のコントローラーの位置と回転にのみ従う。左右の手にアタッチしている間は、
    /// この指定によらず考慮しない。
    GrabFaceHmd(bool),
    /// グラブ基準を、パネルの現在のサイズに対する位置（中心から右・上へ、幅と高さに対する割合）へ付け替え、今の基準（無ければ
    /// 中心）のあった所に新しい基準が来るようにパネルを動かす（`Overlay::move_grab_anchor_across`）。コンテンツを再構築して基準点
    /// （キーボードのホームポジション）が動いたときに使う。手でサイズを変更した後でも、コンテンツの同じ点を指す。
    MoveGrabAnchorAcross(Vec2),
    /// このパネルのイン・アウトアニメーションを有効化・無効化する。
    Animated(bool),
    /// このパネルが表示されている間、空間全体を暗くする（`Overlay::set_veil`）。
    Veil(bool),
    /// 子が開いているときと同じ暗さにする（`Overlay::set_dimmed`。入力は止めない）。案内（`ui::tour`）が、対象でないパネルを暗くする。
    Dim(bool),
    /// 子の、親から見た姿勢を変え、今の位置から滑らかに遷移させる（`Overlay::set_offset`。等倍設計値）。
    Offset(Pose),
    /// ナビゲーションバーを、指していなくても消さずに表示しておく（`Overlay::set_stay_awake`）。案内がバーのボタンを
    /// 説明している間。
    StayAwake(bool),
    /// 距離によらず最高の精細さ（LOD0）で描画する（[`Kernel::panel_lod`]）。チュートリアルの案内パネルのように、常に
    /// 読ませたいもの。
    FullDetail(bool),
    /// レーザーを透過させる（`Overlay::set_pass_through`。視界の端に配置する表示専用のパネル向け）。
    PassThrough(bool),
    /// 上端からこの高さ（px）まで、レーザーを素通りさせる（`Overlay::set_open_top`。コンテンツの高さだけが変わるパネル向け）。
    OpenTop(f32),
    /// レーザーが交差するのを、面に内接する円（楕円）の中で、半径の比がこの値以上の所だけにする（`Overlay::set_round`。
    /// 円の周りにボタンを並べるパネルのように、角や中央に何も描かないもの向け）。`None` で解除する。
    Round(Option<f32>),
    /// コンテンツの入力を止める（`Overlay::set_input_blocked`。レーザーは指し、グラブ・角のリサイズ操作はできる）。
    BlockInput(bool),
    /// 表示・非表示の遷移を不透明度のみで行う（`Overlay::set_fade_only`。アニメーションはパネル自身が描画する）。
    FadeOnly(bool),
    Close,
    /// 非表示・再表示を切り替える（`Overlay::set_hidden`。閉じずにビュー・ミラーリング・音声を維持する）。
    Hide(bool),
    /// その手のレーザーを描画するパネルにする（交差判定の対象外となり、配置はオーバーレイ層が決定する）。
    Pointer(Hand, Pointer),
    /// 解像度（UI の論理ピクセル）を変更する。1m あたりのピクセル数を維持するため VR 上のサイズも変化する。
    Resize(u32, u32),
    /// 現在の縦横比のまま、VR 上の高さだけを揃える。
    FitHeight(f32),
    /// 今の頭から見た相対姿勢（`ui::PanelSpec::in_view` と同じく頭の傾きは無視）へ再配置する。アタッチは解除する。
    /// 姿勢は等倍設計値で、グラブ基準があれば基準がその位置に来る（`Overlay::place`）。
    Place(Pose),
    /// [`PanelCommand::Place`] と同じ位置へ、今の位置から滑らかに遷移させる（`Overlay::move_to`）。
    MoveTo(Pose),
    /// このパネルとぶつかる独立したパネルを、奥へ滑らかに押し出す（`Overlay::make_room`）。値は、ぶつかるとみなす奥行きの間
    /// であり、押した後に空ける間でもある（m。等倍設計値）。
    MakeRoom(f32),
    /// 親子関係を設定する（`None` で独立）。子は親に追従し、子が開いている間の親は暗くなって入力を受けない。
    Parent(Option<Parent>),
    /// このパネルを、その持ち主のナビゲーションバーにする（持ち主の下端に付き、頭から見たサイズを保つ）。
    NavBar(PanelId),
    /// デスクトップのミラーリングを開始・停止する。第2引数は取得の上限 FPS（1〜240）。
    Stream(Option<desktop::Source>, u32),
    /// ミラーリング中のウィンドウを OS 上で前面化してフォーカスする（OS のキーボード・マウス操作が届くようにする）。
    /// ウィンドウミラーリングの開始時はカーネルが自動的に前面化するため、非表示にしていたミラーリングを再表示する場合などに使用する。
    FocusSource,
    /// ミラーリング中のウィンドウを OS 上で最小化する。
    MinimizeSource,
    /// ミラーリング中のウィンドウを閉じるようアプリに要求し、閉じたらパネルも閉じる（ナビゲーションバーの閉じるボタン）。要求できない
    /// ミラーリング（[`desktop::Capabilities::close`] が無い、未開始、前に要求しても閉じなかった）は、パネルのみを閉じる。
    CloseSource,
    /// その手のレーザーを、トリガーを離すまで描画しない（スライダーのつまみをドラッグしている間）。
    HideLaser(Hand),
    /// その手のコントローラーを1回振動させる（どのパネルから送っても同じ）。
    Vibrate(Hand, vr::Haptic),
    /// このパネルのスピーカーで音声を再生する（`true` でループ再生）。読み込みは別スレッドで行い、複数同時に再生できる。
    Play(audio::Sound, bool),
    /// このパネルの中の点（パネルのピクセル、左上原点）から一度だけ音声を再生する。キーボードのキーのように、押した位置から聞こえる。
    /// `pitch` は速さ（1 = そのまま。上げると高く短くなる）、`volume` は音量（1 = そのまま、0 = 無音）。
    PlayAt {
        sound: audio::Sound,
        at: Vec2,
        pitch: f32,
        volume: f32,
    },
    /// 空間の点 `position` から一度だけ鳴らす。
    PlayAtPoint {
        sound: audio::Sound,
        position: vr::Vec3,
        pitch: f32,
        volume: f32,
    },
    /// このパネルを閉じるときにパネルの中央から一度再生する音声。閉じた後も再生終了までその位置から聞こえる。
    CloseSound(audio::Sound),
    /// このパネルで再生中の音声をすべて停止する。
    StopAudio,
    /// このパネルの音声を配置位置から聞こえるようにする（既定）。`false` でステレオのまま再生する。
    Spatial(bool),
    /// このパネルのスピーカーをモノラル・ステレオのどちらで再生するか（既定は音声に合わせる）。
    SpeakerLayout(audio::Layout),
    /// 仮想キーボードの一操作を OS の前面アプリへ送信する（このパネルが OS 操作用パネルの場合）。
    TypeToOs {
        stroke: subsystems::keyboard::Stroke,
        layout: subsystems::keyboard::Layout,
    },
    /// 変換中の文字列か確定した文字列を、OS で選択中の入力欄へ出す（このパネルが OS 操作用パネルの場合）。
    /// [`PanelCommand::TypeToOs`] と、送った順に届く。
    ComposeToOs(subsystems::ime::desktop::Command),
}

/// 上位層（ビュー）からシステムへの要求。どのパネルにも属さない操作で、[`Kernel::request`] が処理する
/// （パネルへの操作は [`PanelCommand`]、全体設定の変更は [`Setting`]）。
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// 再生中のメディアを操作する（再生・一時停止・曲送り・シーク・アプリを前に出す。[`Readout::media`]）。
    /// 操作を決めたときのセッションから替わっていれば、操作は届かない（[`subsystems::media::Media::send`]）。
    Media(subsystems::media::Session, subsystems::media::Command),
    /// OS の通知 `id` の本文（`action` が `None`）か `action` 番目のボタンを押したことを、アプリへ届ける
    /// （[`Readout::notifications`]。届けた通知は OS の通知センターからも消える）。URL を開くものは画面が開く。
    Notification { id: u32, action: Option<usize> },
    /// OS に通知を出す（デバッグのテスト用。`Notifications::send`）。
    SendNotification(subsystems::notifications::Outgoing),
    /// 通知をアクションなしで消去する（OS の通知センターから削除する。`Notifications::remove`）。
    RemoveNotification(u32),
    /// 入力欄に打った文字を変換する。結果は [`Kernel::take_ime_events`] で受け取る。
    Ime(subsystems::ime::Command),
    /// 変換した文字を OS の入力欄へ出すコンポーネントを調べる、接続する、切断する。結果は [`Kernel::take_desktop_ime_events`] で受け取る。
    /// 入力欄へ出すのは [`PanelCommand::ComposeToOs`]。
    DesktopIme(subsystems::ime::desktop::Command),
}

/// アプリ全体の設定の変更（[`Kernel::set`]）。パネルを問わず効き、`PointerMode` と `AutoLaunch` 以外は設定ファイルへ書き戻される
/// （起動時の設定の場合のみ。テスト用のカーネルは書かない）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Setting {
    // 設定ファイルに書かない値
    /// ランタイムの起動と同時に開くか（`VrBackend::set_auto_launch`）。値はランタイムが持つので設定ファイルには書かない。
    AutoLaunch(bool),
    // `[input]`
    /// コントローラーを持たない手の調整値（`[input.hand]`）。範囲の外の値は範囲に収める。
    Hand(subsystems::input::HandTuning),
    // `[desktop]`
    /// ミラーリングの取得の上限 FPS（`desktop.frame_rate`。1〜240に収める）。動作中のミラーリングもこの FPS で再開する。
    MirrorFrameRate(u32),
    /// Windows のモニターのキャプチャー方式。動作中のモニターにも反映する。
    MonitorCapture(desktop::MonitorCapture),
    // `[overlay]`
    /// UI スケール: パネルの VR 上の大きさの倍率（`overlay.ui_scale`。範囲に収め、刻みに丸める）。開いているパネルもその場で変わる。
    UiScale(f32),
    /// レーザーの手ブレ抑えの強さ（0 = 抑えない 〜 `overlay::POINTER_SMOOTHING_MAX`。`overlay.pointer_smoothing`）。
    PointerSmoothing(f32),
    /// 手ブレ抑えを緩める角度（度。`overlay.pointer_release_deg`）。
    PointerRelease(f32),
    /// レーザーの見える長さ（m。`overlay.laser_length`）。
    LaserLength(f32),
    /// ポインターサイズの倍率（`overlay.cursor_scale`。範囲に収め、刻みに丸める）。
    CursorScale(f32),
    /// レーザーがパネルを指している手の、ゲームへの入力をブロックするか（`overlay.block_input`）。ダッシュボード表示中は常に
    /// 両手ともブロックする。
    BlockInput(bool),
    /// 背景の暗幕（[`overlay::Overlay::set_veil`]）の濃さ（`overlay.veil_opacity`）。0で暗くせず、1で真っ黒になる。範囲に収め、刻みに丸める。
    /// 表示中に変更した場合も即座に反映される。
    VeilOpacity(f32),
    /// 手首の時計を見ているとみなす角度（度。`overlay.gaze_angle_deg`）。頭の正面から時計までの角度がこれより小さいと、
    /// 見ている（[`PanelStatus::gazed`]）。範囲に収め、刻みに丸める。
    GazeAngle(f32),
    /// UI の明るさ（`overlay.brightness`）: 全パネルの色に掛ける倍率。1でそのまま、[`BRIGHTNESS_MIN`] まで暗くできる。
    /// 範囲に収め、刻み（[`BRIGHTNESS_STEP`]）に丸める。開いているパネルもその場で変わる。
    Brightness(f32),
    /// UI の明るさを試しに掛ける（[`Setting::Brightness`] と同じく収めて全パネルに掛けるが、設定ファイルには書き戻さない）。
    /// 明るさのダイアログで、確定前のプレビュー表示に使う。確定しないまま終了しても、次の起動では保存済みの値に戻る。
    BrightnessPreview(f32),
    // `[kernel]`
    /// 利き手（`kernel.dominant_hand`）。カーネルは値を保持するのみで、パネルの配置は変更しない（解釈は左右で動作が変わる側が行う）。
    DominantHand(DominantHand),
    /// レーザーのエミュレート方式（`kernel.pointer_mode`）。設定ファイルへは書き戻さない。
    PointerMode(PointerMode),
    /// 距離 LOD の品質（`kernel.lod_quality`）。
    LodQuality(LodQuality),
}

/// 画面が読む、カーネルの今の状態（[`Kernel::readout`]）。
#[derive(Debug, Clone, Default)]
pub struct Readout {
    /// 最後の tick で骨格が取れていた手（骨格トラッキング入力）。
    pub hands: Vec<vr::HandSkeleton>,
    /// 最後の tick の HMD の姿勢。
    pub hmd: Pose,
    /// 最後の tick の手ごとの入力の状態（[`Kernel::controllers`]）。
    pub controllers: Vec<ControllerState>,
    /// 最後の tick で電池の残量を申告していたデバイス。
    pub batteries: Vec<vr::Battery>,
    /// 再生中（一時停止中も含む）のメディア。何も再生していなければ `None`。読み込みは別スレッドで、最後に読んだもの。
    pub media: Option<Arc<subsystems::media::NowPlaying>>,
    /// 起動してから届いた OS の通知（通知センターに残っているもの。届いた順）。読み込みは別スレッドで、最後に読んだもの。
    pub notifications: Arc<[Arc<subsystems::notifications::Notification>]>,
    /// 両目に映る範囲（ランタイムが教えてくれなければ `None`）。頭に付けて視野の端に出すもの（HUD）は、これを
    /// [`vr::Fov::safe`] に通した範囲に置く。
    pub fov: Option<vr::Fov>,
    /// 空間の長方形（[`overlay::Snapshot`]）を写し取っている途中か。
    pub capture_pending: bool,
    /// このランタイムで、空間の長方形の中を写し取れるか。
    pub capture_available: bool,
}

/// アプリ全体の設定の今の値（[`Kernel::settings`]）。ビューの表示用。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    // 設定ファイルに書かない値
    /// ランタイムの起動と同時に開くか。切り替えられないランタイム（OpenVR 以外）は `None`。
    pub auto_launch: Option<bool>,
    // `[input]`
    pub hand: subsystems::input::HandTuning,
    // `[desktop]`
    pub mirror_frame_rate: u32,
    pub monitor_capture: desktop::MonitorCapture,
    // `[overlay]`
    /// UI スケール（パネルの大きさの倍率。等倍 = 1）。
    pub ui_scale: f32,
    pub pointer_smoothing: f32,
    pub pointer_release_deg: f32,
    pub laser_length: f32,
    /// ポインターサイズの倍率（等倍 = 1）。
    pub cursor_scale: f32,
    pub block_input: bool,
    /// 背景の暗幕の濃さ（黒の不透明度、0〜1）。
    pub veil_opacity: f32,
    /// 手首の時計を見ているとみなす角度（度）。
    pub gaze_angle_deg: f32,
    /// UI の明るさ（1 = そのまま）。
    pub brightness: f32,
    // `[kernel]`
    pub dominant_hand: DominantHand,
    pub pointer_mode: PointerMode,
    pub lod_quality: LodQuality,
    // 設定ではなく、カーネルの今の状態
    /// ロックダウン中か（[`Kernel::lockdown`]）。シェル（ダッシュボードなど）はこれを見て、開閉を控える。
    pub lockdown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_launch: None,
            hand: Default::default(),
            mirror_frame_rate: desktop::DEFAULT_FRAME_RATE,
            monitor_capture: desktop::MonitorCapture::default(),
            ui_scale: 1.0,
            pointer_smoothing: Default::default(),
            pointer_release_deg: Default::default(),
            laser_length: Default::default(),
            cursor_scale: 1.0,
            block_input: true,
            veil_opacity: overlay::VEIL,
            gaze_angle_deg: overlay::GAZE_ANGLE_DEG,
            brightness: 1.0,
            dominant_hand: Default::default(),
            pointer_mode: Default::default(),
            lod_quality: Default::default(),
            lockdown: false,
        }
    }
}

/// パネルの状態。ビューの表示用。全体の設定は [`Settings`]。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PanelStatus {
    pub runtime: Option<Runtime>,
    pub attached: Option<Device>,
    pub locked: bool,
    pub animated: bool,
    /// 見えているトラッカーの ID（アタッチ先の候補）。
    pub trackers: Vec<String>,
    /// メニューボタンを押している。
    pub menu: bool,
    /// ショートカットボタン（左手の X）を2回続けて押した回数（全パネル共通。起動からカウント）。
    /// 押した瞬間を取りこぼさないようカーネルが毎 tick カウントし、何をするかは画面が決める（`wrist` はダッシュボードを開く・閉じる）。
    pub double_press: u32,
    /// ショートカットのボタン（骨格だけの手では親指と小指）を押し始めた時刻。押していなければ `None`。何秒で何をするかは
    /// 画面が決める。2回押しが成立した押下は、押し続けても長押しに数えないので `None` のままにする。
    pub shortcut_since: Option<Instant>,
    /// どのパネルにも当たっていない所でトリガーを押した回数（全パネル共通。起動からカウント）。何をするかは画面が決める
    /// （ダッシュボードは出ていれば隠す）。
    pub outside_press: u32,
    /// パネルをグラブしている。
    pub grabbed: bool,
    /// グラブしている手。両手でグラブしていれば、どちらか一方。
    pub grabbed_by: Option<Hand>,
    /// 閉じられた。
    pub closed: bool,
    /// 隠している（[`PanelCommand::Hide`]）。
    pub hidden: bool,
    /// 描画解像度の段階（[`Kernel::panel_lod`]）。
    pub lod: u8,
    /// 親パネル（このパネルが子のとき）。
    pub parent: Option<PanelId>,
    /// レーザーが指している（`Overlay::pointed`。ナビゲーションバーは持ち主を指していても）。
    pub pointed: bool,
    /// 見ている（`Overlay::gazed`。頭の正面に近く、面がこちらを向いている。手首の時計を見る構え）。
    pub gazed: bool,
    pub desktop: Option<desktop::Status>,
    /// ミラーリング中なら、直近1秒の統計（最初の1秒は `None`）。
    pub desktop_stats: Option<DesktopStats>,
    /// このパネルのスピーカー。
    pub audio: AudioStatus,
    /// 角の線（[`Pointer::Corner`]）の場合、その手で角をグラブしてサイズ変更中か（`Overlay::corner_held`）。
    pub corner_held: bool,
}

/// 中枢。本番は `Kernel`（= `Kernel<Box<dyn VrBackend>>`）、テストは具象のバックエンド（モック等）を持てる。
pub struct Kernel<B: VrBackend = Box<dyn VrBackend>> {
    pub config: Config,
    /// テストがモックを直接操作するために公開している。本番コードはメソッド経由で使用する。
    pub subsystems: Subsystems<B>,
    overlay: Overlay,
    /// 写し取った結果（[`Self::take_captures`]）。
    captures: Vec<Capture>,
    readback: Option<std::sync::mpsc::Receiver<Capture>>,
    pending_capture: Option<(overlay::Area, bool)>,
    timing: TickTiming,
    pointer_mode: PointerMode,
    /// テーマの変更を書き戻す設定ファイル。`boot` のみが設定する（テスト用のカーネルは実ファイルに触れない）。
    config_store: Option<config::Store>,
    /// 進めたフレームの数（[`Self::panel_frame_due`]）。
    frame: u64,
    /// パネルごとの LOD（[`Self::panel_lod`]）。tick ごとに前の値から決める。
    lods: Vec<u8>,
    desktop_panels: std::collections::HashMap<PanelId, desktop_panels::DesktopPanel>,
    /// ミラーリング中の画面へ送ったクリック（[`Self::take_desktop_presses`]）。
    desktop_presses: Vec<(PanelId, Hand)>,
    /// ミラーリングに差し込まれたジェスチャー。
    stream_gestures: StreamGestures,
    /// 音声を再生・設定したパネルのスピーカー。
    speakers: std::collections::HashMap<PanelId, audio_panels::SpeakerConfig>,
    /// パネルごとの、次に使う点の音のスピーカー（[`PanelCommand::PlayAt`]）。
    point_slots: std::collections::HashMap<PanelId, u64>,
    /// 閉じるときに再生する音声（[`PanelCommand::CloseSound`]）。
    close_sounds: std::collections::HashMap<PanelId, audio::Sound>,
    /// 全体設定によらないポインターの方式（[`PanelCommand::PointerMode`]）。
    pointer_modes: std::collections::HashMap<PanelId, PointerMode>,
    /// 右・中クリックを受け取るパネル（[`PanelCommand::MouseButtons`]）。
    mouse_buttons: std::collections::BTreeSet<PanelId>,
    /// ロックダウンを取っているパネル（[`PanelCommand::Lockdown`]）。
    lockdown_holders: std::collections::BTreeSet<PanelId>,
    /// 距離によらず LOD0 で描くパネル（[`PanelCommand::FullDetail`]）。
    full_detail: std::collections::BTreeSet<PanelId>,
    /// ショートカットボタンの二回連続押し（[`PanelStatus::double_press`]）。
    shortcut: DoublePress,
    /// ランタイムが数えた二回押しの合計（[`vr::DOUBLE_PRESS_INPUT`]。ボタンの押下から数えたものと重なる分は除く）。
    runtime_double_press: u32,
    /// ボタンの押下から最後に二回押しを数えた時刻と、ランタイムが数えた二回押しを最後に受け取った時刻。同じ操作を両方で
    /// 数えないために使う。
    last_double: (Option<Instant>, Option<Instant>),
    /// 骨格だけの手のショートカット（親指と小指）の二回押し。ボタンと同じく [`PanelStatus::double_press`] に数える。
    /// ボタンとは別に数え、ボタンを一回押してから手で一回つまんでも二回押しにしない。
    hand_shortcut: DoublePress,
    /// ショートカットの長押し（[`PanelStatus::shortcut_since`]）。
    shortcut_hold: Hold,
    /// OS の前面アプリのキーボードの監視と入力（[`Kernel::os_keyboard`]。使用開始まで初期化しない）。
    os_keyboard: Option<os::keyboard::Watcher>,
    /// ミラーリング中のウィンドウが前面化するのを待つ OS への入力（[`os_keyboard::PendingKey`]）。
    pending_os_input: Vec<os_keyboard::PendingKey>,
    /// 次の [`Kernel::tick`] から、待機中の変換した文字を出し終えた後に送る（[`Request::DesktopIme`]）。
    pending_desktop_ime: Vec<subsystems::ime::desktop::Command>,
    /// OS キーボードのキーの宛先の側（[`os_keyboard::aim`] で調べる。テストでは差し替える）。
    desktop_ime_aim: fn() -> subsystems::ime::desktop::Aim,
    /// OS 側のコンポーネントへ最後に通知した側。
    desktop_ime_aimed: subsystems::ime::desktop::Aim,
    /// [`Kernel::set_click_modifiers`]。
    click_modifiers: Vec<u16>,
    /// 修飾キーを付けるミラーリングパネル（[`Kernel::set_click_modifiers`]）。
    click_target: PanelId,
    /// [`Kernel::set_click_modifiers`] で修飾キーを変えるたびに増える世代。
    click_generation: u64,
    /// 修飾キーを押せたクリックの世代に1を足した値（0は無し。[`Kernel::click_modifiers_used`]）。ミラーリングのワーカーが書く。
    used_click_generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// 最後の tick の電池（[`Readout::batteries`]）。
    batteries: Vec<vr::Battery>,
    /// 破棄するときに、内蔵コンポジターで動くアプリを終了させるか（[`Drop`]）。`boot` のみが立てる。
    stop_embedded_on_drop: bool,
}

impl<B: VrBackend> Drop for Kernel<B> {
    fn drop(&mut self) {
        if self.stop_embedded_on_drop {
            desktop::shutdown_embedded_apps();
        }
    }
}

/// 二回続けて押したと見なす、押下と次の押下の間隔の上限。SteamVR でも、押下が届けばこの間隔で数える（SteamVR の
/// ダブルタップの判定時間は、アプリから決められない）。
// ponytail: 目分量。間に合わない・一回ずつ押したのに開くなら、この値で調整。
pub const DOUBLE_PRESS: Duration = Duration::from_millis(400);
/// 骨格だけの手のショートカット（親指と小指を付ける）の、二回押しの間隔の上限。指を付け直すのはボタンより遅く、
/// トラッキングの遅れも乗るので、ボタンとは別に決める。
// ponytail: ボタンと同じ値から始める。実機でつまみ直しが間に合わないなら、この値だけを広げる。
pub const HAND_DOUBLE_PRESS: Duration = DOUBLE_PRESS;

/// 押下の立ち上がりを見て、`window` 以内に二回続いたら数える。三回目は次の一回目として数え直す。
#[derive(Debug)]
struct DoublePress {
    window: Duration,
    held: bool,
    first: Option<Instant>,
    count: u32,
}

impl DoublePress {
    fn new(window: Duration) -> Self {
        Self {
            window,
            held: false,
            first: None,
            count: 0,
        }
    }

    fn update(&mut self, held: bool, now: Instant) {
        let pressed = held && !self.held;
        self.held = held;
        if !pressed {
            return;
        }
        let since = self.first.take().map(|t| now.duration_since(t));
        match since {
            Some(d) if d <= self.window => self.count += 1,
            _ => self.first = Some(now),
        }
        logger::debug!("shortcut button pressed", since_first = ?since, count = self.count);
    }
}

/// ショートカットを押し始めた時刻（[`PanelStatus::shortcut_since`]）。二回押しが成立した押下は、離すまで数えない。
#[derive(Debug, Default)]
struct Hold {
    since: Option<Instant>,
    /// 今の押下で二回押しが成立した。
    doubled: bool,
}

impl Hold {
    /// `doubled` は、この tick に二回押しが成立したか。
    fn update(&mut self, held: bool, doubled: bool, now: Instant) {
        if !held {
            *self = Self::default();
            return;
        }
        self.doubled |= doubled;
        self.since = if self.doubled {
            None
        } else {
            Some(self.since.unwrap_or(now))
        };
    }
}

/// LOD の切り替え距離を決めた基準の密度（1m あたりの論理ピクセル。既定のパネル 800px / 0.8m）。
/// 拡大して密度が下がったパネルは、そのぶん近くにあるものとして LOD を決める（見た目の粗さは距離 / 密度で決まる）。
const LOD_PX_PER_M: f32 = 1000.0;
/// LOD を下げる（近づいて解像度を上げる）のは、閾値のこの割合まで近づいてから。
const LOD_HYSTERESIS: f32 = 0.9;

impl Kernel {
    /// ランタイムを選んで起動する。`requested` は `"--novr"` / `"novr"` のような指定（コマンドライン引数から呼び出し側が渡す）。
    /// 指定なしで VR ランタイムが無ければ、`novr_fallback` なら novr で起動する（`novr` フィーチャーがあれば常に使える）、でなければエラー。
    /// 指定したのに繋がらなければエラー。
    pub fn boot(
        requested: Option<&str>,
        config: Config,
        novr_fallback: bool,
    ) -> Result<Self, VrError> {
        if os::app() == os::AppInfo::UNNAMED {
            logger::warn!("the app identity is not set, using the default name");
        }
        let prefer = match requested.map(runtime_name).as_deref() {
            None | Some("") => None,
            Some("novr") => Some(Runtime::NoVr),
            Some("openxr") => Some(Runtime::OpenXr),
            Some("openvr") => Some(Runtime::OpenVr),
            // 読めない指定を「指定なし」として扱うと、VR ランタイムに繋ぎに行って SteamVR を起こしてしまう。
            Some(_) => {
                logger::error!("unknown runtime", requested = requested.unwrap_or_default());
                return Err(VrError::NoRuntime);
            }
        };
        let vr = match vr::connect(prefer, config.vr.emulator_gpu) {
            Ok(b) => b,
            Err(e) if prefer.is_none() && novr_fallback => {
                logger::warn!("failed to connect to VR runtime, starting novr", error = e);
                // `novr` フィーチャーなしのビルドにはエミュレーターが無く、ここで失敗しうる。
                vr::connect(Some(Runtime::NoVr), config.vr.emulator_gpu)?
            }
            Err(e) => {
                logger::error!("failed to connect to VR runtime", runtime = ?prefer, error = e);
                return Err(e);
            }
        };
        let mut kernel = Self::with_backend(vr, config);
        kernel.config_store = config::path().map(config::Store::new);
        kernel.subsystems.start_workers();
        kernel.stop_embedded_on_drop = true;
        // 終了シグナルは終了要求に変える（[`Self::quit_requested`] が拾う）。テスト用のカーネルは登録しない。
        desktop::handle_termination_signals();
        Ok(kernel)
    }
}

/// ランタイムの指定を比べられる形にする（`--NoVr` / `no-vr` / `no_vr` → `novr`）。
fn runtime_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

impl<B: VrBackend> Kernel<B> {
    /// 接続済みのバックエンドで起動する（テスト用。本番は [`Kernel::boot`]）。
    pub fn with_backend(vr: B, config: Config) -> Self {
        // フレームの周期を作る短い待ちが丸められないように。
        os::precise_timers();
        // ゲームが GPU を使い切っていても、パネルの描画とリードバックが後回しにされないように。
        if !os::high_gpu_priority() {
            logger::warn!("cannot raise GPU scheduling priority");
        }
        let mut subsystems = Subsystems::with_backend(vr);
        subsystems.hand = config.input.hand.clamped();
        let mut overlay = Overlay::new();
        let saved = config.overlay.clone();
        let pointer_mode = config.kernel.pointer_mode.unwrap_or_default();
        // タッチではスライドがパネルからはみ出しても続くよう、押している間はポインターをキャプチャーしておく。
        overlay.set_capture(pointer_mode == PointerMode::Touch);
        let mut kernel = Self {
            pointer_mode,
            config_store: None,
            config,
            subsystems,
            overlay,
            captures: Vec::new(),
            readback: None,
            pending_capture: None,
            timing: TickTiming::default(),
            frame: 0,
            lods: Vec::new(),
            desktop_panels: Default::default(),
            desktop_presses: Vec::new(),
            stream_gestures: StreamGestures::default(),
            speakers: Default::default(),
            point_slots: Default::default(),
            close_sounds: Default::default(),
            pointer_modes: Default::default(),
            mouse_buttons: Default::default(),
            lockdown_holders: Default::default(),
            full_detail: Default::default(),
            shortcut: DoublePress::new(DOUBLE_PRESS),
            runtime_double_press: 0,
            last_double: (None, None),
            hand_shortcut: DoublePress::new(HAND_DOUBLE_PRESS),
            shortcut_hold: Hold::default(),
            os_keyboard: None,
            pending_os_input: Vec::new(),
            pending_desktop_ime: Vec::new(),
            desktop_ime_aim: os_keyboard::aim,
            desktop_ime_aimed: Default::default(),
            click_modifiers: Vec::new(),
            click_target: 0,
            click_generation: 0,
            used_click_generation: Default::default(),
            batteries: Vec::new(),
            stop_embedded_on_drop: false,
        };
        // 設定ファイルの値も、画面での変更と同じ経路で反映する（ここではまだ書き込み先が無いので、書き戻さない）。
        let saved = [
            saved.pointer_smoothing.map(Setting::PointerSmoothing),
            saved.pointer_release_deg.map(Setting::PointerRelease),
            saved.laser_length.map(Setting::LaserLength),
            saved.cursor_scale.map(Setting::CursorScale),
            saved.block_input.map(Setting::BlockInput),
            saved.veil_opacity.map(Setting::VeilOpacity),
            saved.gaze_angle_deg.map(Setting::GazeAngle),
            saved.ui_scale.map(Setting::UiScale),
            saved.brightness.map(Setting::Brightness),
        ];
        for setting in saved.into_iter().flatten() {
            kernel.set(setting);
        }
        kernel
    }

    pub fn runtime(&self) -> Runtime {
        self.subsystems.backend.runtime()
    }

    /// レーザーのエミュレート方式。UI がポインターイベントをマウス・タッチのどちらとして流すかを決める。
    pub fn pointer_mode(&self) -> PointerMode {
        self.pointer_mode
    }

    /// `panel` でのレーザーのエミュレート方式（[`PanelCommand::PointerMode`] で決めていなければ全体の設定）。
    pub fn panel_pointer_mode(&self, panel: PanelId) -> PointerMode {
        self.pointer_modes
            .get(&panel)
            .copied()
            .unwrap_or(self.pointer_mode)
    }

    /// `panel` が右・中クリックも受け取るか（[`PanelCommand::MouseButtons`]）。受け取らないパネルでは、どのクリックも
    /// 通常のクリックにする。
    pub fn panel_mouse_buttons(&self, panel: PanelId) -> bool {
        self.mouse_buttons.contains(&panel)
    }

    /// ロックダウン中か: 開いているパネルのどれかがロックダウンを取っている（[`PanelCommand::Lockdown`]）。
    /// 取ったパネルが閉じれば自然に外れる。
    pub fn lockdown(&self) -> bool {
        self.lockdown_holders
            .iter()
            .any(|&p| !self.overlay.panel(p).closed)
    }

    pub fn settings(&self) -> Settings {
        Settings {
            auto_launch: self.subsystems.backend.auto_launch(),
            hand: self.subsystems.hand,
            mirror_frame_rate: self.mirror_frame_rate(),
            monitor_capture: self.config.desktop.monitor_capture,
            ui_scale: self.overlay.scale(),
            pointer_smoothing: self.overlay.pointer_smoothing(),
            pointer_release_deg: self.overlay.pointer_release(),
            laser_length: self.overlay.laser_length(),
            cursor_scale: self.overlay.cursor_scale(),
            block_input: self.overlay.block_input(),
            veil_opacity: self.overlay.veil_opacity(),
            gaze_angle_deg: self.overlay.gaze_angle(),
            brightness: self.overlay.brightness(),
            dominant_hand: self.config.kernel.dominant_hand,
            pointer_mode: self.pointer_mode,
            lod_quality: self.config.kernel.lod_quality,
            lockdown: self.lockdown(),
        }
    }

    /// UI スケール（[`Setting::UiScale`]）。パネルの大きさ（[`Self::add_panel`] など）は等倍のつもりで渡し、これが掛かる。
    pub fn ui_scale(&self) -> f32 {
        self.overlay.scale()
    }

    /// ミラーリングの取得の上限 FPS（設定ファイルの値を1〜240に収めたもの）。
    fn mirror_frame_rate(&self) -> u32 {
        self.config
            .desktop
            .frame_rate
            .unwrap_or(desktop::DEFAULT_FRAME_RATE)
            .clamp(1, desktop::MAX_FRAME_RATE)
    }

    /// カーネルが解釈しない設定ファイルのテーブル（[`config::Config::app`]）。アプリが自身の設定を読み取る。
    pub fn app_config(&self) -> &toml::Table {
        &self.config.app
    }

    /// 設定を書き戻すファイル。起動時の設定を使わないカーネル（テスト用）は `None`。
    pub fn config_path(&self) -> Option<&std::path::Path> {
        self.config_store.as_ref().map(config::Store::path)
    }

    /// カーネルとアプリの設定が共有する書き込み先。
    pub fn config_store(&self) -> Option<&config::Store> {
        self.config_store.as_ref()
    }

    /// 見た目を決める値（動き、パネルの寸法）を反映する（[`overlay::Style`]）。
    pub fn set_style(&mut self, style: overlay::Style) {
        self.overlay.set_style(style);
    }

    /// 全パネルの動きを止める（アプリの設定 `design.reduce_motion` による。カーネルの設定ファイルには書かない）。
    pub fn set_reduced_motion(&mut self, on: bool) {
        self.overlay
            .set_reduced_motion(&mut self.subsystems.backend, on);
    }

    /// アプリ全体の設定を変更する。
    pub fn set(&mut self, setting: Setting) {
        let (table, key, value) = match setting {
            Setting::AutoLaunch(on) => {
                self.subsystems.backend.set_auto_launch(on);
                return;
            }
            Setting::Hand(h) => {
                let h = h.clamped();
                self.subsystems.hand = h;
                self.config.input.hand = h;
                ("input", "hand", config::value(h))
            }
            Setting::MirrorFrameRate(f) => {
                self.config.desktop.frame_rate = Some(f);
                let f = self.mirror_frame_rate();
                self.config.desktop.frame_rate = Some(f);
                self.restart_desktops(None);
                ("desktop", "frame_rate", config::value(f))
            }
            Setting::MonitorCapture(method) => {
                if self.config.desktop.monitor_capture == method {
                    return;
                }
                self.config.desktop.monitor_capture = method;
                if desktop::capabilities().monitor_capture {
                    self.restart_desktops(Some(desktop::SourceKind::Screen));
                }
                ("desktop", "monitor_capture", config::value(method))
            }
            Setting::UiScale(s) => {
                let s = config::UI_SCALE_RANGE.snap(s, 1.0);
                self.overlay.set_scale(&mut self.subsystems.backend, s);
                self.config.overlay.ui_scale = Some(s);
                ("overlay", "ui_scale", config::value(s))
            }
            Setting::PointerSmoothing(s) => {
                self.overlay.set_pointer_smoothing(s);
                let s = self.overlay.pointer_smoothing();
                self.config.overlay.pointer_smoothing = Some(s);
                ("overlay", "pointer_smoothing", config::value(s))
            }
            Setting::PointerRelease(deg) => {
                self.overlay.set_pointer_release(deg);
                let deg = self.overlay.pointer_release();
                self.config.overlay.pointer_release_deg = Some(deg);
                ("overlay", "pointer_release_deg", config::value(deg))
            }
            Setting::LaserLength(l) => {
                self.overlay.set_laser_length(l);
                let l = self.overlay.laser_length();
                self.config.overlay.laser_length = Some(l);
                ("overlay", "laser_length", config::value(l))
            }
            Setting::CursorScale(s) => {
                let s = config::CURSOR_SCALE_RANGE.snap(s, 1.0);
                self.overlay.set_cursor_scale(s);
                self.config.overlay.cursor_scale = Some(s);
                ("overlay", "cursor_scale", config::value(s))
            }
            Setting::BlockInput(b) => {
                self.overlay.set_block_input(b);
                self.config.overlay.block_input = Some(b);
                ("overlay", "block_input", config::value(b))
            }
            Setting::VeilOpacity(d) => {
                let d = config::VEIL_OPACITY_RANGE.snap(d, overlay::VEIL);
                self.overlay.set_veil_opacity(d);
                self.config.overlay.veil_opacity = Some(d);
                ("overlay", "veil_opacity", config::value(d))
            }
            Setting::GazeAngle(deg) => {
                let deg = config::GAZE_ANGLE_RANGE.snap(deg, overlay::GAZE_ANGLE_DEG);
                self.overlay.set_gaze_angle(deg);
                self.config.overlay.gaze_angle_deg = Some(deg);
                ("overlay", "gaze_angle_deg", config::value(deg))
            }
            Setting::Brightness(b) => {
                let b = config::BRIGHTNESS_RANGE.snap(b, 1.0);
                self.overlay.set_brightness(&mut self.subsystems.backend, b);
                self.config.overlay.brightness = Some(b);
                ("overlay", "brightness", config::value(b))
            }
            Setting::BrightnessPreview(b) => {
                let b = config::BRIGHTNESS_RANGE.snap(b, 1.0);
                self.overlay.set_brightness(&mut self.subsystems.backend, b);
                return;
            }
            Setting::DominantHand(h) => {
                self.config.kernel.dominant_hand = h;
                ("kernel", "dominant_hand", config::value(h))
            }
            Setting::PointerMode(m) => {
                self.pointer_mode = m;
                self.overlay.set_capture(m == PointerMode::Touch);
                return;
            }
            Setting::LodQuality(q) => {
                self.config.kernel.lod_quality = q;
                ("kernel", "lod_quality", config::value(q))
            }
        };
        if let Some(store) = &self.config_store {
            store.write(table, key, value);
        }
    }

    pub fn add_panel(
        &mut self,
        key: &str,
        pose: Pose,
        size: Vec2,
        resolution: (u32, u32),
    ) -> Result<PanelId, VrError> {
        self.overlay
            .add_panel(&mut self.subsystems.backend, key, pose, size, resolution)
    }

    pub fn panel(&self, id: PanelId) -> &Panel {
        self.overlay.panel(id)
    }

    /// ID が割り当てられていない場合は `None`。閉じたパネルも照会できる。
    pub fn get_panel(&self, id: PanelId) -> Option<&Panel> {
        (id < self.overlay.len()).then(|| self.overlay.panel(id))
    }

    /// `owner` に付いている開いたナビゲーションバー。
    pub fn nav_bar(&self, owner: PanelId) -> Option<PanelId> {
        self.overlay.present_ids().iter().copied().find(|&i| {
            let p = self.overlay.panel(i);
            !p.closed && p.nav_bar_of == Some(owner)
        })
    }

    /// 距離による描画解像度の段階（LOD0〜3）。Mid は 2/4/8m で切り替える（下げるのは [`LOD_HYSTERESIS`] だけ近づいてから）。
    /// 距離は密度で換算する（[`LOD_PX_PER_M`]）。2倍に拡大したパネルは半分の距離として扱う。
    /// [`Self::tick`] で決めた値（まだ tick していないパネルはその場で求める）。
    pub fn panel_lod(&self, id: PanelId) -> u8 {
        self.lods
            .get(id)
            .copied()
            .unwrap_or_else(|| self.lod_for(id, None))
    }

    /// 前の段階 `prev` から、距離で次の段階を決める。境目の前後で行き来しないよう、下げる側は閾値を縮める。
    /// レーザーが指している（操作しようとしている）パネルとポインター（長押しのリングの進みを毎フレーム描く）・ツールチップ、操作マーカー、角の線、最高の精細さを要求された
    /// パネル（[`PanelCommand::FullDetail`]）は、距離によらず LOD0。
    fn lod_for(&self, id: PanelId, prev: Option<u8>) -> u8 {
        if self.overlay.pointed(id)
            || self.full_detail.contains(&id)
            || self.panel(id).pointer.is_some_and(|(_, part)| {
                matches!(
                    part,
                    Pointer::Cursor | Pointer::Tooltip | Pointer::Mark | Pointer::Corner
                )
            })
        {
            return 0;
        }
        let near = match self.config.kernel.lod_quality {
            LodQuality::Off => return 0,
            LodQuality::Low => 1.0,
            LodQuality::Mid => 2.0,
            LodQuality::High => 4.0,
        };
        let p = self.panel(id);
        // ミラーリングの解像度はキャプチャー元で決まるので、見かけの大きさ（横幅 1m を基準）で換算する。
        // ピクセル密度で換算すると、高解像度のモニターは近くで見ていても間引かれる。
        let density = if self.desktop_streaming(id) {
            1.0 / p.size.x
        } else {
            p.resolution.0 as f32 / p.size.x / LOD_PX_PER_M
        };
        let distance = p.pose.position.distance(self.hmd().position) * density;
        let count = |scale: f32| {
            [near, near * 2.0, near * 4.0]
                .into_iter()
                .filter(|&threshold| distance >= threshold * scale)
                .count() as u8
        };
        let (up, down) = (count(1.0), count(LOD_HYSTERESIS));
        match prev {
            // 上げるのは閾値ちょうどで、下げるのは縮めた閾値を割ってから。
            Some(prev) => prev.clamp(up, down),
            None => up,
        }
    }

    /// このフレームでパネルを再描画してよいか。LOD0 は毎フレーム、LOD `n` は `2^n` フレームに1回。
    /// パネルごとにずらし、間引いたパネルの再描画が同じフレームに重ならないようにする。
    pub fn panel_frame_due(&self, id: PanelId) -> bool {
        (self.frame + id as u64).is_multiple_of(1 << self.panel_lod(id))
    }

    /// ショートカットの二回押しの合計（[`PanelStatus::double_press`]）。
    fn double_press(&self) -> u32 {
        self.shortcut.count + self.hand_shortcut.count + self.runtime_double_press
    }

    /// 1フレーム進める。ランタイムを `poll` し、パネルの追従・グラブ移動とレーザーの交差判定を行って UI イベントを返す。
    pub fn tick(&mut self) -> Vec<UiEvent> {
        let t = Instant::now();
        self.frame += 1;
        let frame = self.subsystems.poll();
        let polled = Instant::now();
        self.poll_desktop();
        self.flush_os_input();
        self.flush_desktop_ime();
        // ボタン（左手の X）と骨格だけの手（向きが分かる）は、別々に二回押しを数える。
        let held = |hand: bool| {
            frame
                .controllers
                .iter()
                .any(|c| c.shortcut_hold && c.facing.is_some() == hand)
        };
        let before = self.double_press();
        // SteamVR は、押下と、バインドが数えた2回押しの両方を出す。ユーザーがバインドを変えて押下が届かないこともあるので
        // 両方を見て、先に数えた方だけを採る。
        let recent = |t: Option<Instant>| t.is_some_and(|t| polled - t <= DOUBLE_PRESS);
        let count = self.shortcut.count;
        self.shortcut.update(held(false), polled);
        if self.shortcut.count != count {
            if recent(self.last_double.1) {
                self.shortcut.count = count;
            } else {
                self.last_double.0 = Some(polled);
            }
        }
        let pulses = frame.controllers.iter().filter(|c| c.double_press).count() as u32;
        if pulses > 0 && !recent(self.last_double.0) {
            self.runtime_double_press += pulses;
            self.last_double.1 = Some(polled);
        }
        self.hand_shortcut.update(held(true), polled);
        let doubled = self.double_press() != before;
        let holding = frame.controllers.iter().any(|c| c.shortcut_hold);
        self.shortcut_hold.update(holding, doubled, polled);
        self.batteries.clone_from(&frame.batteries);
        let (available, busy) = (self.capture_available(), self.capture_pending());
        let snapshot = self.overlay.snapshot_mut();
        (snapshot.available, snapshot.busy) = (available, busy);
        let hmd_lost = frame.hmd_lost;
        let mut events = self.overlay.tick_frame(&mut self.subsystems.backend, frame);
        self.step_capture(hmd_lost);
        self.route_desktop(&mut events);
        self.update_audio();
        // 段階が変わるとパネルの再描画・描画先とランタイムのテクスチャーの再生成が走るので、境目で行き来させない。
        let old_len = self.lods.len();
        self.lods.resize(self.overlay.len(), 0);
        for &id in self.overlay.present_ids() {
            if !self.overlay.panel(id).closed {
                let prev = (id < old_len).then_some(self.lods[id]);
                self.lods[id] = self.lod_for(id, prev);
            }
        }
        self.timing = TickTiming {
            poll: polled - t,
            overlay: polled.elapsed(),
            compositor: self.subsystems.backend.compositor_time(),
        };
        events
    }

    /// 最後の [`tick`](Self::tick) の内訳（プロファイラー用）。
    pub fn timing(&self) -> TickTiming {
        self.timing
    }

    /// フレームの周期が決まっていれば（novr）その長さ。プロファイラーがドロップを数える基準に使う。
    pub fn frame_interval(&self) -> Option<Duration> {
        self.subsystems.backend.frame_interval()
    }

    /// 画面の表示周期。分からなければ `None`。
    pub fn display_interval(&self) -> Option<Duration> {
        self.subsystems.backend.display_interval()
    }

    /// `hand` が押している間のポインターのキャプチャーを外す（タッチの長押しでドラッグになったとき。ほかのパネルへ運べるように）。
    pub fn release_capture(&mut self, hand: Hand) {
        self.overlay.release_capture(hand);
    }

    /// パネルが見えているか（ほかのパネルに隠れていない・視野の中）。ランタイムが直前の合成から教えてくれればそれ（novr）、
    /// 無ければ頭の向きと視野で見積もる。見えないパネルの再描画を省略する（カリング）のに使う。
    pub fn panel_seen(&self, panel: PanelId) -> bool {
        let p = self.overlay.panel(panel);
        !p.closed
            && self
                .subsystems
                .backend
                .overlay_seen(p.overlay_id())
                .unwrap_or_else(|| self.overlay.in_view(panel))
    }

    /// 再表示したパネルが、表示前に新しい画像を待っている（[`overlay::Panel::awaiting`]）。待っている間は、
    /// 前と同じ画像でも送る。
    pub fn panel_awaiting(&self, panel: PanelId) -> bool {
        self.overlay.panel(panel).awaiting.is_some()
    }

    /// ランタイムが同時に出せるオーバーレイの数の上限（[`VrBackend::max_overlays`]）。
    pub fn max_overlays(&self) -> Option<usize> {
        self.subsystems.backend.max_overlays()
    }

    /// アプリが差し込む操作（[`overlay::Gesture`]）。
    pub fn gestures_mut(&mut self) -> &mut overlay::Gestures {
        self.overlay.gestures_mut()
    }

    /// 空間の長方形の中を写し取れるか（[`overlay::Snapshot`]）。
    fn capture_available(&self) -> bool {
        // OpenXR は撮影のたびに接続を読み出し側へ渡す。再接続を待つ間も
        // 読み出し中の結果を捨てないようにする。
        self.readback.is_some() || self.subsystems.backend.can_mirror()
    }

    /// 前回から、写し取った結果（古い順）。
    pub fn take_captures(&mut self) -> Vec<Capture> {
        std::mem::take(&mut self.captures)
    }

    fn capture_pending(&self) -> bool {
        self.pending_capture.is_some() || self.readback.is_some()
    }

    // ジェスチャーのリクエスト（[`overlay::Snapshot`]）に従って写し取る。`prepare` の間にミラーの更新を始める。長方形が決まったら、
    // UI を隠して合成の更新を待ち、その長方形を読み出し時の頭の姿勢で投影する。
    fn step_capture(&mut self, hmd_lost: bool) {
        let snapshot = self.overlay.snapshot_mut();
        let (prepare, released) = (snapshot.prepare, snapshot.area.take());
        if !snapshot.wanted {
            self.subsystems.backend.hide_for_capture(false);
            self.readback = None;
            self.pending_capture = None;
            self.subsystems.backend.prepare_mirror(false);
            return;
        }
        if let Some(rx) = &self.readback {
            use std::sync::mpsc::TryRecvError;
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self
                    .captures
                    .push(Capture::Failed("mirror worker stopped".into())),
                Ok(image) => self.captures.push(image),
            }
            self.readback = None;
            return;
        }
        if self.pending_capture.is_none() {
            self.subsystems
                .backend
                .prepare_mirror(prepare || released.is_some());
            if released.is_some() {
                self.subsystems.backend.hide_for_capture(true);
            }
            self.pending_capture = released.map(|area| (area, false));
            return;
        }
        if let Some((_, ready @ false)) = &mut self.pending_capture {
            *ready = true;
            return;
        }
        if let Some((area, _)) = self.pending_capture.take() {
            let backend = &mut self.subsystems.backend;
            // 頭の姿勢が無ければ、長方形が画像のどこに当たるか分からない。
            let read = if hmd_lost {
                Err(Capture::Failed("the headset is not tracked".into()))
            } else {
                capture::begin(backend, self.overlay.hmd(), &area.corners())
            };
            // GPU へのコピー指示後は読み出しを待たずにスピナーを含む UI を戻す。
            backend.hide_for_capture(false);
            match read {
                Ok(rx) => {
                    self.overlay.snapshot_mut().taken = true;
                    self.readback = Some(rx);
                }
                Err(error) => self.captures.push(error),
            }
        }
    }

    /// 画面が読む、今の状態（[`Readout`]）。
    pub fn readout(&self) -> Readout {
        Readout {
            hands: self.overlay.hands().to_vec(),
            hmd: self.hmd(),
            controllers: self.controllers().to_vec(),
            batteries: self.batteries.clone(),
            media: self.subsystems.media.as_ref().and_then(|m| m.now()),
            notifications: self
                .subsystems
                .notifications
                .as_ref()
                .map_or_else(|| Arc::from([]), |n| n.now()),
            fov: self.subsystems.backend.fov(),
            capture_pending: self.capture_pending(),
            capture_available: self.capture_available(),
        }
    }

    /// 最後の tick の HMD の姿勢。
    pub fn hmd(&self) -> Pose {
        self.overlay.hmd()
    }

    /// OS の通知の監視を差し替える（`boot` は OS の監視を初期化する。E2E は固定一覧 `Notifications::fixed`）。
    pub fn set_notifications(&mut self, notifications: subsystems::notifications::Notifications) {
        self.subsystems.notifications = Some(notifications);
    }

    /// 再生中のメディアの監視を差し替える（`boot` は OS の監視を初期化する。サンプル・テスト用は固定状態 `Media::fixed`）。
    pub fn set_media(&mut self, media: subsystems::media::Media) {
        self.subsystems.media = Some(media);
    }

    /// 変換の結果（[`Request::Ime`] への返答。届いた順）。受け取ると空になる。
    pub fn take_ime_events(&mut self) -> Vec<subsystems::ime::Event> {
        self.subsystems
            .ime
            .as_ref()
            .map_or_else(Vec::new, |ime| ime.take_events())
    }

    /// 文字の変換を差し替える（`boot` は OS の変換エンジンを使う。E2E・サンプル用は `Ime::fixed`）。
    pub fn set_ime(&mut self, ime: subsystems::ime::Ime) {
        self.subsystems.ime = Some(ime);
    }

    /// OS の入力欄へ出す部品の状態と、入力欄の変化（届いた順）。受け取ると空になる。
    pub fn take_desktop_ime_events(&mut self) -> Vec<subsystems::ime::desktop::Event> {
        let desktop = self.subsystems.desktop_ime.as_ref();
        desktop.map_or_else(Vec::new, |d| d.take_events())
    }

    /// OS の入力欄へ出す部品を差し替える（`boot` は OS のものを使う。テスト用は `Desktop::fixed`）。
    pub fn set_desktop_ime(&mut self, desktop: subsystems::ime::desktop::Desktop) {
        self.subsystems.desktop_ime = Some(desktop);
    }

    /// `panel` そのものをレーザーで指している手（[`Overlay::pointing_hands`]）。
    pub fn pointing_hands(&self, panel: PanelId) -> Vec<Hand> {
        self.overlay.pointing_hands(panel)
    }

    /// 掴んで取り外した（`false`）・ドッキングした（`true`）画面（[`Overlay::take_dock_changes`]）。受け取ると空になる。
    pub fn take_dock_changes(&mut self) -> Vec<(PanelId, bool)> {
        self.overlay.take_dock_changes()
    }

    /// 前回の呼び出しから後に、ミラーリング中の画面へ送ったクリックの、パネルと手。この入力は画面（ビュー）には届かない。
    pub fn take_desktop_presses(&mut self) -> Vec<(PanelId, Hand)> {
        std::mem::take(&mut self.desktop_presses)
    }

    /// ドッキング音を鳴らすパネル（[`Overlay::take_dock_snaps`]）。グラブしたままスロットから抜けた（`false`）・吸着した（`true`）
    /// ときと、表示中の独立パネルか手に持ったパネルをグラブせずにドッキングした（`true`）とき。取り出すと空になる。
    pub fn take_dock_snaps(&mut self) -> Vec<(PanelId, bool)> {
        self.overlay.take_dock_snaps()
    }

    /// 最後の tick の手ごとの入力の状態（骨格だけの手は判定に使った値 `metrics` 付き）。
    pub fn controllers(&self) -> &[ControllerState] {
        self.overlay.controllers()
    }

    /// `hand` のツールチップをカーソルの上下どちらに出すか（`Overlay::tooltip_anchor`）。
    pub fn tooltip_anchor(&self, hand: Hand) -> Anchor {
        self.overlay.tooltip_anchor(hand)
    }

    /// `hand` でドラッグしている間、その見た目を幅 `width_m` で出す（`Overlay::set_drag`）。`None` で隠す。
    pub fn set_drag(&mut self, hand: Hand, width_m: Option<f32>) {
        self.overlay.set_drag(hand, width_m)
    }

    /// ランタイムが終了を求めている（SteamVR の終了など）か、終了シグナルを受けた。呼び出し側はループを抜ける。
    pub fn quit_requested(&self) -> bool {
        self.overlay.quit_requested() || desktop::termination_requested()
    }

    /// パネルの描画結果（RGBA8）をランタイムへ送る。
    pub fn submit(&mut self, panel: PanelId, width: u32, height: u32, rgba: &[u8]) {
        if self.desktop_streaming(panel) {
            return;
        }
        self.overlay
            .submit(&mut self.subsystems.backend, panel, width, height, rgba)
    }

    /// パネルの描画結果を、CPU へリードバックせずに渡せる GPU（[`vr::ImportFormats::gpu`]）。
    pub fn shared_adapter(&self) -> Option<vr::GpuId> {
        self.subsystems.backend.import_formats()?.gpu
    }

    /// [`Self::submit`] の、GPU にある画像を渡す版。取り込めなければエラーを返す（呼び出し側はリードバックした画像を送る）。
    pub fn submit_shared(
        &mut self,
        panel: PanelId,
        image: Arc<vr::ExternalImage>,
    ) -> Result<(), VrError> {
        if self.desktop_streaming(panel) {
            return Ok(());
        }
        self.overlay
            .submit_external(&mut self.subsystems.backend, panel, image, false)
    }

    /// `panel` の、GPU にある画像（[`Self::submit_shared`]）をランタイムが取り込めなかった。オーバーレイを再生成したときの
    /// 再送で拒否された場合も含む。リードバックした画像を送るまで続く。
    pub fn shared_refused(&self, panel: PanelId) -> bool {
        !self.desktop_showing(panel) && self.overlay.panel(panel).refused()
    }

    /// システムへの要求を処理する（[`Request`]）。どの要求も各ワーカーへ送信するだけで待機しない。
    pub fn request(&mut self, request: Request) {
        match request {
            Request::Media(session, command) => {
                if let Some(media) = &self.subsystems.media {
                    media.send(session, command);
                }
            }
            Request::Notification { id, action } => {
                if let Some(n) = &self.subsystems.notifications {
                    n.activate(id, action);
                }
            }
            Request::SendNotification(toast) => {
                if let Some(n) = &self.subsystems.notifications {
                    n.send(toast);
                }
            }
            Request::RemoveNotification(id) => {
                if let Some(n) = &self.subsystems.notifications {
                    n.remove(id);
                }
            }
            Request::Ime(command) => {
                if let Some(ime) = &self.subsystems.ime {
                    ime.send(command);
                }
            }
            // 同じフレームのパネルの操作は、要求より後に届く。すぐに送ると、確定した文字列より先に切ることになる。
            Request::DesktopIme(command) => self.pending_desktop_ime.push(command),
        }
    }

    pub fn apply(&mut self, panel: PanelId, cmd: PanelCommand) {
        if self.get_panel(panel).is_none() {
            return;
        }
        match cmd {
            PanelCommand::Attach(device, offset) => {
                self.overlay
                    .attach(&mut self.subsystems.backend, panel, device, offset)
            }
            PanelCommand::Detach => self.overlay.detach(&mut self.subsystems.backend, panel),
            PanelCommand::AttachToHand(hand) => {
                self.overlay
                    .attach_to_hand(&mut self.subsystems.backend, panel, hand)
            }
            PanelCommand::Lock(locked) => {
                self.overlay
                    .set_locked(&mut self.subsystems.backend, panel, locked)
            }
            PanelCommand::LazyFollow(follow) => self.overlay.set_lazy_follow(panel, follow),
            PanelCommand::Animated(animated) => {
                self.overlay
                    .set_animated(&mut self.subsystems.backend, panel, animated)
            }
            PanelCommand::Veil(veil) => self.overlay.set_veil(panel, veil),
            PanelCommand::Dim(dim) => self.overlay.set_dimmed(panel, dim),
            PanelCommand::Offset(offset) => self.overlay.set_offset(panel, offset),
            PanelCommand::StayAwake(on) => self.overlay.set_stay_awake(panel, on),
            PanelCommand::FullDetail(on) => {
                if on {
                    self.full_detail.insert(panel);
                } else {
                    self.full_detail.remove(&panel);
                }
            }
            PanelCommand::PassThrough(pass) => self.overlay.set_pass_through(panel, pass),
            PanelCommand::OpenTop(height) => self.overlay.set_open_top(panel, height),
            PanelCommand::Round(round) => self.overlay.set_round(panel, round),
            PanelCommand::BlockInput(on) => self.overlay.set_input_blocked(panel, on),
            PanelCommand::FadeOnly(fade_only) => self.overlay.set_fade_only(panel, fade_only),
            PanelCommand::DockSlot(tilt) => self.overlay.set_dock_slot(panel, tilt),
            PanelCommand::Dockable(dockable) => self.overlay.set_dockable(panel, dockable),
            PanelCommand::Resizable(resizable) => self.overlay.set_resizable(panel, resizable),
            PanelCommand::CornerResize(limits) => self.overlay.set_corner_resize(panel, limits),
            PanelCommand::Reach(reach) => self.overlay.set_reach(panel, reach),
            PanelCommand::PointerMode(mode) => {
                self.pointer_modes.insert(panel, mode);
            }
            PanelCommand::MouseButtons => {
                self.mouse_buttons.insert(panel);
            }
            PanelCommand::GrabAnchor(anchor) => self.overlay.set_grab_anchor(panel, anchor),
            PanelCommand::GrabFaceHmd(face_hmd) => self.overlay.set_grab_face_hmd(panel, face_hmd),
            PanelCommand::MoveGrabAnchorAcross(across) => {
                self.overlay.move_grab_anchor_across(panel, across)
            }
            PanelCommand::Hide(hidden) => {
                self.overlay
                    .set_hidden(&mut self.subsystems.backend, panel, hidden)
            }
            PanelCommand::Isolate(keep) => {
                let keep = keep.map(|mut keep| {
                    keep.push(panel);
                    keep
                });
                self.overlay
                    .set_isolation(&mut self.subsystems.backend, keep)
            }
            PanelCommand::Summon(on) => {
                let head = self.hmd().leveled();
                self.overlay
                    .set_summoned(&mut self.subsystems.backend, on, head)
            }
            PanelCommand::FollowSummon(on) => {
                self.overlay
                    .set_follow_summon(&mut self.subsystems.backend, panel, on)
            }
            PanelCommand::Lockdown(on) => {
                if on {
                    self.lockdown_holders.insert(panel);
                } else {
                    self.lockdown_holders.remove(&panel);
                }
            }
            PanelCommand::Close if self.lockdown_holders.contains(&panel) => {
                logger::debug!(
                    "ignoring close of a panel holding the lockdown",
                    panel = panel
                );
            }
            PanelCommand::Close => {
                if let Some(sound) = self.close_sounds.remove(&panel) {
                    let (w, h) = self.overlay.panel(panel).resolution;
                    let center = Vec2::new(w as f32, h as f32) / 2.0;
                    self.play_audio_at(panel, sound, center, 1.0, 1.0);
                }
                self.overlay.close(&mut self.subsystems.backend, panel)
            }
            PanelCommand::Pointer(hand, part) => {
                self.overlay
                    .set_pointer(&mut self.subsystems.backend, panel, hand, part)
            }
            PanelCommand::HideLaser(hand) => self.overlay.hide_laser(hand),
            PanelCommand::Vibrate(hand, haptic) => self.subsystems.backend.vibrate(hand, haptic),
            PanelCommand::Resize(w, h) => {
                self.overlay
                    .set_resolution(&mut self.subsystems.backend, panel, (w, h))
            }
            PanelCommand::FitHeight(height) => {
                self.overlay
                    .fit_height(&mut self.subsystems.backend, panel, height)
            }
            PanelCommand::Parent(parent) => {
                self.overlay
                    .set_parent(&mut self.subsystems.backend, panel, parent)
            }
            PanelCommand::NavBar(owner) => {
                self.overlay
                    .set_nav_bar(&mut self.subsystems.backend, panel, owner)
            }
            PanelCommand::Place(offset) => {
                self.overlay.detach(&mut self.subsystems.backend, panel);
                self.overlay.place(panel, self.hmd().leveled() * offset);
                self.overlay.unstash(&mut self.subsystems.backend, panel);
            }
            PanelCommand::MoveTo(offset) => {
                self.overlay.detach(&mut self.subsystems.backend, panel);
                self.overlay.move_to(panel, self.hmd().leveled() * offset);
            }
            PanelCommand::MakeRoom(gap) => self.overlay.make_room(panel, gap),
            PanelCommand::Stream(source, frame_rate) => {
                self.start_desktop(panel, source, frame_rate)
            }
            PanelCommand::FocusSource => self.focus_desktop(panel),
            PanelCommand::MinimizeSource => self.minimize_desktop(panel),
            PanelCommand::CloseSource => {
                if !self.close_desktop(panel) {
                    self.apply(panel, PanelCommand::Close);
                }
            }
            PanelCommand::Play(sound, looping) => self.play_audio(panel, sound, looping),
            PanelCommand::PlayAt {
                sound,
                at,
                pitch,
                volume,
            } => self.play_audio_at(panel, sound, at, pitch, volume),
            PanelCommand::PlayAtPoint {
                sound,
                position,
                pitch,
                volume,
            } => self.play_audio_world(panel, sound, position, pitch, volume),
            PanelCommand::CloseSound(sound) => {
                self.close_sounds.insert(panel, sound);
            }
            PanelCommand::StopAudio => self.stop_audio(panel),
            PanelCommand::Spatial(spatial) => {
                self.configure_speaker(panel, |c| c.spatial = spatial)
            }
            PanelCommand::SpeakerLayout(layout) => {
                self.configure_speaker(panel, |c| c.layout = layout)
            }
            PanelCommand::TypeToOs { stroke, layout } => self.type_to_os(panel, stroke, layout),
            PanelCommand::ComposeToOs(command) => self.compose_to_os(panel, command),
        }
    }

    pub fn status(&self, panel: PanelId) -> PanelStatus {
        let p = self.overlay.panel(panel);
        PanelStatus {
            runtime: Some(self.subsystems.backend.runtime()),
            attached: p.attached.as_ref().map(|(d, _)| d.clone()),
            locked: p.locked,
            animated: p.animated,
            trackers: self.overlay.trackers().to_vec(),
            menu: self.overlay.menu_held(),
            double_press: self.double_press(),
            shortcut_since: self.shortcut_hold.since,
            outside_press: self.overlay.outside_presses(),
            grabbed: self.overlay.grabbed(panel),
            grabbed_by: self.overlay.grabbing_hand(panel),
            closed: p.closed,
            hidden: p.hidden,
            lod: self.panel_lod(panel),
            parent: p.parent.map(|q| q.panel),
            pointed: self.overlay.pointed(panel),
            gazed: self.overlay.gazed(panel),
            desktop: self.desktop_panels.get(&panel).map(|p| p.status.clone()),
            desktop_stats: self.desktop_panels.get(&panel).and_then(|p| p.stats),
            audio: self.audio_status(panel),
            corner_held: p.pointer.is_some_and(|(hand, part)| {
                part == Pointer::Corner && self.overlay.corner_held(hand)
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vr::mock::MockBackend;

    #[test]
    fn capture_survives_reconnecting_until_explicit_cancel() {
        let (mut k, _) = kernel();
        let (tx, rx) = std::sync::mpsc::channel();
        k.readback = Some(rx);
        k.overlay.snapshot_mut().wanted = true;
        assert!(k.capture_pending());
        tx.send(Capture::Unavailable).unwrap();
        k.step_capture(false);
        assert_eq!(k.take_captures(), vec![Capture::Unavailable]);
        k.readback = Some(std::sync::mpsc::channel().1);
        k.overlay.snapshot_mut().wanted = false;
        k.step_capture(false);
        assert!(!k.capture_pending());
    }

    fn kernel() -> (Kernel<MockBackend>, PanelId) {
        let mut k = Kernel::with_backend(MockBackend::default(), Config::default());
        let p = k.add_panel("t", Pose::IDENTITY, Vec2::ONE, (4, 4)).unwrap();
        (k, p)
    }

    #[test]
    fn double_press_counts_pairs_within_the_window() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut d = DoublePress::new(DOUBLE_PRESS);
        // 押しっぱなしは一回。
        for (held, at) in [(true, 0), (true, 50), (false, 100), (true, 200)] {
            d.update(held, ms(at));
        }
        assert_eq!(d.count, 1);
        // 三回目は数え直しの一回目。間が空きすぎた二回目も一回目になる。
        d.update(false, ms(250));
        d.update(true, ms(300));
        d.update(false, ms(350));
        let late = ms(300) + DOUBLE_PRESS + Duration::from_millis(1);
        d.update(true, late);
        assert_eq!(d.count, 1);
        d.update(false, late + Duration::from_millis(50));
        d.update(true, late + DOUBLE_PRESS);
        assert_eq!(d.count, 2);
    }

    /// 押し始めた時刻は押している間だけ保つ。二回押しが成立した押下は、押し続けても `None` のまま。
    #[test]
    fn hold_keeps_the_start_until_release_except_after_a_double_press() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut h = Hold::default();
        h.update(true, false, ms(0));
        h.update(true, false, ms(500));
        assert_eq!(h.since, Some(ms(0)));
        h.update(false, false, ms(600));
        assert_eq!(h.since, None);
        h.update(true, true, ms(700));
        h.update(true, false, ms(2000));
        assert_eq!(h.since, None, "二回押しの 2 回目は長押しにしない");
        h.update(false, false, ms(2100));
        h.update(true, false, ms(2200));
        assert_eq!(h.since, Some(ms(2200)));
    }

    /// 手の調整は範囲に収めて入力層へ渡り、設定として読める。
    #[test]
    fn hand_setting_reaches_the_input_layer() {
        let (mut k, _) = kernel();
        let h = subsystems::input::HandTuning {
            pinch_mm: 1000.0,
            grip_deg: 75.0,
            ..Default::default()
        };
        k.set(Setting::Hand(h));
        let expected = subsystems::input::HandTuning {
            pinch_mm: subsystems::input::HandTuning::PINCH_MM.1,
            ..h
        };
        assert_eq!(k.settings().hand, expected);
        assert_eq!(k.subsystems.hand, expected);
        assert_eq!(k.config.input.hand, expected);
    }

    /// 左手の X ボタンを二回押すと、どのパネルの状態でも数が増える。
    #[test]
    fn x_pressed_twice_shows_in_status() {
        let (mut k, p) = kernel();
        let x = |k: &mut Kernel<MockBackend>, held: bool| {
            k.subsystems.backend.frame.controllers = vec![vr::RawController {
                hand: Hand::Left,
                profile: "oculus/touch_controller".into(),
                model: String::new(),
                aim: Pose::IDENTITY,
                inputs: vec![("x/click".into(), if held { 1.0 } else { 0.0 })],
            }];
            k.tick();
        };
        x(&mut k, true);
        assert!(k.status(p).shortcut_since.is_some());
        x(&mut k, false);
        assert_eq!(k.status(p).shortcut_since, None);
        x(&mut k, true);
        assert_eq!(k.status(p).double_press, 1);
        assert_eq!(
            k.status(p).shortcut_since,
            None,
            "二回押しの 2 回目は長押しにしない"
        );
        x(&mut k, false);
    }

    /// 利き手を替えても、カーネルは手に付いたパネルを動かさない（従うかは画面が決める）。FPS は1〜240に収める。
    #[test]
    fn dominant_hand_leaves_attached_panels_and_frame_rate_clamps() {
        let (mut k, p) = kernel();
        let offset = Pose::new(vr::Vec3::new(0.0, 0.1, 0.0), vr::Quat::IDENTITY);
        k.apply(
            p,
            PanelCommand::Attach(Device::Controller(Hand::Left), offset),
        );
        k.set(Setting::DominantHand(DominantHand::Left));
        assert_eq!(
            k.panel(p).attached,
            Some((Device::Controller(Hand::Left), offset))
        );
        assert_eq!(k.settings().dominant_hand, DominantHand::Left);
        k.set(Setting::MirrorFrameRate(1000));
        assert_eq!(k.settings().mirror_frame_rate, desktop::MAX_FRAME_RATE);
        k.set(Setting::MirrorFrameRate(0));
        assert_eq!(k.settings().mirror_frame_rate, 1);
    }

    /// ランタイムが数えた二回押し（SteamVR のダブルタップ）は、押下の間隔を見ずにそのまま一回と数える。
    #[test]
    fn runtime_double_press_counts_once_per_pulse() {
        let (mut k, p) = kernel();
        for pulse in [1.0, 1.0, 0.0] {
            k.subsystems.backend.frame.controllers = vec![vr::RawController {
                hand: Hand::Left,
                profile: "valve/index_controller".into(),
                model: String::new(),
                aim: Pose::IDENTITY,
                inputs: vec![(vr::DOUBLE_PRESS_INPUT.into(), pulse)],
            }];
            k.tick();
        }
        // 1フレームだけ立つ入力なので、実際には2回目の `1.0` は別のダブルタップ。
        assert_eq!(k.status(p).double_press, 2);
    }

    /// SteamVR の押下（`SHORTCUT_HOLD_INPUT`）からも二回押しを数える。バインドが数えた二回押しがどちらの順で重なっても、
    /// 一回と数える。
    #[test]
    fn clicks_and_the_runtime_pulse_count_one_double_press_once() {
        // （押している, バインドが数えた）を順に送ったときの回数。
        let count = |frames: &[(bool, bool)]| {
            let (mut k, p) = kernel();
            for &(held, pulse) in frames {
                let on = |b: bool| if b { 1.0 } else { 0.0 };
                k.subsystems.backend.frame.controllers = vec![vr::RawController {
                    hand: Hand::Left,
                    profile: "oculus/touch_controller".into(),
                    model: String::new(),
                    aim: Pose::IDENTITY,
                    inputs: vec![
                        (vr::SHORTCUT_HOLD_INPUT.into(), on(held)),
                        (vr::DOUBLE_PRESS_INPUT.into(), on(pulse)),
                    ],
                }];
                k.tick();
            }
            k.status(p).double_press
        };
        let (down, up) = ((true, false), (false, false));
        assert_eq!(count(&[down, up, down, up]), 1, "押下だけ");
        assert_eq!(count(&[down, up, (true, true), up]), 1, "同じフレーム");
        assert_eq!(count(&[down, up, down, (true, true), up]), 1, "後から");
        assert_eq!(count(&[down, up, (false, true), down, up]), 1, "先に");
    }

    #[cfg(feature = "novr")]
    #[test]
    fn boot_novr_by_name() {
        for name in ["novr", "--novr", "--no-vr", "NoVr", "no_vr"] {
            for gpu in [false, true] {
                let mut config = Config::default();
                config.vr.emulator_gpu = gpu;
                let k = Kernel::boot(Some(name), config, false).unwrap();
                assert_eq!(k.runtime(), Runtime::NoVr);
            }
        }
    }

    #[test]
    fn boot_rejects_unknown_runtime_instead_of_connecting_to_vr() {
        assert!(Kernel::boot(Some("--nvr"), Config::default(), true).is_err());
    }

    #[cfg(feature = "novr")]
    #[test]
    fn boot_without_request_always_succeeds() {
        // 実ランタイムの有無に依らず、指定なしなら novr にフォールバックして起動できる
        assert!(Kernel::boot(None, Config::default(), true).is_ok());
    }

    #[test]
    fn apply_lock_shows_in_status() {
        let (mut k, p) = kernel();
        assert!(!k.status(p).locked);
        k.apply(p, PanelCommand::Lock(true));
        assert!(k.status(p).locked);
    }

    #[test]
    fn invalid_panel_and_parent_ids_do_not_change_existing_panels() {
        let (mut k, p) = kernel();
        k.apply(usize::MAX, PanelCommand::Lock(true));
        k.apply(
            p,
            PanelCommand::Parent(Some(Parent {
                panel: usize::MAX,
                ..Default::default()
            })),
        );
        assert!(k.panel(p).parent.is_none());
        assert!(!k.panel(p).locked);
    }

    #[test]
    fn place_detaches_and_moves_relative_to_head() {
        let (mut k, p) = kernel();
        k.apply(p, PanelCommand::Attach(Device::Hmd, Pose::IDENTITY));
        let to = Pose::new(vr::Vec3::new(1.0, 0.0, -2.0), vr::Quat::IDENTITY);
        k.apply(p, PanelCommand::Place(to));
        assert_eq!(k.status(p).attached, None);
        assert_eq!(k.panel(p).pose, k.hmd().leveled() * to);
    }

    #[test]
    fn place_comes_in_front_of_the_face_upright_and_lying() {
        let (mut k, p) = kernel();
        let to = Pose::new(vr::Vec3::new(0.0, 0.0, -0.8), vr::Quat::IDENTITY);
        let head = vr::Vec3::new(0.2, 1.6, 0.1);
        // 立っていて首を少し傾けている: 正面の目の高さに、まっすぐ立てて出る。
        // 横向き・仰向けに寝転がっている: 顔の正面に、頭の上を上にして出る。
        for (q, upright) in [
            (
                vr::Quat::from_rotation_y(0.8) * vr::Quat::from_rotation_z(0.3),
                true,
            ),
            (
                vr::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
                false,
            ),
            (
                vr::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                false,
            ),
        ] {
            k.subsystems.backend.frame.hmd = Pose::new(head, q);
            k.tick();
            k.apply(p, PanelCommand::Place(to));
            let pose = k.panel(p).pose;
            let ahead = head + q * vr::Vec3::new(0.0, 0.0, -0.8);
            let up = pose.orientation * vr::Vec3::Y;
            if upright {
                assert!((pose.position.y - head.y).abs() < 1e-5, "{q}");
                assert!(up.abs_diff_eq(vr::Vec3::Y, 1e-5), "{q}");
            } else {
                assert!(
                    pose.position.abs_diff_eq(ahead, 1e-5),
                    "{q} {}",
                    pose.position
                );
                assert!(up.abs_diff_eq(q * vr::Vec3::Y, 1e-5), "{q}");
            }
            // どちらでも表面は頭を向く。
            let to_head = (head - pose.position).normalize();
            assert!((pose.orientation * vr::Vec3::Z).dot(to_head) > 0.99, "{q}");
        }
    }

    /// 境目の前後で行き来しない: 上げるのは閾値で、下げるのは閾値の9割を割ってから。
    #[test]
    fn lockdown_protects_only_its_holders_and_lasts_until_all_release() {
        let (mut k, _) = lod_kernel();
        let mut panel = |name| {
            k.add_panel(name, Pose::IDENTITY, Vec2::new(1.0, 1.0), (100, 100))
                .unwrap()
        };
        let (a, b, other) = (panel("a"), panel("b"), panel("other"));
        assert!(!k.lockdown());
        k.apply(a, PanelCommand::Lockdown(true));
        k.apply(b, PanelCommand::Lockdown(true));
        assert!(k.settings().lockdown);
        // 取っているパネルだけが閉じられない。ほかは閉じられる。
        k.apply(a, PanelCommand::Close);
        assert!(!k.panel(a).closed);
        k.apply(other, PanelCommand::Close);
        assert!(k.panel(other).closed);
        // 1枚放しても、もう1枚が取っている間は続く。放したパネルは閉じられる。
        k.apply(a, PanelCommand::Lockdown(false));
        assert!(k.lockdown());
        k.apply(a, PanelCommand::Close);
        assert!(k.panel(a).closed);
        k.apply(b, PanelCommand::Lockdown(false));
        assert!(!k.lockdown());
    }

    #[test]
    fn lockdown_is_released_then_the_holder_closes() {
        let (mut k, _) = lod_kernel();
        let p = k
            .add_panel("p", Pose::IDENTITY, Vec2::new(1.0, 1.0), (100, 100))
            .unwrap();
        k.apply(p, PanelCommand::Lockdown(true));
        assert!(k.lockdown());
        // 放してから閉じる（同じパネルのコマンド列の順）。
        for cmd in [PanelCommand::Lockdown(false), PanelCommand::Close] {
            k.apply(p, cmd);
        }
        assert!(k.panel(p).closed && !k.lockdown());
    }

    #[test]
    fn lod_quality_setting_is_reflected() {
        let (mut k, _) = lod_kernel();
        k.set(Setting::LodQuality(LodQuality::High));
        assert_eq!(k.settings().lod_quality, LodQuality::High);
    }

    /// 自動起動はランタイムが持つ値をそのまま見せ、切り替えられないランタイムでは `None` のまま。
    #[test]
    fn auto_launch_follows_the_runtime() {
        let mut k = Kernel::with_backend(MockBackend::default(), Config::default());
        k.set(Setting::AutoLaunch(true));
        assert_eq!(k.settings().auto_launch, None);
        k.subsystems.backend.auto_launch = Some(false);
        k.set(Setting::AutoLaunch(true));
        assert_eq!(k.settings().auto_launch, Some(true));
    }

    /// ダッシュボードの背景の暗さの既定値は `overlay::VEIL`。設定した値は0〜1の範囲と刻みに収めたうえで、暗転の幕の
    /// 濃さになる。設定ファイルから読んだ値も同様に収める。
    /// 見ているとみなす角度は、範囲に収めて5°に丸め、判定と設定ファイルに反映する。設定ファイルの値で起動する。
    #[test]
    fn gaze_angle_drives_the_watch_gaze_and_stays_in_range() {
        let (mut k, _) = lod_kernel();
        assert_eq!(k.settings().gaze_angle_deg, overlay::GAZE_ANGLE_DEG);
        for (given, kept) in [
            (32.0, 30.0),
            (3.0, 15.0),
            (200.0, 90.0),
            (f32::NAN, overlay::GAZE_ANGLE_DEG),
        ] {
            k.set(Setting::GazeAngle(given));
            assert_eq!(k.settings().gaze_angle_deg, kept, "{given}");
            assert_eq!(k.overlay.gaze_angle(), kept);
            assert_eq!(k.config.overlay.gaze_angle_deg, Some(kept));
        }
        let mut config = Config::default();
        config.overlay.gaze_angle_deg = Some(62.0);
        let k = Kernel::with_backend(vr::mock::MockBackend::default(), config);
        assert_eq!(k.settings().gaze_angle_deg, 60.0);
    }

    #[test]
    fn veil_opacity_stays_in_range() {
        let (mut k, _) = lod_kernel();
        let (s, d) = (k.settings(), Settings::default());
        assert_eq!(
            (s.veil_opacity, d.veil_opacity),
            (overlay::VEIL, overlay::VEIL)
        );
        k.set(Setting::VeilOpacity(0.26));
        assert!((k.settings().veil_opacity - 0.3).abs() < 1e-6);
        assert_eq!(k.overlay.veil_opacity(), k.settings().veil_opacity);
        assert_eq!(
            k.config.overlay.veil_opacity,
            Some(k.settings().veil_opacity)
        );
        for (given, kept) in [(9.0, 1.0), (-1.0, 0.0), (f32::NAN, overlay::VEIL)] {
            k.set(Setting::VeilOpacity(given));
            assert_eq!(k.settings().veil_opacity, kept, "{given}");
        }
        let mut config = Config::default();
        config.overlay.veil_opacity = Some(-3.0);
        let k = Kernel::with_backend(vr::mock::MockBackend::default(), config);
        assert_eq!(k.overlay.veil_opacity(), 0.0);
    }

    /// UI の明るさは既定でそのまま（1）。範囲と刻みに収まって書き戻され、設定ファイルの値も起動時に同じく収める。
    #[test]
    fn brightness_is_full_by_default_and_stays_in_range() {
        let (mut k, _) = lod_kernel();
        let (s, d) = (k.settings(), Settings::default());
        assert_eq!((s.brightness, d.brightness), (1.0, 1.0));
        k.set(Setting::Brightness(0.62));
        assert!((k.settings().brightness - 0.6).abs() < 1e-6);
        assert_eq!(k.overlay.brightness(), k.settings().brightness);
        assert_eq!(k.config.overlay.brightness, Some(k.settings().brightness));
        for (given, kept) in [
            (9.0, BRIGHTNESS_MAX),
            (0.0, BRIGHTNESS_MIN),
            (f32::NAN, 1.0),
        ] {
            k.set(Setting::Brightness(given));
            assert_eq!(k.settings().brightness, kept, "{given}");
        }
        // 試しに掛けた値は書き戻さない。
        let saved = k.config.overlay.brightness;
        k.set(Setting::BrightnessPreview(0.42));
        assert!((k.settings().brightness - 0.4).abs() < 1e-6);
        assert_eq!(k.config.overlay.brightness, saved);
        let mut config = Config::default();
        config.overlay.brightness = Some(0.01);
        let k = Kernel::with_backend(vr::mock::MockBackend::default(), config);
        assert_eq!(k.settings().brightness, BRIGHTNESS_MIN);
    }

    /// カーソルの大きさは既定で等倍。範囲と刻みに収まり、設定ファイルの値も同じく収める。
    #[test]
    fn cursor_scale_is_one_by_default_and_stays_in_range() {
        let (mut k, _) = lod_kernel();
        assert_eq!(
            (k.settings().cursor_scale, Settings::default().cursor_scale),
            (1.0, 1.0)
        );
        k.set(Setting::CursorScale(1.44));
        assert!((k.settings().cursor_scale - 1.4).abs() < 1e-6);
        for (given, kept) in [
            (9.0, CURSOR_SCALE_MAX),
            (0.0, CURSOR_SCALE_MIN),
            (f32::NAN, 1.0),
        ] {
            k.set(Setting::CursorScale(given));
            assert!((k.settings().cursor_scale - kept).abs() < 1e-6, "{given}");
        }
        let mut config = Config::default();
        config.overlay.cursor_scale = Some(7.0);
        let s = Kernel::with_backend(MockBackend::default(), config).settings();
        assert_eq!(s.cursor_scale, CURSOR_SCALE_MAX);
    }

    /// UI スケールは開いているパネルの実寸をその場で変え、解像度（中の組み方）は変えない。後から開くパネルにも掛かる。
    #[test]
    fn ui_scale_resizes_panels_and_stays_in_range() {
        let (mut k, p) = lod_kernel();
        assert_eq!(k.settings().ui_scale, 1.0);
        k.set(Setting::UiScale(1.5));
        assert_eq!((k.settings().ui_scale, k.ui_scale()), (1.5, 1.5));
        assert_eq!(
            (k.panel(p).size, k.panel(p).resolution),
            (Vec2::splat(1.5), (1000, 1000))
        );
        let later = k
            .add_panel("later", Pose::IDENTITY, Vec2::new(0.8, 0.6), (800, 600))
            .unwrap();
        assert!(k.panel(later).size.abs_diff_eq(Vec2::new(1.2, 0.9), 1e-6));
        // 端から端まで、数でない値も含めてどの値でも範囲の中。
        for ui in [
            f32::NEG_INFINITY,
            -1.0,
            0.0,
            0.05,
            1.0,
            99.0,
            f32::INFINITY,
            f32::NAN,
        ] {
            k.set(Setting::UiScale(ui));
            let s = k.settings();
            assert!((UI_SCALE_MIN..=UI_SCALE_MAX).contains(&s.ui_scale), "{ui}");
            let size = k.panel(p).size;
            assert!(
                size.abs_diff_eq(Vec2::splat(s.ui_scale), 1e-4),
                "{ui}: {size}"
            );
        }
    }

    /// 起動時の設定も範囲に収めて適用する（UI スケールは最初のパネルから掛かる）。
    #[test]
    fn ui_scale_config_applies_at_boot() {
        let mut config = Config::default();
        config.overlay.ui_scale = Some(0.1);
        let mut k = Kernel::with_backend(MockBackend::default(), config);
        assert_eq!(k.settings().ui_scale, UI_SCALE_MIN);
        let p = k
            .add_panel("t", Pose::IDENTITY, Vec2::ONE, (10, 10))
            .unwrap();
        assert!(k.panel(p).size.abs_diff_eq(Vec2::splat(UI_SCALE_MIN), 1e-6));
    }

    #[test]
    fn lod_does_not_flap_at_the_threshold() {
        let (mut k, p) = lod_kernel();
        k.config.kernel.lod_quality = LodQuality::Low;
        let pose = k.panel(p).pose;
        for (distance, lod) in [(1.0, 1), (0.95, 1), (1.0, 1), (0.85, 0), (0.95, 0)] {
            k.subsystems.backend.frame.hmd.position = pose.position + vr::Vec3::Z * distance;
            k.tick();
            assert_eq!(k.panel_lod(p), lod, "{distance}");
        }
    }

    /// 基準の密度（[`LOD_PX_PER_M`]）のパネルを1枚。
    fn lod_kernel() -> (Kernel<MockBackend>, PanelId) {
        let mut k = Kernel::with_backend(MockBackend::default(), Config::default());
        let p = k
            .add_panel("t", Pose::IDENTITY, Vec2::ONE, (1000, 1000))
            .unwrap();
        (k, p)
    }

    /// Issue #51: 遠くで LOD が効いたまま拡大すると粗いまま残っていた。拡大して密度が下がれば、同じ距離でも LOD は下がる。
    #[test]
    fn scaled_up_panel_gets_a_finer_lod_at_the_same_distance() {
        let (mut k, p) = lod_kernel();
        k.config.kernel.lod_quality = LodQuality::Low;
        // 同じ解像度のまま4倍に拡大したパネル（密度 `1/4`）を同じ所に。
        let big = k
            .add_panel("big", Pose::IDENTITY, Vec2::splat(4.0), (1000, 1000))
            .unwrap();
        k.subsystems.backend.frame.hmd.position = vr::Vec3::Z * 3.0;
        k.tick();
        assert_eq!(k.panel_lod(p), 2);
        assert_eq!(k.panel_lod(big), 0, "3m / 4 = 0.75m 相当");
    }

    #[test]
    fn tooltip_keeps_full_resolution_when_far_from_the_head() {
        let (mut k, p) = lod_kernel();
        k.apply(p, PanelCommand::Pointer(vr::Hand::Right, Pointer::Tooltip));
        k.subsystems.backend.frame.hmd.position = vr::Vec3::Z * 100.0;
        k.tick();
        assert_eq!(k.panel_lod(p), 0);
    }

    /// 最高の精細さを要求されたパネルは、遠くても LOD0。要求を外せば距離の段階に戻る。
    #[test]
    fn full_detail_panel_keeps_full_resolution_when_far_from_the_head() {
        let (mut k, p) = lod_kernel();
        k.apply(p, PanelCommand::FullDetail(true));
        k.subsystems.backend.frame.hmd.position = vr::Vec3::Z * 100.0;
        k.tick();
        assert_eq!(k.panel_lod(p), 0);
        k.apply(p, PanelCommand::FullDetail(false));
        k.tick();
        assert_eq!(k.panel_lod(p), 3);
    }

    /// 操作マーカーに描いた文字が、距離で粗くならない。
    #[test]
    fn gesture_mark_keeps_full_resolution_when_far_from_the_head() {
        let (mut k, p) = lod_kernel();
        k.apply(p, PanelCommand::Pointer(vr::Hand::Right, Pointer::Mark));
        k.subsystems.backend.frame.hmd.position = vr::Vec3::Z * 100.0;
        k.tick();
        assert_eq!(k.panel_lod(p), 0);
    }

    /// 遠くのパネルでも、レーザーで指している間は LOD0（操作したいのに粗くて見づらい）。外せば距離の段階に戻る。
    #[test]
    fn pointed_panel_keeps_full_resolution_when_far_from_the_head() {
        let (mut k, p) = lod_kernel();
        k.subsystems.backend.frame.hmd.position = vr::Vec3::Z * 100.0;
        k.tick();
        assert_eq!(k.panel_lod(p), 3);
        k.subsystems.backend.frame.controllers = vec![vr::RawController {
            hand: Hand::Right,
            profile: "khr/simple_controller".into(),
            model: String::new(),
            aim: Pose::new(vr::Vec3::Z, vr::Quat::IDENTITY),
            inputs: vec![],
        }];
        k.tick();
        assert!(k.status(p).pointed);
        assert_eq!(k.panel_lod(p), 0);
        k.subsystems.backend.frame.controllers.clear();
        k.tick();
        assert_eq!(k.panel_lod(p), 3);
    }

    /// 長押しのリングはポインターのパネルに描く。距離で間引くとリングの進みが数フレームに1回しか更新されないので、遠くても LOD0。
    #[test]
    fn cursor_keeps_full_resolution_when_far_from_the_head() {
        let (mut k, p) = lod_kernel();
        k.apply(p, PanelCommand::Pointer(vr::Hand::Right, Pointer::Cursor));
        k.subsystems.backend.frame.hmd.position = vr::Vec3::Z * 100.0;
        k.tick();
        assert_eq!(k.panel_lod(p), 0);
        assert!(k.panel_frame_due(p));
    }

    #[test]
    fn distance_lod_tracks_camera_and_preserves_panel_geometry() {
        let (mut k, p) = lod_kernel();
        let pose = k.panel(p).pose;
        let resolution = k.panel(p).resolution;
        let size = k.panel(p).size;
        k.config.kernel.lod_quality = LodQuality::Off;
        k.subsystems.backend.frame.hmd.position = pose.position + vr::Vec3::Z * 100.0;
        k.tick();
        assert_eq!(k.panel_lod(p), 0);
        for (quality, near) in [
            (LodQuality::Low, 1.0),
            (LodQuality::Mid, 2.0),
            (LodQuality::High, 4.0),
        ] {
            k.config.kernel.lod_quality = quality;
            for (distance, lod) in [
                (0.0, 0),
                (near - 0.01, 0),
                (near, 1),
                (near * 2.0, 2),
                (near * 4.0, 3),
                (100.0, 3),
                (0.5, 0),
            ] {
                k.subsystems.backend.frame.hmd.position = pose.position + vr::Vec3::Z * distance;
                k.tick();
                assert_eq!(k.panel_lod(p), lod, "{quality:?}: {distance}");
                let due = (0..8)
                    .filter(|_| {
                        k.tick();
                        k.panel_frame_due(p)
                    })
                    .count();
                assert_eq!(due, 8 >> lod, "{quality:?}: {distance}");
                assert_eq!(k.panel(p).resolution, resolution);
                assert_eq!(k.panel(p).size, size);
            }
        }
    }

    #[test]
    fn apply_resize_changes_resolution_and_vr_width() {
        let (mut k, p) = kernel();
        k.apply(p, PanelCommand::Resize(8, 2));
        assert_eq!(k.panel(p).resolution, (8, 2));
        assert_eq!(k.panel(p).size, Vec2::new(2.0, 0.5));
        assert_eq!(k.subsystems.backend.overlays[0].width_m, 2.0);
    }

    #[test]
    fn pointer_mode_starts_from_config_and_switches() {
        let mut config = Config::default();
        config.kernel.pointer_mode = Some(PointerMode::Touch);
        let mut k = Kernel::with_backend(MockBackend::default(), config);
        assert_eq!(k.settings().pointer_mode, PointerMode::Touch);
        k.set(Setting::PointerMode(PointerMode::Mouse));
        assert_eq!(k.pointer_mode(), PointerMode::Mouse);
        assert_eq!(
            kernel().0.pointer_mode(),
            PointerMode::Touch,
            "defaults to touch"
        );
        // パネルごとに決めた方式は、全体の設定より優先する。
        let (mut k, p) = kernel();
        k.apply(p, PanelCommand::PointerMode(PointerMode::Mouse));
        assert_eq!(k.panel_pointer_mode(p), PointerMode::Mouse);
        assert_eq!(k.pointer_mode(), PointerMode::Touch);
    }

    /// 設定は起動時の設定ファイルへ書き戻し、アプリのテーブルは残す。
    #[test]
    fn settings_persist_to_config_path_and_keep_app_tables() {
        let path = std::env::temp_dir().join(format!("test-kernel-{}.toml", std::process::id()));
        std::fs::write(&path, "[design]\ntheme = \"light\"\n").unwrap();
        let (mut k, _) = kernel();
        assert_eq!(k.config_path(), None);
        k.config_store = Some(config::Store::new(path.clone()));
        assert_eq!(k.settings().monitor_capture, desktop::MonitorCapture::Wgc);
        k.set(Setting::MonitorCapture(desktop::MonitorCapture::Dxgi));
        k.set(Setting::LodQuality(LodQuality::High));
        assert!(k.config_store().unwrap().flush());
        let saved = config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(saved.kernel.lod_quality, LodQuality::High);
        assert_eq!(saved.desktop.monitor_capture, desktop::MonitorCapture::Dxgi);
        assert_eq!(saved.app["design"]["theme"].as_str(), Some("light"));
    }

    #[test]
    fn submit_reaches_backend() {
        let (mut k, p) = kernel();
        k.apply(p, PanelCommand::Animated(false));
        k.submit(p, 1, 1, &[1, 2, 3, 4]);
        let tex = k.subsystems.backend.overlays[0].texture.as_ref().unwrap();
        assert_eq!(tex.pixel(0, 0), [1, 2, 3, 4]);
    }

    #[test]
    fn animation_command_opts_out_only_the_selected_panel() {
        let (mut k, p) = kernel();
        let other = k
            .add_panel("other", Pose::IDENTITY, Vec2::ONE, (4, 4))
            .unwrap();
        k.apply(p, PanelCommand::Animated(false));
        assert!(!k.status(p).animated && k.status(other).animated);
        k.submit(p, 1, 1, &[255; 4]);
        k.submit(other, 1, 1, &[255; 4]);
        assert_eq!(k.subsystems.backend.overlays[p].width_m, 1.0);
        assert_eq!(k.subsystems.backend.overlays[other].width_m, 0.75);
        k.apply(p, PanelCommand::Close);
        assert!(k.status(p).closed && !k.subsystems.backend.overlays[p].visible);
        k.apply(other, PanelCommand::Animated(false));
        assert_eq!(
            k.subsystems.backend.overlays[other]
                .texture
                .as_ref()
                .unwrap()
                .pixel(0, 0),
            [255; 4]
        );
    }

    /// テスト用のカーネルは終了シグナルを登録しないため終了要求は来ない。
    /// 破棄時の終了は `boot` のカーネルだけが行う。ここでは旗を立てて、始まっていないコンポジターへの終了要求が無事に返ることも見る。
    #[test]
    fn termination_and_drop_stay_inert_for_test_kernels() {
        let (mut k, _) = kernel();
        assert!(!k.quit_requested());
        desktop::shutdown_embedded_apps();
        k.stop_embedded_on_drop = true;
        drop(k);
    }
}
