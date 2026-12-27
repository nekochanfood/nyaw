//! Layer 3: オーバーレイ基盤。3D 空間上のパネルを管理し、各コントローラーのレーザーとの交差判定を行い、
//! 交点を UI 層向け 2D ポインターイベントに変換する。パネルのグラブ移動も処理する。
//! パネルはデバイス（HMD・コントローラー・トラッカー）にアタッチして追従させることができる。
//! [`Overlay::tick`] が下位パイプライン1フレーム分: Subsystems 共通フレーム → アタッチ先追従 → 交差判定 → イベント。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use animation::{Animation, Transition};
pub use animation::{Curve, Ease};
pub use metrics::PanelMetrics;
use pixels::Cursor;
use rendering::Surface;

use vr::{Device, Hand, HandSkeleton, Mat3, OverlayId, Pose, Quat, Vec2, Vec3, VrBackend, VrError};

mod lazy_follow;
pub use input::ControllerState;
pub use lazy_follow::LazyFollow;

mod corner;
mod dock;
mod family;
mod frame;
mod geometry;
mod gesture;
mod hand;
mod layers;
mod options;
mod panels;
mod pointers;
mod room;
mod status;
mod style;
mod surface;
pub use style::Style;
pub use surface::SURFACE_LIFT;

pub use corner::ResizeLimits;
use corner::*;
use family::*;
use frame::*;
use geometry::*;
pub use geometry::{Area, anchored, approach, facing};
pub use gesture::{Drag, Gesture, Gestures, Mark, Snapshot, Steer, View};
pub use input::Frame;
use pointers::*;

#[cfg(test)]
mod test_util;

pub type PanelId = usize;

/// 親子関係（ダイアログ等）。子は親に追従し、子が開いている間は親が暗転して入力を受けない（グラブ移動は可能）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Parent {
    pub panel: PanelId,
    /// 子のグラブ時に親も連動する。`false` なら子のみ移動し、親との相対位置が再計算される。
    pub carry: bool,
    /// 子の外側（親・他パネル・空間）を押すと子を閉じる。閉じさせたくない子のみ `false`。
    pub dismiss: bool,
    /// 表示専用の子（統計等）。親の左上隅に重ねて配置し、親を暗転させず入力も止めない。レーザーは素通りする。
    pub hud: bool,
    /// 親に固定された子（ダッシュボードやドッキングパネル）。親を暗転させず入力も止めない。
    pub docked: bool,
    /// 親の上端に立てて配置する（`docked` の子）。値は親基準の水平軸回り起こし角（rad）。
    /// ナビゲーションバー分の余白を確保し子の下端を配置する。子のサイズ変更時は毎 tick 再配置する。
    pub slot: Option<f32>,
    /// `slot` 子で、他にスロット子（ドッキングパネル）があればその上端の上に積む（なければ親の上端）。積み先の
    /// 変更時は滑らかに遷移する。ダッシュボード上の通知など、ドッキングパネルと並べて上に表示するもの。
    pub stack: bool,
    /// 親の面の一部に重ねる子。値は親の面の左上を原点、面の幅・高さを1とした範囲（`[x, y, 幅, 高さ]`。面の外へ
    /// はみ出してよい）。子の面（影の余白を除く）を、子の解像度の縦横比のままこの範囲に収まる最大のサイズで中央に配置する。
    /// 位置とサイズは毎 tick 範囲に合わせ直すので、子だけを動かすことはできない。子をグラブすると親をグラブする。親を暗転させず入力も止めない。
    pub over: Option<[f32; 4]>,
    /// 親の面に吸着する子（本体に付属するウィンドウ）。グラブして親の面の近くへ寄せると面に沿って動き、面の外へ出すか
    /// 手前へ引くと分離する。面に重なっても隠れないよう、ダイアログと同じく親の上に重ねる。
    pub surface: bool,
}

impl Parent {
    /// ポップオーバー（メニュー等）か: 固定していて、外側を押すと閉じる子。
    // ponytail: 現在のポップオーバーはナビゲーションバーかダッシュボードに出るものだけ。パネルのコンテンツに合わせた
    // サイズのポップオーバーを手に持つパネルに出すようになったら、バーに合わせるものを区別するフラグを持たせる。
    fn popover(&self) -> bool {
        self.docked && self.dismiss
    }

    /// 親を暗転させ入力を止める子か（ダイアログ等）。表示専用の子・固定子・前面レイヤーは止めない。
    fn blocks(&self) -> bool {
        !self.hud && !self.docked && self.over.is_none()
    }
}

#[derive(Debug, PartialEq)]
pub struct Panel {
    /// クアッドの中心（トラッキング空間）。表面はローカル `+Z` 方向。
    /// アタッチ中は毎 tick「アタッチ先姿勢 × オフセット」で更新される。
    pub pose: Pose,
    /// メートル単位。
    pub size: Vec2,
    /// クアッドに貼る UI サーフェスのピクセル数。
    pub resolution: (u32, u32),
    /// 解像度を変えた後、新しい画像が届くまでの間の、表示中の画像を描いたときの幅（px。[`Panel::overlay_width`]）。
    drawn_width: Option<u32>,
    /// パネル面をクアッドの縁から離す幅（px。[`PanelMetrics::margin`]）。
    margin: f32,
    /// アタッチ先デバイスとデバイスから見たパネルの相対姿勢。
    pub attached: Option<(Device, Pose)>,
    /// グラブで移動不可。アタッチ先がなければ空間に固定される。
    pub locked: bool,
    /// グラブでリサイズ可能（[`Overlay::set_resizable`]。既定は可能）。
    pub resizable: bool,
    /// 角をグラブして縦横の解像度を変更できる範囲（[`Overlay::set_corner_resize`]）。`None` なら角では変更しない（既定）。
    pub corner_resize: Option<ResizeLimits>,
    /// アタッチ状態でのグラブ移動時のアタッチ先からの距離上限（m。[`Overlay::set_reach`]）。`None` なら無制限。
    pub reach: Option<f32>,
    /// グラブ時に手で移動して頭へ向ける基準（パネルローカル姿勢。[`Overlay::set_grab_anchor`]）。`None` ならパネル自体。
    pub grab_anchor: Option<Pose>,
    /// グラブ移動時に表面を HMD（頭）方向へ向けるか（[`Overlay::set_grab_face_hmd`]。既定は `true`）。
    /// `false` のときは HMD の方向を考慮せず、グラブ中のコントローラーの位置と回転にのみ従う。手にアタッチしている間は
    /// この指定によらず考慮しない（[`Panel::grab_faces_hmd`]）。
    pub grab_face_hmd: bool,
    /// 閉じ済み。交差判定対象外で、`PanelId` は詰めず欠番のまま残る。
    pub closed: bool,
    /// 非表示（[`Overlay::set_hidden`]）。閉じずにフェードアウトし、交差判定・暗転の対象外になる。
    pub hidden: bool,
    /// 自身への非表示要求。親による非表示とは別に保持する。
    hidden_self: bool,
    /// 呼び出しに従う（[`Overlay::set_follow_summon`]）。呼び出しを終えると隠れ、次の呼び出しで頭の前に再配置される。
    pub follows_summon: bool,
    /// 呼び出しを終えて隠している間の、呼び出したときの頭の向きから見た姿勢（[`Overlay::set_summoned`]）。
    stashed: Option<Pose>,
    /// 再表示したが、新しい画像を待機中でまだ見せていない（待ち始めた時刻）。非表示中は再描画しないため、
    /// 手元の画像は非表示前のもの。画像が届くか [`REVEAL_WAIT`] が過ぎたら表示する。
    pub awaiting: Option<Instant>,
    /// 最後に再表示した時刻。待機の有無にかかわらず、それより前のリードバック結果を破棄するために残す。
    pub reveal_started: Option<Instant>,
    /// 最後の画像がミラーリングから届いた（[`Overlay::submit_owned`]・[`Overlay::submit_external`]）。ミラーリングは内容が変わるまで
    /// 画像が届かないので、再表示で待たせない。
    streamed: bool,
    /// どの手のレーザーを描くパネルか。交差判定対象外で、配置は毎 tick 本層で決定する。
    pub pointer: Option<(Hand, Pointer)>,
    /// イン・アウトアニメーション有効。`Overlay::set_animated` で個別に無効化可能。
    pub animated: bool,
    /// 全体設定で動きを止めている（[`Overlay::set_reduced_motion`]）。`animated` とは独立で、どちらかが `false` なら動かさない（[`Panel::animates`]）。
    pub(crate) still: bool,
    /// 表示中に空間全体を暗転させる（[`Overlay::set_veil`]）。
    pub veil: bool,
    /// 子がいなくても暗くする（[`Overlay::set_dimmed`]。案内中に、案内の対象でないパネルを暗くする）。
    pub dimmed: bool,
    /// ナビゲーションバーを、指していなくても消さずに表示しておく（[`Overlay::set_stay_awake`]。案内がバーのボタンを
    /// 説明している間）。
    pub stay_awake: bool,
    /// レーザーが素通りする（[`Overlay::set_pass_through`]）。交差判定をスキップする。面に重ねた子（[`Parent::over`]）も
    /// 素通りする。
    pub pass_through: bool,
    /// 上端からこの高さ（px）までは何も描いていないので、レーザーが素通りする（[`Overlay::set_open_top`]）。
    pub open_top: f32,
    /// 面に内接する円（楕円）の外と、その円を1とした半径がこの値より内側は何も描いていないので、レーザーが素通りする
    /// （[`Overlay::set_round`]）。`None` なら面全体に交差する。
    pub round: Option<f32>,
    /// コンテンツが入力を受けない（[`Overlay::set_input_blocked`]）。レーザーは指し、グラブ・角のリサイズ操作は可能。
    /// 面に重ねた子（[`Parent::over`]）も同じ。
    pub input_blocked: bool,
    /// イン・アウトを不透明度のみで行う（[`Overlay::set_fade_only`]）。
    pub fade_only: bool,
    /// OS へのタッチをリリースまで同一パネルへ配送する。
    capture: bool,
    /// ポインティング中にポインターに代えて表示する OS のマウスカーソル（[`Overlay::set_os_cursor`]）。
    pub os_cursor: Option<(Hand, Arc<Cursor>)>,
    /// 親（[`Overlay::set_parent`]）。アタッチより優先し「親の姿勢 × `offset`」に追従する。
    pub parent: Option<Parent>,
    /// このパネルがナビゲーションバーである場合の持ち主（[`Overlay::set_nav_bar`]）。持ち主の下端に吸着し、
    /// 頭からの見かけサイズが一定になるよう距離に比例して拡大する。自身のアニメーションは持たず、
    /// 出入り（不透明度・75%〜100% サイズ）と暗さは毎 tick 持ち主から複製する。持ち主と同時に閉じ、持ち主暗転中は押下不可。
    pub nav_bar_of: Option<PanelId>,
    /// 親の面に吸着する子（[`Parent::surface`]）どうしの前後。大きいほど手前（付けた・押した・グラブした順）。
    raised: u64,
    /// ナビゲーションバーの頭から 1m 先での基準サイズ（`size` は毎 tick これ × 距離で算出）。
    nav_bar_size: Vec2,
    /// いる空間の縮尺（[`Overlay::attach_to_hand`] で手の中、それ以外は1）。`size` と `grab_anchor` はこれを掛けた後の実寸。
    space: f32,
    /// 空間を移った（[`Overlay::set_space`]）ときのサイズ変化を、移動に合わせて見せるための表示の倍率（1 = 実寸）。
    /// 実寸（`size`）はすぐ切り替わるが、見た目はこれで元のサイズから移っていく。
    zoom: f32,
    /// ジェスチャーが決めた見せ方（[`Overlay::set_view`]）。`None` なら実際の姿勢のまま。
    pub view: Option<View>,
    /// ナビゲーションバーのサイズを固定している度合い（1 = 基準サイズ固定、0 = 距離に比例）。次に配置するときに合わせ直すなら `None`。
    pinned: Option<Transition>,
    /// ナビゲーションバーの覚醒度（1 = 表示中、0 = フェードアウト完了。不透明度に乗算）と遷移先。
    /// 持ち主・バーともに未ポインティングのまま一定時間経過すると線が縮小しつつフェードし、
    /// 完全消失時にランタイムオーバーレイを解放する（パネル・ビュー・画像は保持）。
    /// ポインティング再開時に再生成する（[`Overlay::place_nav_bars`]）。他パネルは常に1。
    awake: f32,
    wake: Transition,
    /// 持ち主またはバーが最後にポインティングされた時刻（未ポインティングなら生成時刻）。
    pointed_at: Instant,
    /// 親から見た相対姿勢。
    offset: Pose,
    /// UI の明るさの倍率（1 = そのまま。[`Overlay::set_brightness`]）。ミラーリング映像を表示している間は1。
    shade: f32,
    /// 現在の暗転度（0 = 暗転なし）と遷移先。
    dim: f32,
    dim_to: f32,
    /// 表示の進行度。サイズは75%〜100%、不透明度は0%〜100%。
    opacity: f32,
    /// 角をグラブしてサイズ変更している間の代替プレートの表示進行度（[`Overlay::place_stand_ins`]）。コンテンツの不透明度は1からこれを引いた割合。
    stand_in: f32,
    surface: Surface,
    /// 描画順を決めるのに使う頭からの距離（m。急には動かさない。[`Overlay::place_layers`]）。
    depth: Option<f32>,
    /// 重なる下のパネルより手前にするために、`pose` を要望の位置から面の手前へずらした量（m。[`Overlay::place_layers`]）。
    lift: f32,
    /// 今 tick で追従させるデバイスと相対姿勢。ランタイムに委譲可能ならそうする。
    follow: Option<(Device, Pose)>,
    /// 頭の向きに緩やかに追従する（[`Overlay::set_lazy_follow`]）。アタッチより優先する。
    pub lazy_follow: Option<LazyFollow>,
    /// ドッキングスロット（[`Overlay::set_dock_slot`]）に出入りできる（[`Overlay::set_dockable`]）。
    pub dockable: bool,
}

impl Panel {
    /// イン・アウトなどのアニメーションを付けるか（`animated` が `true` で、全体設定で動きを止めていないとき）。
    pub fn animates(&self) -> bool {
        self.animated && !self.still
    }

    /// グラブ可能か（ロックされておらず `LazyFollow` も無効）。`LazyFollow` は毎 tick 位置を決定するためグラブ移動は無意味。
    pub fn grabbable(&self) -> bool {
        !self.locked && self.lazy_follow.is_none()
    }

    /// 今グラブ移動したとき、表面を HMD（頭）方向へ向けるか。[`Panel::grab_face_hmd`] が有効でも、左右の手
    /// （コントローラー）にアタッチしている間は向けず、グラブ中のコントローラーの位置と回転にのみ従う。アタッチ状態から
    /// 毎回決めるので、アタッチ直後のグラブにも反映され、デタッチすればパネルの指定に戻る。
    pub fn grab_faces_hmd(&self) -> bool {
        self.grab_face_hmd
            && !self
                .attached
                .as_ref()
                .is_some_and(|(d, _)| matches!(d, Device::Controller(_)))
    }
}

/// レーザー描画パネルの役割。見た目は上位層の画面が描画し、配置はオーバーレイ層が決定する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    /// 手元から交点（グラブ中はグラブ対象パネル）まで伸びる線。交点なしなら非表示。幅 = 長さで、テクスチャー横方向が
    /// レーザー方向（左端が手元）。テクスチャー面はコントローラー上方を向く。
    Laser,
    /// 交点に表示するポインター。パネルより手前に描画。交点なしなら非表示。
    Cursor,
    /// ドラッグ中の要素の表示。中心を交点に配置し、[`Overlay::set_drag`] で幅が設定されている間のみ表示する。
    /// パネル外にも描画でき、ウィンドウ間での移動に対応する。
    Drag,
    /// ツールチップ。ポインターの子で、同一点・同一縮尺（頭から 1m 先での基準サイズ）でポインターより手前に描画する。
    /// 中心がポインター位置で、上下どちらに描くかは [`Overlay::tooltip_anchor`] を参照して上位層が決定する。
    Tooltip,
    /// アプリが差し込んだジェスチャー（[`Gesture`]）のマーカー。ジェスチャーが配置と見せ方を決める（[`Overlay::show_mark`]）。パネルより奥に描画。
    Mark,
    /// 角を囲む線。角でリサイズ可能なパネル（[`Overlay::set_corner_resize`]）の角を指している間と、グラブしてリサイズしている間、
    /// その角に配置する。ウィンドウの中心がパネル面の角に来て、ウィンドウ 1px がパネル 1px になる（[`PanelMetrics::corner_handle`]）。
    /// 右下の角の線を描画すれば、ほかの角には回転して配置する。
    Corner,
}

/// ツールチップのポインターに対する上下配置。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Anchor {
    /// 上。レーザー入射側（手）がポインターの上方に見える場合（下方から見上げている状態）。
    Above,
    /// 下。手が頭から見てポインターの下方にある場合（通常の構え）。
    #[default]
    Below,
}

/// レーザーパネル生成時の初期長さ（m）。以降は毎 tick 交点までの距離に伸縮する。
pub const LASER_MAX: f32 = 1.5;
/// レーザーを交点手前で止めるギャップ（m）。深度ソートランタイムでレーザー先端の透明部分がポインターに重なり
/// ポインターが欠けるのを防ぐ。先端は透明なため見た目の長さへの影響はほぼない。
const LASER_GAP: f32 = 0.03;
/// レーザーの可視長（m）の既定値と範囲。手元からこの距離でフェードする（ポインターが近ければその手前で終端）。
pub const LASER_LENGTH: f32 = 0.3;
pub const LASER_LENGTH_MIN: f32 = 0.05;
/// ポインターをパネル平面からレーザー入射側へ浮かせる距離（m）。描画順でもパネルより手前に配置するが、
/// 深度ソートランタイムでの Z ファイティング防止にも必要。
/// パネル→ドラッグ表示→ポインター→ツールチップの順に手前へ、各間は [`LIFT_STEP`] ずつ均等に配置。
const CURSOR_LIFT: f32 = LIFT_STEP * 2.0;
/// 面上重畳要素間の間隔（m）。広すぎると浮いて見え視差で照準がずれ、狭すぎると Z ファイティングが発生する。
/// 1mm は 10m 先でも 24bit 深度バッファーで約8段の差がある。
// ponytail: 固定値。実機でちらつくなら拡大する。
const LIFT_STEP: f32 = 0.001;
/// 描画順の帯。最奥が空間全体の暗転幕（[`Overlay::set_veil`]）、次に操作マーカー（[`Pointer::Mark`]。グラブ中のパネルと
/// そのナビゲーションバーが常に上に重なる）、[`WORLD_SORT`] からパネル、最も手前がレーザーまわり。パネルどうしの順位は
/// [`Overlay::place_layers`] が毎 tick 決める。どのパネルも描画順を直に指定しない。
const VEIL_SORT: u32 = 0;
const MARK_SORT: u32 = 1;
const WORLD_SORT: u32 = 2;
/// パネルの順位が届かない大きさにする。
const LASER_SORT: u32 = 10_000;
/// アプリが差し込むジェスチャーのマーカー（[`Gesture::place`]）の描画順。パネルより手前、レーザーより奥。
pub const GESTURE_SORT: u32 = LASER_SORT - 1;
const DRAG_SORT: u32 = LASER_SORT + 1;
const CURSOR_SORT: u32 = LASER_SORT + 2;
const TOOLTIP_SORT: u32 = LASER_SORT + 3;
/// グラブ移動で目標へ 1/120 秒（[`TICK_MIN`]）あたり近づく割合。経過時間で換算するためフレーム落ちでも追従速度は一定。
/// 目標との差が [`SNAP`] 未満なら目標にスナップする。
const SMOOTH: f32 = 0.3;
const SNAP: f32 = 1e-5;
/// 空間全体の暗転（[`Overlay::set_veil`]）の濃さ（黒の不透明度）の既定値。周囲がうっすら見える程度にする。
/// [`Overlay::set_veil_opacity`] で変更できる。
pub const VEIL: f32 = 0.5;
/// UI の明るさ（[`Overlay::set_brightness`]）の下限。真っ黒にして UI を見失わないよう、ここまでしか暗くしない。
pub const BRIGHTNESS_MIN: f32 = 0.2;
/// スロット子（[`Parent::slot`]）のナビゲーションバー下端と親の上端の間隔（m）。
pub const SLOT_GAP: f32 = 0.02;
/// スロット子が入れ替わりで退出するときの後退距離（m）。
const SLOT_RETREAT: f32 = 0.15;
/// 手ブレ抑制の既定値: レーザー方向が1 tick ごとに前回方向を保持する割合（0 = 抑制なし）。
/// 交差判定もこの方向で行うため、クリック位置の揺れも抑制される。
// ponytail: tick 単位のためリフレッシュレートで効きが変わる。必要なら経過時間ベースに変更する。
pub const POINTER_SMOOTHING: f32 = POINTER_SMOOTHING_MAX;
/// 手ブレ抑制の上限。1だとレーザーが静止する。
pub const POINTER_SMOOTHING_MAX: f32 = 0.998;
/// 手ブレ抑制を緩和する角度（度）の既定値と範囲。抑制レーザーが手の方向からこの角度遅延すると抑制が半減する。
/// 静止時は強く抑制し、大きな移動時は遅延を防ぐ。小さすぎると手ブレの揺れだけで抑制が崩壊する
/// （強い抑制ほど遅延が蓄積するため、抑制を強めても効果がなくなる）。
pub const POINTER_RELEASE_DEG: f32 = 11.25;
pub const POINTER_RELEASE_DEG_MIN: f32 = 0.5;
pub const POINTER_RELEASE_DEG_MAX: f32 = 45.0;
/// 手首の時計を見ているとみなす角度（度。[`Overlay::gazed`]）の既定値・範囲・刻み。頭の正面からパネルの中心までの角度が
/// これより小さいと見ている。既定は眼球運動の余裕を込めて45°。
pub const GAZE_ANGLE_DEG: f32 = 45.0;
pub const GAZE_ANGLE_DEG_MIN: f32 = 15.0;
pub const GAZE_ANGLE_DEG_MAX: f32 = 90.0;
pub const GAZE_ANGLE_DEG_STEP: f32 = 5.0;
/// プレス後、プレス点がレーザーからこの角度（rad、2°）ずれるまでプレス位置に固定する。
/// トリガー操作時の手ブレでクリックの逸脱やスワイプ誤認を防止する。
// ponytail: 固定値。感度が合わなければここを調整する。
const CLICK_SLOP: f32 = 0.035;
/// 運んでいるものの表示（[`Overlay::set_carry`]）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carry {
    /// 表示の幅（m）。`relative` なら、頭から 1m 先での幅。
    pub width: f32,
    /// コントローラーの前に置く距離（m）。
    pub distance: f32,
    /// 頭からの距離に比例してサイズを変え、見かけのサイズを保つ（ナビゲーションバーと同じ）。`false` なら `width` のまま。
    pub relative: bool,
    /// 指している別のミラーリングパネル。あるときはその面に吸着し、無ければ（ゲームへ送るとき）指先に浮かせる。
    pub over: Option<PanelId>,
}

/// 今 tick のレーザー情報。
#[derive(Debug, Clone, Copy)]
struct Ray {
    /// コントローラーの姿勢。
    hand: Pose,
    /// レーザー: 位置はコントローラー、向きは手ブレ抑制適用済み。交差判定もこれで行う。
    aim: Pose,
    len: f32,
    /// 交差したパネルとトラッキング空間での交点。
    hit: Option<(PanelId, Vec3)>,
}

impl Panel {
    /// 重なりのためにずらす前の姿勢。姿勢から相対位置を再計算するときはこちらを使う（ずらした量を要望に混ぜない）。
    fn unlifted(&self) -> Pose {
        self.pose * Pose::new(Vec3::NEG_Z * self.lift, Quat::IDENTITY)
    }

    /// 確定した描画順（大きいほど手前。[`Overlay::place_layers`]）。
    pub fn draw_order(&self) -> u32 {
        self.surface.sort()
    }

    /// 保持している外部画像をランタイムが取り込めなかった（[`Surface::refused`]）。
    pub fn refused(&self) -> bool {
        self.surface.refused()
    }

    /// 重なる下のパネルより手前にするために、要望の位置から手前へずらした量（m）。
    pub fn lifted(&self) -> f32 {
        self.lift
    }

    /// 影の余白を除いた面の大きさ（m）。
    pub fn face_size(&self) -> Vec2 {
        self.size - Vec2::splat(2.0 * face_margin(self))
    }

    /// 表示中: アニメーションが有効で、画像があり、隠れていない。
    pub fn shows_motion(&self) -> bool {
        self.animates() && self.surface.has_texture() && !self.hidden
    }

    /// 現在表示している姿勢（[`Overlay::set_view`]）。
    pub fn shown_pose(&self) -> Pose {
        self.view.and_then(|v| v.pose).unwrap_or(self.pose)
    }

    /// 実寸に対する、現在の表示サイズの倍率。
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// いる空間の縮尺（[`Overlay::attach_to_hand`] で手の中にある間のほかは1）。
    pub fn space(&self) -> f32 {
        self.space
    }

    /// アニメーション反映後の表示サイズ。中心の位置・姿勢は不変。
    pub fn displayed_size(&self) -> Vec2 {
        if self.fade_only {
            return self.size * self.zoom;
        }
        self.size * self.zoom * (0.75 + 0.25 * self.opacity)
    }

    /// ランタイムのオーバーレイの幅（m）。通常は [`Panel::displayed_size`] の幅と同じ。解像度を変えてから新しい画像が届くまでは、
    /// 表示中の画像を引き伸ばさないよう、その画像を描いたときの幅にする。
    pub(crate) fn overlay_width(&self) -> f32 {
        let drawn = self.drawn_width.unwrap_or(self.resolution.0);
        self.displayed_size().x * drawn as f32 / self.resolution.0 as f32
    }

    /// パネル上のピクセル座標（左上原点）をトラッキング空間の点に変換する。交差判定の逆変換。
    pub fn pixel_to_world(&self, px: Vec2) -> Vec3 {
        let (w, h) = (self.resolution.0 as f32, self.resolution.1 as f32);
        let local = Vec3::new(
            (px.x / w - 0.5) * self.displayed_size().x,
            (0.5 - px.y / h) * self.displayed_size().y,
            0.0,
        );
        self.pose.transform_point(local)
    }

    /// ランタイム側オーバーレイ ID。実ランタイムからの描画リードバック確認用。
    pub fn overlay_id(&self) -> OverlayId {
        self.surface.id()
    }
}

/// 座標はパネルのピクセル単位、原点は左上。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointerEvent {
    Move {
        pos: Vec2,
    },
    Down {
        pos: Vec2,
    },
    Up {
        pos: Vec2,
    },
    DownButton {
        pos: Vec2,
        button: input::ClickButton,
    },
    UpButton {
        pos: Vec2,
        button: input::ClickButton,
    },
    Scroll {
        pos: Vec2,
        delta: Vec2,
    },
    Leave,
}

impl PointerEvent {
    /// 右・中ボタンの押下と解放を、通常（左）の押下と解放にする。ほかはそのまま。
    pub fn primary(self) -> Self {
        match self {
            Self::DownButton { pos, .. } => Self::Down { pos },
            Self::UpButton { pos, .. } => Self::Up { pos },
            other => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiEvent {
    pub panel: PanelId,
    pub hand: Hand,
    pub event: PointerEvent,
}

#[derive(Debug, Default)]
struct HandState {
    hover: Option<PanelId>,
    select: bool,
    button: input::ClickButton,
    grab_held: bool,
    /// 前 tick でトリガー押下中だったか（押下開始検出用）。
    pressed: bool,
    /// 外側プレスで子を閉じた押下。リリースまで下層パネルへイベントを送らない（親のボタン誤押下を防止）。
    swallow: bool,
    menu: bool,
    /// グラブ移動中のパネル・手基準の相対姿勢・レーザー沿い距離・基準から見たパネル姿勢・リサイズ可否。
    /// 基準（手で動かす対象）は通常パネル自体（`Pose::IDENTITY`）。[`grab_target`] が決定する。
    dragging: Option<(PanelId, Pose, f32, Pose, bool)>,
    /// `dragging` の手基準の相対姿勢を、頭へ向けるグラブ方式（[`Panel::grab_faces_hmd`]）で決めたか。グラブ途中で
    /// 方式が変わったら、現在の姿勢から持ち直す。
    facing: bool,
    /// 指したパネルそのものをグラブしている（バーや子をグラブして持ち主・親が動くのではない）。[`Drag::direct`]。
    direct: bool,
    /// グラブ開始時のサイズとグラブ基準（グラブ取り消し時の復帰用。[`Overlay::set_locked`]）。
    before: (Vec2, Option<Pose>),
    /// ドラッグ表示の幅（m）。ドラッグ中のみ有効。
    drag: Option<f32>,
    /// 運んでいるものの表示（[`Overlay::set_carry`]）。行き先のミラーリングパネルの上ではその面に吸着し、
    /// それ以外はコントローラーに従う。吸着中はポインターを残し、それ以外はポインターとツールチップを隠す。
    carry: Option<Carry>,
    /// 運んでいるものの表示位置。コントローラーの姿勢と表示姿勢（[`Overlay::update_hand`] が毎 tick 滑らかに進める）。
    drag_pose: Option<(Pose, Pose)>,
    /// グラブ中のトリガーリサイズ時における前 tick の手の位置。
    scaling: Option<Vec3>,
    /// レーザーを描かない（[`Overlay::hide_laser`]。トリガーを離すまで）。
    hide_laser: bool,
    /// レーザーの不透明度の遷移（[`Overlay::place_pointers`]）。`None` は一度も隠していない（不透明）。
    laser_fade: Option<Transition>,
    /// 前 tick に描画したレーザーの向き。非表示時は `None`（次回表示時は補間せず即座に合わせる）。
    drawn: Option<Quat>,
    /// 今 tick のレーザー。コントローラー不可視または交点なしの場合は `None`。
    ray: Option<Ray>,
    /// プレス中のキャプチャーを解除した状態（リリースまで）。
    free: bool,
    /// キャプチャーしたパネルを押したまま指している、別のキャプチャーするパネル（[`Overlay::drag_over`]）。
    over: Option<(PanelId, Vec2)>,
    /// プレス位置（ピクセル）とトラッキング空間での点。[`CLICK_SLOP`] を超過するかリリースするまで保持。
    press: Option<(Vec2, Vec3)>,
    /// ツールチップの配置方向（毎 tick 更新）。
    anchor: Anchor,
    /// 差し込まれたジェスチャーが決めた、グラブ中のパネルの配置先（[`Gesture::drag`]）。
    steer: Option<Steer>,
    /// グラブ中の子が親の面に吸着している（[`Parent::surface`]）。吸着時点の、親から見た手の奥行きと
    /// レーザー沿いの距離。
    surface: Option<(f32, f32)>,
    /// 指している角（パネルと角の向き。[`corner_at`]）。毎 tick 更新する。
    corner: Option<(PanelId, Vec2)>,
    /// 角をグラブしてリサイズ中。
    stretch: Option<Stretch>,
    /// この手の角の線（[`Pointer::Corner`]）の表示進行度。
    line: Line,
}

impl HandState {
    /// パネルか、その角をグラブしている。
    fn holds_panel(&self) -> bool {
        self.dragging.is_some() || self.stretch.is_some()
    }
}

/// 位置トランジション: `from` から `to` へ移動する。`to` が `None` なら毎 tick 算出される配置先（ドッキングスロット）へ向かう。
#[derive(Debug)]
struct Glide {
    from: Pose,
    to: Option<Pose>,
    tween: Animation,
    last: Instant,
}

#[derive(Debug, Default)]
pub struct Overlay {
    /// 見た目を決める値（[`Overlay::set_style`]）。
    style: Style,
    /// 最後に手前へ出した順番（`layers::raise`）。
    raises: u64,
    // shortcut: 閉じた ID の記録は終了まで残す。メモリーが問題になれば世代付き ID に移行する。
    panels: Vec<Panel>,
    /// 未解放パネルのみ。ID 履歴は `panels` に残すが、毎 tick の走査対象はこちらのみ。
    present: Vec<PanelId>,
    hands: HashMap<Hand, HandState>,
    /// 直前 tick で検出されたトラッカー ID（アタッチ先候補）。
    trackers: Vec<String>,
    /// 直前 tick で骨格トラッキング入力が得られた手。
    skeletons: Vec<HandSkeleton>,
    /// 直前 tick の各コントローラー入力状態。
    controllers: Vec<ControllerState>,
    quit: bool,
    /// 直前 tick の HMD 姿勢。
    hmd: Pose,
    /// プレス中のポインターキャプチャーを使用するか（[`Overlay::set_capture`]）。
    capture: bool,
    /// 手ブレ抑制値（[`POINTER_SMOOTHING`]）。`None` で既定値。
    smoothing: Option<f32>,
    /// レーザーの可視長（[`LASER_LENGTH`]）。`None` で既定値。
    laser_length: Option<f32>,
    /// 手ブレ抑制緩和角度（度。[`POINTER_RELEASE_DEG`]）。`None` で既定値。
    release_deg: Option<f32>,
    /// ポインターサイズ倍率（[`Overlay::set_cursor_scale`]）。`None` で等倍。
    cursor_scale: Option<f32>,
    /// レーザーがパネルを指している間も、その手のゲームへの入力を通す（[`Overlay::set_block_input`]）。既定（`false`）は遮断する。
    /// 暗転中はこの値によらず遮断する。
    pass_input: bool,
    /// 暗転の濃さ（[`Overlay::set_veil_opacity`]）。`None` で既定値 [`VEIL`]。
    veil_opacity: Option<f32>,
    /// 見ているとみなす角度（度。[`Overlay::set_gaze_angle`]）。`None` で既定値 [`GAZE_ANGLE_DEG`]。
    gaze_deg: Option<f32>,
    /// UI スケール（[`Overlay::set_scale`]）。`None` で等倍。
    scale: Option<f32>,
    /// 動きを止める（[`Overlay::set_reduced_motion`]）。新しく開くパネルにも適用する。
    reduced_motion: bool,
    /// UI の明るさ（[`Overlay::set_brightness`]）。`None` でそのまま（1）。
    brightness: Option<f32>,
    /// 今 tick で手ブレ抑制が有効（ポインターをデバイス追従ではなくワールド配置にする）。
    steadied: bool,
    animations: HashMap<PanelId, (Animation, Instant)>,
    /// 空間を移ったパネルの表示倍率のトランジション（[`Panel::zoom`]。始めの倍率・進行・時計）。
    zooms: HashMap<PanelId, (f32, Animation, Instant)>,
    /// 今 tick で外側プレスにより閉じる子パネル。
    dismissed: Vec<PanelId>,
    /// 親パネルの暗転アニメーション。
    dims: HashMap<PanelId, (Animation, Instant)>,
    /// 位置トランジション（ドッキング / ドッキング解除時の移動）。
    glides: HashMap<PanelId, Glide>,
    /// パネル外でのトリガー押下回数（[`Overlay::outside_presses`]）。
    outside_presses: u32,
    /// 空間全体の暗転状態。
    veil: Veil,
    /// 手ごとの OS のマウスカーソルサーフェスと送信済み画像。初回表示時に生成する。
    os_cursors: HashMap<Hand, (Surface, Option<Arc<Cursor>>)>,
    /// 前 tick の時刻と経過秒数（[`TICK_MIN`]〜[`TICK_MAX`] にクランプ）。
    last_tick: Option<Instant>,
    dt: f32,
    /// この tick のスティックのスクロール量の倍率。
    scroll_scale: f32,
    /// ドッキングスロット: 持ち主と上端に立てる角度（[`Overlay::set_dock_slot`]）。
    dock_slot: Option<(PanelId, f32)>,
    /// ドッキング解除（`false`）・ドッキング（`true`）されたパネル（[`Overlay::take_dock_changes`] で取得）。
    dock_changes: Vec<(PanelId, bool)>,
    /// グラブしたままスロットから抜けた（`false`）・吸着した（`true`）パネル（[`Overlay::take_dock_snaps`] で取得）。
    /// 表示中の独立パネルをグラブせずにドッキングしたときも `true` で追加される（[`Overlay::set_parent`]）。
    dock_snaps: Vec<(PanelId, bool)>,
    /// この tick に離したパネルと、その手（[`Gesture::released`]）。
    released: Vec<(Hand, PanelId)>,
    /// 角をグラブしてリサイズしているパネルの代替プレート（[`Overlay::place_stand_ins`]）。
    stand_ins: HashMap<PanelId, StandIn>,
    /// アプリが差し込んだジェスチャー、写し取りのリクエスト、この tick に両手の操作を止めているか（[`Overlay::hold_hands`]）と、
    /// 止めたときに離れたパネルへ送るイベント。
    gestures: Gestures,
    snapshot: Snapshot,
    hands_held: bool,
    left: Vec<UiEvent>,
    /// 表示を限っている間、残すパネル（[`Overlay::set_isolation`]）。`None` なら限らない。
    isolation: Option<Vec<PanelId>>,
    /// 呼び出し中か（[`Overlay::set_summoned`]）と、呼び出したときの頭の向き。
    summoned: bool,
    summon_head: Pose,
}

/// 空間全体の暗転幕（[`Overlay::set_veil`]）。
#[derive(Debug, Default)]
struct Veil {
    /// HMD にアタッチした黒色幕。初回暗転時に生成する。
    surface: Option<Surface>,
    /// 現在の不透明度と遷移先。
    opacity: f32,
    to: f32,
    fade: Option<(Animation, Instant)>,
    /// ゲームへの入力を遮断中の手（左, 右。バックエンドへ最後に送信した値）。
    blocked: (bool, bool),
}
