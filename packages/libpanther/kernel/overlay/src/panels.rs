//! パネルの追加・クローズ・非表示とパネル単位の設定（アタッチ・ロック・配置・サイズ・ポインター・キャプチャー）。

use super::*;

/// ハンドアタッチパネル（[`Overlay::attach_to_hand`]）の面下端とレーザー発射点との隙間（m）。下部のナビゲーションバー
/// （腕の先端で約 2cm）がコントローラーに重ならず収まる距離。
// ponytail: 目分量。バーがコントローラーに重なる・離れすぎて見えればこの値で調整。
const HAND_GAP: f32 = 0.03;
/// 手の空間の縮尺。ダッシュボードや切り離した空間を1とした、手に持ったパネルがいる世界のサイズ
/// （[`Overlay::attach_to_hand`]。腕の先端では、等倍のままだと視界からはみ出す）。どのパネルも同じ比率なので、
/// パネル同士のサイズ比は変わらず、手の中で変えたサイズは外へ出ても比率のまま残る。
// ponytail: 目分量（ダッシュボードのパネル（幅 1.024m）が手の中で約 0.41m になる）。大きすぎる・小さすぎればこの値で調整。
pub(crate) const HAND_SCALE: f32 = 0.4;
/// ハンドアタッチパネルをコントローラー面から手前（天面側）へ起こす角度。手首を完全に起こさなくても表面が見える。
const HAND_TILT: f32 = std::f32::consts::FRAC_PI_4;

impl Overlay {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_panel(
        &mut self,
        vr: &mut dyn VrBackend,
        key: &str,
        pose: Pose,
        size: Vec2,
        resolution: (u32, u32),
    ) -> Result<PanelId, VrError> {
        // サイズは等倍設計で渡される。UI スケールはここで適用する（[`Self::set_scale`]）。
        let size = size * self.scale();
        let mut surface = Surface::new(vr, key, size.x, pose)?;
        surface.set_sort(vr, WORLD_SORT);
        self.panels.push(Panel {
            raised: 0,
            pose,
            size,
            resolution,
            drawn_width: None,
            margin: self.style.panel.margin,
            attached: None,
            locked: false,
            resizable: true,
            corner_resize: None,
            reach: None,
            grab_anchor: None,
            grab_face_hmd: true,
            closed: false,
            hidden: false,
            hidden_self: false,
            follows_summon: false,
            stashed: None,
            awaiting: None,
            reveal_started: None,
            streamed: false,
            pointer: None,
            animated: true,
            still: self.reduced_motion,
            veil: false,
            dimmed: false,
            stay_awake: false,
            pass_through: false,
            open_top: 0.0,
            round: None,
            input_blocked: false,
            fade_only: false,
            capture: false,
            os_cursor: None,
            parent: None,
            nav_bar_of: None,
            nav_bar_size: size,
            space: 1.0,
            zoom: 1.0,
            view: None,
            pinned: None,
            awake: 1.0,
            wake: Transition::rest(1.0),
            pointed_at: Instant::now(),
            offset: Pose::IDENTITY,
            shade: self.shade(false),
            dim: 0.0,
            dim_to: 0.0,
            opacity: 1.0,
            stand_in: 0.0,
            surface,
            depth: None,
            lift: 0.0,
            follow: None,
            lazy_follow: None,
            dockable: false,
        });
        let id = self.panels.len() - 1;
        self.present.push(id);
        Ok(id)
    }

    /// プレス中のポインターキャプチャー（はみ出してもスライド継続）の有効化。タッチ方式で使用する。
    pub fn set_capture(&mut self, capture: bool) {
        self.capture = capture;
    }

    pub fn set_panel_capture(&mut self, id: PanelId, capture: bool) {
        self.panels[id].capture = capture;
    }

    /// キャプチャー元の解像度に合わせてパネルの幅を維持しアスペクト比のみ変更する（スロットパネルは高さを維持）。
    pub fn set_content_resolution(&mut self, id: PanelId, resolution: (u32, u32)) {
        assert!(resolution.0 > 0 && resolution.1 > 0);
        let p = &mut self.panels[id];
        (p.resolution, p.drawn_width) = (resolution, None);
        let aspect = resolution.1 as f32 / resolution.0 as f32;
        // スロットパネル（ダッシュボードにドッキングしたもの）は高さを統一するため、縦を保って横を合わせる。
        if p.parent.is_some_and(|q| q.slot.is_some()) {
            p.size.x = p.size.y / aspect;
        } else {
            p.size.y = p.size.x * aspect;
        }
    }

    /// 解像度を変えずに、幅を `factor` 倍にする。高さは次の [`Overlay::set_content_resolution`] で縦横比に合わせる。
    /// ドッキングパネルは高さを統一するため変更しない。
    pub fn scale_width(&mut self, vr: &mut dyn VrBackend, id: PanelId, factor: f32) {
        let p = &mut self.panels[id];
        if factor == 1.0 || p.parent.is_some_and(|q| q.slot.is_some()) || p.surface.released() {
            return;
        }
        p.size.x *= factor;
        p.surface.set_width(vr, p.overlay_width());
    }

    /// 現在のアスペクト比のまま高さを `height`（m。等倍設計値で UI スケールと今いる空間の縮尺が適用される）に揃える。
    pub fn fit_height(&mut self, vr: &mut dyn VrBackend, id: PanelId, height: f32) {
        if !height.is_finite() || height <= 0.0 {
            return;
        }
        let height = height * self.length_scale(id);
        let p = &mut self.panels[id];
        p.size = Vec2::new(
            height * p.resolution.0 as f32 / p.resolution.1 as f32,
            height,
        );
        p.surface.set_width(vr, p.overlay_width());
    }

    /// `hand` のプレス中キャプチャーを解除する（ドラッグ＆ドロップで他パネルへ搬送可能にする）。リリースで復帰。
    pub fn release_capture(&mut self, hand: Hand) {
        self.hands.entry(hand).or_default().free = true;
    }

    /// 等倍設計の長さを `id` の実寸にする倍率（UI スケール × 今いる空間の縮尺）。
    fn length_scale(&self, id: PanelId) -> f32 {
        self.scale() * self.panels[id].space
    }

    /// `id` とその子を、縮尺 `space` の空間へ移す（1 = ダッシュボードや切り離した空間、[`HAND_SCALE`] = 手の中）。
    /// 大きさと、その空間の中の長さ（グラブ基準・親からの位置）に縮尺の比を掛ける。中心は動かさない。
    /// ポップオーバー（[`Parent::popover`]）は持ち主ではなくナビゲーションバーに合わせた大きさなので移さない。
    /// 大きさの変化は見た目だけ `motion` で移動に合わせて移す（[`Panel::zoom`]）。目の前で急に大きく・小さくならない。
    pub(crate) fn set_space(
        &mut self,
        vr: &mut dyn VrBackend,
        id: PanelId,
        space: f32,
        motion: Curve,
    ) {
        let p = &mut self.panels[id];
        let ratio = space / p.space;
        if ratio == 1.0 {
            return;
        }
        p.space = space;
        p.size *= ratio;
        // 見た目は今の大きさのまま、実寸に向かって移す。見えていなければその場で切り替える。
        if p.animates() && p.surface.has_texture() && !p.hidden {
            p.zoom /= ratio;
            let from = p.zoom;
            self.zooms
                .insert(id, (from, Animation::new(0.0, 1.0, motion), Instant::now()));
        } else {
            p.zoom = 1.0;
            self.zooms.remove(&id);
        }
        let p = &mut self.panels[id];
        p.offset.position *= ratio;
        if let Some(anchor) = &mut p.grab_anchor {
            anchor.position *= ratio;
        }
        p.surface.set_width(vr, p.overlay_width());
        // グラブしている手が保持している長さ（基準から見た位置と、取り消しで戻すサイズ）も同じ空間にする。
        for h in self.hands.values_mut() {
            if let Some((_, _, _, pivot, _)) = h.dragging.as_mut().filter(|d| d.0 == id) {
                pivot.position *= ratio;
                h.before.0 *= ratio;
                if let Some(anchor) = &mut h.before.1 {
                    anchor.position *= ratio;
                }
            }
        }
        for c in self.children(id) {
            self.set_space(vr, c, space, motion);
        }
    }

    /// パネルを `device` にアタッチする。以降の tick で `device` の姿勢 * `offset` に追従する。
    /// アタッチ中のパネルをグラブして移動するとリリース位置でオフセットが再計算される。
    /// 大きさと `offset` は等倍の空間の値（手の空間に入るのは [`Self::attach_to_hand`] だけ）。
    // 追従はランタイムに委譲可能なら委譲する（`VrBackend::set_overlay_pose_relative`）。
    // ponytail: 委譲不可（OpenXR）の場合は tick の姿勢を送るため1フレーム遅延する。
    pub fn attach(&mut self, vr: &mut dyn VrBackend, id: PanelId, device: Device, offset: Pose) {
        if self.panels[id].parent.is_none() {
            self.set_space(vr, id, 1.0, self.style.shift);
        }
        self.follow_device(id, device, offset);
    }

    fn follow_device(&mut self, id: PanelId, device: Device, offset: Pose) {
        self.panels[id].attached = Some((device, offset));
        // ドッキング解除時のトランジションが残っていれば中止し、即座にアタッチ先に配置する。
        self.glides.remove(&id);
    }

    /// パネルを `hand` のコントローラーにアタッチする。レーザー発射点を根元に前方へ伸ばし（上から見るとコントローラー先端に
    /// 面がある）、手前へ [`HAND_TILT`] 起こす。手を起こすと直立して表面が見える。面下端の左右中央が面に沿って
    /// 根元から [`HAND_GAP`] の位置に来る。パネルは手の空間（[`HAND_SCALE`]）に入り、手から出る（[`Self::detach`]・
    /// 親へドッキングする）と等倍の空間のサイズに戻る。
    pub fn attach_to_hand(&mut self, vr: &mut dyn VrBackend, id: PanelId, hand: Hand) {
        let device = Device::Controller(hand);
        let p = &self.panels[id];
        let moved = p.parent.is_none()
            && (p.space != HAND_SCALE || p.attached.as_ref().is_none_or(|(d, _)| *d != device));
        self.set_space(vr, id, HAND_SCALE, self.style.shift);
        let p = &self.panels[id];
        // 表面（`+Z`）をコントローラー天面（`+Y`）へ、上（`+Y`）を前方（`-Z`）へ向けてから上を天面側へ起こす。
        let lay = Quat::from_rotation_x(HAND_TILT - std::f32::consts::FRAC_PI_2);
        let reach = p.size.y / 2.0 - face_margin(p) + HAND_GAP;
        let offset = Pose::new(lay * Vec3::Y * reach, lay);
        self.follow_device(id, device, offset);
        if moved {
            self.jump(id);
        }
    }

    /// アタッチを解除する。手に持っていたなら等倍の空間の大きさに戻るが、手元で大きくならないよう、頭から見た
    /// 見かけの大きさを保つ距離まで遠ざけながら（その間に大きさを移す）離す。手以外に付けていたパネルはその場に残る。
    pub fn detach(&mut self, vr: &mut dyn VrBackend, id: PanelId) {
        let p = &mut self.panels[id];
        p.attached = None;
        if p.parent.is_some() {
            return;
        }
        let ratio = 1.0 / p.space;
        let held = self.grabbed(id);
        let p = &self.panels[id];
        if ratio > 1.0 && !held {
            let eye = self.hmd.position;
            let to = Pose::new(eye + (p.pose.position - eye) * ratio, p.pose.orientation);
            self.glide_to(id, Some(to), self.style.shift);
        }
        self.set_space(vr, id, 1.0, self.style.shift);
    }

    /// `id` を `owner` のナビゲーションバーにする。以降は毎 tick 持ち主の下端左右中央にバーの上端左右中央を
    /// 合わせて配置する。現在の `size` を頭から 1m 先でのサイズとし、距離に比例して拡大する（ツールチップと同様）。
    /// 自分自身・クローズ済みパネル・親を持つパネルは持ち主に指定不可（何もしない）。
    /// 親と持ち主の両方に追従させると、配置と表示状態の決め方が衝突する。
    pub fn set_nav_bar(&mut self, _vr: &mut dyn VrBackend, id: PanelId, owner: PanelId) {
        if self
            .panels
            .get(id)
            .is_none_or(|p| p.closed || p.parent.is_some())
            || self.panels.get(owner).is_none_or(|p| p.closed)
            || depends_on(&self.panels, owner, id)
        {
            return;
        }
        let p = &mut self.panels[id];
        p.nav_bar_of = Some(owner);
        p.nav_bar_size = p.size;
        p.attached = None;
    }

    /// パネルをその姿勢に配置する（次の tick でランタイムへ送信）。アタッチ中ならアタッチ先に戻される。
    pub fn set_pose(&mut self, id: PanelId, pose: Pose) {
        self.panels[id].pose = pose;
    }

    /// 頭の向き（ヨーのみ）と歩行に緩やかに追従させる（`None` で解除）。アタッチより優先する。グラブ中は手に従う。
    pub fn set_lazy_follow(&mut self, id: PanelId, follow: Option<LazyFollow>) {
        // 出ているパネルを付いてこさせるときは、最初に頭の正面へ置き直す動きを滑らかにする。
        if follow.is_some() {
            self.glide_to(id, None, self.style.shift);
        }
        self.panels[id].lazy_follow = follow;
    }

    /// 等倍設計の姿勢 `pose` にパネルを配置する。グラブ基準（[`Self::set_grab_anchor`]）があれば基準が等倍時と
    /// 同じ位置に来るよう配置する（[`anchored`]）。無ければ [`Self::set_pose`] と同じ。
    pub fn place(&mut self, id: PanelId, pose: Pose) {
        // デタッチした姿勢へ向かうトランジションは打ち切る。
        self.glides.remove(&id);
        self.panels[id].pose = self.placed(id, pose);
    }

    /// [`Self::place`] と同じ所へ、今の位置から滑らかに移す（[`Style::shift`]）。見えていなければその場で置く。
    pub fn move_to(&mut self, id: PanelId, pose: Pose) {
        self.glides.remove(&id);
        self.glide_to(id, Some(self.placed(id, pose)), self.style.shift);
    }

    /// 等倍設計の姿勢 `pose` に置くときの、パネルの実際の姿勢（[`Self::place`]）。
    fn placed(&self, id: PanelId, pose: Pose) -> Pose {
        let scale = self.length_scale(id);
        match self.panels[id].grab_anchor {
            // 保持している基準は UI スケールと空間の縮尺を適用した後の値。
            Some(a) => anchored(pose, Pose::new(a.position / scale, a.orientation), scale),
            None => pose,
        }
    }

    /// グラブ移動を禁止する（`false` で解除）。レーザー操作はそのまま使用可能。
    /// グラブ中にロックするとグラブを取り消す（アタッチ中ならグラブ前のオフセットに復帰。サイズもグラブ前に復帰）。
    /// 角を掴んで大きさを変えている途中なら、その大きさは確定せずに捨てる。
    pub fn set_locked(&mut self, vr: &mut dyn VrBackend, id: PanelId, locked: bool) {
        self.panels[id].locked = locked;
        if !locked {
            return;
        }
        for h in self.hands.values_mut() {
            if h.dragging.is_some_and(|d| d.0 == id) {
                h.dragging = None;
                h.scaling = None;
                let p = &mut self.panels[id];
                (p.size, p.grab_anchor) = h.before;
                p.surface.set_width(vr, p.overlay_width());
            }
            if h.stretch.is_some_and(|s| s.panel == id) {
                h.stretch = None;
            }
        }
    }

    /// アタッチ状態でグラブ移動できる範囲をアタッチ先から `reach` m 以内に制限する（`None` で無制限）。
    pub fn set_reach(&mut self, id: PanelId, reach: Option<f32>) {
        self.panels[id].reach = reach;
    }

    /// グラブ時にパネル本体ではなく `anchor`（パネルローカルの姿勢）を手で移動して頭方向を向け、パネルはそこに追従する。
    /// ダッシュボードはドッキングパネルがなくてもパネルの立ち位置を基準に移動する。`anchor` の位置は等倍設計値で
    /// UI スケールが適用される。
    pub fn set_grab_anchor(&mut self, id: PanelId, anchor: Option<Pose>) {
        let scale = self.length_scale(id);
        self.panels[id].grab_anchor = anchor.map(|a| Pose::new(a.position * scale, a.orientation));
    }

    /// グラブ移動時に表面を HMD（頭）方向へ向けるかを設定する（既定は `true`）。
    /// `false` にすると HMD の方向を考慮せず、グラブ中のコントローラーの位置と回転にのみ従う。
    pub fn set_grab_face_hmd(&mut self, id: PanelId, face_hmd: bool) {
        self.panels[id].grab_face_hmd = face_hmd;
    }

    /// グラブ基準を `anchor` に変更し、現在の基準（無ければ中心）の位置に新しい基準が来るようパネルを移動する。
    /// レイアウト再構築で基準点が移動しても（キーボード種別変更時のホームポジション）空間上ではその点を維持する。
    /// 向きは不変。位置は等倍設計（[`Self::set_grab_anchor`]）。親・持ち主追従中のパネルは基準のみ変更。
    pub fn move_grab_anchor(&mut self, id: PanelId, anchor: Pose) {
        let anchor = Pose::new(anchor.position * self.length_scale(id), anchor.orientation);
        self.put_grab_anchor(id, anchor);
    }

    /// [`Self::move_grab_anchor`] と同じく基準を付け替える。基準は、パネルの現在のサイズに対する割合 `across`
    /// （中心から右・上へ）の位置。手でサイズを変えたパネルでも、コンテンツ上の同じ点（キーボードのホームポジション）になる。
    /// 基準の向きは今の基準のまま（無ければ回転なし）。
    pub fn move_grab_anchor_across(&mut self, id: PanelId, across: Vec2) {
        let p = &self.panels[id];
        let orientation = p.grab_anchor.map_or(Quat::IDENTITY, |a| a.orientation);
        let anchor = Pose::new((across * p.size).extend(0.0), orientation);
        self.put_grab_anchor(id, anchor);
    }

    /// 実寸の基準 `anchor` へ付け替え、今の基準（無ければ中心）のあった所に新しい基準が来るようにパネルを動かす。
    /// パネルを動かしたときは、掴んでいる手が今の基準を持っているなら、手の持つ基準も付け替える（パネルが手の中で
    /// 跳ねない）。親・持ち主追従中のパネルは動かさないので、手の持つ基準もそのまま（掴んでいる位置がずれない）。
    fn put_grab_anchor(&mut self, id: PanelId, anchor: Pose) {
        let p = &mut self.panels[id];
        let before = p.grab_anchor.unwrap_or(Pose::IDENTITY);
        let fixed = p.pose * before;
        let moved = p.parent.is_none() && p.nav_bar_of.is_none();
        if moved {
            p.pose = fixed * anchor.inverse();
        }
        p.grab_anchor = Some(anchor);
        if !moved {
            return;
        }
        for st in self.hands.values_mut() {
            if let Some((panel, _, _, pivot, _)) = &mut st.dragging
                && *panel == id
                && *pivot == before.inverse()
            {
                *pivot = anchor.inverse();
            }
        }
    }

    /// グラブでリサイズ可能か（ダッシュボードのようにサイズ固定のものは `false`）。
    pub fn set_resizable(&mut self, id: PanelId, resizable: bool) {
        self.panels[id].resizable = resizable;
    }

    /// パネルの解像度（UI のピクセル数）を変更する。1m あたりのピクセル密度を維持し VR 上のサイズも同率で変更する
    /// （ウィンドウ拡大時にコンテンツが縮小せずパネルが拡大する）。中心位置は不変。新しい大きさの画像が届くまでは、今の画像を
    /// 元の大きさのまま表示する（[`Panel::overlay_width`]）。
    pub fn set_resolution(&mut self, vr: &mut dyn VrBackend, id: PanelId, resolution: (u32, u32)) {
        let p = &mut self.panels[id];
        let (w, h) = (resolution.0.max(1), resolution.1.max(1));
        if p.resolution == (w, h) || p.surface.released() {
            return;
        }
        p.size = Vec2::new(
            p.size.x * w as f32 / p.resolution.0 as f32,
            p.size.y * h as f32 / p.resolution.1 as f32,
        );
        // ミラーリング映像は、取得元の大きさが変わらず新しい画像が届かないことがあるため、すぐに合わせる。
        if p.surface.has_texture() && !p.streamed {
            p.drawn_width.get_or_insert(p.resolution.0);
        }
        p.resolution = (w, h);
        p.surface.set_width(vr, p.overlay_width());
    }

    /// パネル単位のアニメーション無効化。再生中に無効化した場合も即座に最終状態にする。
    pub fn set_animated(&mut self, vr: &mut dyn VrBackend, id: PanelId, animated: bool) {
        self.panels[id].animated = animated;
        if !animated {
            self.settle(vr, id);
        }
    }

    /// 動いている途中のものを止め、最終状態にする。
    pub(crate) fn settle(&mut self, vr: &mut dyn VrBackend, id: PanelId) {
        self.animations.remove(&id);
        self.dims.remove(&id);
        let p = &mut self.panels[id];
        p.dim = p.dim_to;
        // 画像を待っている間は、アニメーションを止めても表示しない。
        p.opacity = if p.closed || p.hidden || p.awaiting.is_some() {
            0.0
        } else {
            1.0
        };
        Self::present(vr, p, false);
    }

    /// `id` が表示中（初回描画到着からクローズまで）空間全体を暗転する。暗転・復帰はパネルの出入りと同じ動きで進む。
    /// 幕はパネルより奥に描画するためパネル・レーザーは暗転しない。
    pub fn set_veil(&mut self, id: PanelId, veil: bool) {
        self.panels[id].veil = veil;
    }

    /// ナビゲーションバー `id` を、指していなくても消さずに出しておく（`false` で戻す。眠っていれば出し直す）。
    pub fn set_stay_awake(&mut self, id: PanelId, on: bool) {
        self.panels[id].stay_awake = on;
    }

    /// 子が開いているときと同じ暗さにする（`false` で戻す）。入力は止めない（止めるのは描画側）。
    pub fn set_dimmed(&mut self, id: PanelId, dimmed: bool) {
        self.panels[id].dimmed = dimmed;
    }

    /// レーザーを透過させる（ポイント不可、背後のパネルをポイント可能）。視界端に出す表示専用 HUD 用。
    pub fn set_pass_through(&mut self, id: PanelId, pass: bool) {
        self.panels[id].pass_through = pass;
    }

    /// 上端から `height`（px）までを、レーザーが素通りする空きにする。サイズを変えずに、コンテンツの高さだけが変わるパネル
    /// （候補欄を出し入れするキーボード）で、何も描いていない所に交差しないようにする。
    pub fn set_open_top(&mut self, id: PanelId, height: f32) {
        self.panels[id].open_top = height;
    }

    /// レーザーが交差するのを、面（ウィンドウ全体）に内接する円の中で、半径の比が `round`（0〜1）以上の所だけにする
    /// （`None` で解除）。角や中央に何も描かないパネルで、そこを素通りさせて背後のパネルを指せるようにする。
    pub fn set_round(&mut self, id: PanelId, round: Option<f32>) {
        self.panels[id].round = round;
    }

    /// コンテンツの入力を止める（レーザーは指し、グラブ・角のリサイズ操作は可能。`false` で解除）。
    pub fn set_input_blocked(&mut self, id: PanelId, blocked: bool) {
        self.panels[id].input_blocked = blocked;
    }

    /// 出入り（開く・クローズ・非表示・再表示）を不透明度のみにする（`false` で解除）。サイズを75%〜100%に変えず
    /// ドッキングパネルのように後退しない。移動方向はコンテンツ（GPUI）が描画するパネル（通知トースト）に委ねる。
    pub fn set_fade_only(&mut self, id: PanelId, fade_only: bool) {
        self.panels[id].fade_only = fade_only;
    }

    /// `hand` のレーザーを描画するパネルにする。以降は交差判定対象外になり毎 tick レーザーに合わせて配置される。
    pub fn set_pointer(&mut self, vr: &mut dyn VrBackend, id: PanelId, hand: Hand, part: Pointer) {
        self.set_animated(vr, id, false);
        let p = &mut self.panels[id];
        p.pointer = Some((hand, part));
        let sort = match part {
            Pointer::Laser => LASER_SORT,
            Pointer::Cursor => CURSOR_SORT,
            Pointer::Drag => DRAG_SORT,
            Pointer::Tooltip => TOOLTIP_SORT + tooltip_step(hand),
            Pointer::Mark | Pointer::Corner => MARK_SORT,
        };
        // マーカーは、ジェスチャーが表示するまで出さない。
        if part == Pointer::Mark {
            p.opacity = 0.0;
        }
        p.surface.set_sort(vr, sort);
        // レーザーは長さ（幅）のみ変更、太さ（高さ）は生成時のまま。
        if part == Pointer::Laser {
            p.surface.set_height(vr, p.size.y);
        }
    }

    /// `id` を手 `hand` でポイント中、その手のポインターを OS のマウスカーソル `cursor`（パネルと同縮尺、ホットスポットを交点に）に
    /// 差し替える（もう片方の手は通常のポインターのまま）。`None` で復帰。
    pub fn set_os_cursor(&mut self, id: PanelId, cursor: Option<(Hand, Arc<Cursor>)>) {
        self.panels[id].os_cursor = cursor;
    }

    /// `hand` でドラッグ中、ドラッグ表示（[`Pointer::Drag`] パネル）を幅 `width_m` で表示する。`None` で非表示。
    pub fn set_drag(&mut self, hand: Hand, width_m: Option<f32>) {
        self.hands.entry(hand).or_default().drag = width_m;
    }

    /// `hand` のレーザーを、トリガーを離すまで描画しない（ポインターは表示したまま）。リリースはハンドトラッキング入力で分かるため、戻す呼び出しは不要。
    pub fn hide_laser(&mut self, hand: Hand) {
        self.hands.entry(hand).or_default().hide_laser = true;
    }

    /// `hand` が運んでいるものを `carry` で表示する（[`Pointer::Drag`] パネル）。`None` で非表示。行き先のミラーリングパネルを
    /// 指していればその面に吸着し、無ければコントローラーの前で頭を向く。吸着中はポインターを残し、
    /// それ以外はポインターとツールチップを隠す。
    pub fn set_carry(&mut self, hand: Hand, carry: Option<Carry>) {
        self.hands.entry(hand).or_default().carry = carry;
    }

    /// `hand` がキャプチャーするパネルを押したまま指している、別のキャプチャーするパネルと、その上の位置（ピクセル）。リリースした
    /// tick も返す。
    pub fn drag_over(&self, hand: Hand) -> Option<(PanelId, Vec2)> {
        self.hands.get(&hand)?.over
    }

    /// パネルをクローズする。入力を即座に停止し、最終描画をフェードアウトしてから非表示にする。
    /// フェードアウト完了後にランタイム側のオーバーレイも破棄する（[`VrBackend::destroy_overlay`]）。
    pub fn close(&mut self, vr: &mut dyn VrBackend, id: PanelId) {
        let p = &mut self.panels[id];
        if p.closed {
            return;
        }
        p.closed = true;
        p.awaiting = None;
        self.retreat(id);
        // 子とナビゲーションバーは親と一緒にクローズする。
        let kids: Vec<PanelId> = self
            .present
            .iter()
            .copied()
            .filter(|&c| {
                let q = &self.panels[c];
                q.parent.is_some_and(|q| q.panel == id) || q.nav_bar_of == Some(id)
            })
            .collect();
        for c in kids {
            self.close(vr, c);
        }
        let p = &mut self.panels[id];
        if p.nav_bar_of.is_some() {
            // 持ち主と一緒にフェードアウトし、持ち主が消えたら解放される（place_nav_bars）。
        } else if p.animates() && p.surface.has_texture() && p.opacity > 0.0 {
            self.animations.insert(
                id,
                (
                    Animation::new(p.opacity, 0.0, self.style.exit),
                    Instant::now(),
                ),
            );
        } else {
            self.animations.remove(&id);
            p.opacity = 0.0;
            Self::present(vr, p, false);
        }
        for h in self.hands.values_mut() {
            if h.hover == Some(id) {
                h.hover = None;
            }
            if h.dragging.is_some_and(|d| d.0 == id) {
                h.dragging = None;
            }
        }
    }

    /// 親の上端に立てた画面（[`Parent::slot`]）が見えたまま消えるとき（閉じる・隠す）、フェードアウトしながら後ろへ下がらせる。
    /// 入れ替わりにはまる画面と同じ所で重なってちらつかないように。
    fn retreat(&mut self, id: PanelId) {
        let p = &self.panels[id];
        if !p.parent.is_some_and(|q| q.slot.is_some())
            || !p.animates()
            || p.fade_only
            || p.opacity == 0.0
        {
            return;
        }
        self.glides.insert(
            id,
            Glide {
                from: p.pose,
                to: Some(p.pose * Pose::new(Vec3::NEG_Z * SLOT_RETREAT, Quat::IDENTITY)),
                tween: Animation::new(0.0, 1.0, self.style.exit),
                last: Instant::now(),
            },
        );
    }

    /// パネルを非表示・再表示する。閉じずにフェードアウトし（ビュー・ミラーリング・音声はそのまま）、再表示するとフェードインする。
    /// 隠している間は入力・暗転の対象外。子（固定した画面・ダイアログ）も一緒に隠れ、ナビゲーションバーは持ち主を写す。
    /// 子自身の非表示要求は親と別に保持し、親が表示されても子の要求が残っていれば隠れたままにする。
    pub fn set_hidden(&mut self, vr: &mut dyn VrBackend, id: PanelId, hidden: bool) {
        let Some(p) = self.panels.get_mut(id).filter(|p| !p.closed) else {
            return;
        };
        p.hidden_self = hidden;
        self.refresh_hidden(vr, id);
    }

    /// 表示を `keep` のパネル（とその子）に限る（`None` で戻す）。限っている間は、ほかのパネルを隠し（[`Self::set_hidden`] と
    /// 同じくフェードアウトする。各パネルの非表示要求は別に残るので、戻すと元の表示に戻る）、残したパネルも含めて
    /// レーザー、パネルの操作、差し込まれた操作を止める。限っている間に開いたパネルも隠す。
    pub fn set_isolation(&mut self, vr: &mut dyn VrBackend, keep: Option<Vec<PanelId>>) {
        if self.isolation == keep {
            return;
        }
        let on = keep.is_some();
        self.isolation = keep;
        if on {
            // 掴んでいる途中のパネルは、手に付いたままにしない。
            for h in self.hands.values_mut() {
                h.dragging = None;
                h.scaling = None;
            }
        }
        self.refresh_isolation(vr);
    }

    /// 呼び出しの状態を切り替える。`head` は今の頭の向き（起きていれば水平にならした頭の姿勢。`Pose::leveled`）。
    ///
    /// - 終えるとき: 呼び出しに従うパネル（[`Self::set_follow_summon`]）のうち、独立していて（親もアタッチ先も無い）
    ///   グラブされていないものを隠し、呼び出したときの頭の向きから見た姿勢を保持する。
    /// - 始めるとき: 隠したパネルを、今の頭の向きから見て保持していた姿勢の位置へ再配置してから表示する。向きを変えたり寝転がったり
    ///   してから呼び出しても、前と同じ配置で目の前に出る。
    ///
    /// 隠し方は [`Self::set_hidden`] と同じで、各パネル自身の非表示要求は別に残る。
    pub fn set_summoned(&mut self, vr: &mut dyn VrBackend, on: bool, head: Pose) {
        if self.summoned == on {
            return;
        }
        self.summoned = on;
        let from = std::mem::replace(&mut self.summon_head, head);
        // 掴んでいるパネル（角で大きさを変えている間も含む）と、掴んだ子と一緒に動く親は隠さない。
        let held: Vec<PanelId> = (self.present.iter().copied())
            .filter(|&q| self.grabbed(q))
            .flat_map(|q| std::iter::once(q).chain(crate::family::carried(&self.panels, q)))
            .collect();
        for id in self.present.clone() {
            let p = &self.panels[id];
            if on {
                let Some(rel) = p.stashed else { continue };
                self.glides.remove(&id);
                let p = &mut self.panels[id];
                p.pose = head * rel;
                p.stashed = None;
            } else {
                if !p.follows_summon
                    || p.closed
                    || p.parent.is_some()
                    || p.attached.is_some()
                    || held.contains(&id)
                {
                    continue;
                }
                // 遷移中なら、行き先を保持する。
                let rel = from.inverse() * self.rest_pose(id);
                self.panels[id].stashed = Some(rel);
            }
            self.refresh_hidden(vr, id);
        }
    }

    /// 呼び出し中か（[`Self::set_summoned`]）。
    pub fn summoned(&self) -> bool {
        self.summoned
    }

    /// 呼び出しに従うパネルにする（[`Self::set_summoned`]）。従わなくしたら、隠していてもその場で出す。
    pub fn set_follow_summon(&mut self, vr: &mut dyn VrBackend, id: PanelId, on: bool) {
        let Some(p) = self.panels.get_mut(id).filter(|p| !p.closed) else {
            return;
        };
        p.follows_summon = on;
        if !on && p.stashed.take().is_some() {
            self.refresh_hidden(vr, id);
        }
    }

    /// 呼び出しを終えて隠しているパネルを、今の場所で出す（呼び出しの外で、置き直して見せるとき）。
    pub fn unstash(&mut self, vr: &mut dyn VrBackend, id: PanelId) {
        if self.panels[id].stashed.take().is_some() {
            self.refresh_hidden(vr, id);
        }
    }

    /// 表示を限っているか（[`Self::set_isolation`]）。
    pub fn isolated(&self) -> bool {
        self.isolation.is_some()
    }

    /// 表示を限っている状態を、開いているすべてのパネルに反映する（限っている間は毎 tick。後から開いたパネルのため）。
    pub(crate) fn refresh_isolation(&mut self, vr: &mut dyn VrBackend) {
        for id in self.present.clone() {
            if self.panels[id].parent.is_none() {
                self.refresh_hidden(vr, id);
            }
        }
    }

    /// 表示を限っているために隠すパネルか。子は親に従い、ナビゲーションバーとポインターは持ち主と手に従うので、ここでは隠さない。
    fn isolated_out(&self, id: PanelId) -> bool {
        let p = &self.panels[id];
        self.isolation.as_ref().is_some_and(|keep| {
            !keep.contains(&id)
                && p.parent.is_none()
                && p.nav_bar_of.is_none()
                && p.pointer.is_none()
        })
    }

    /// 自身と親の非表示要求から実際の表示状態を更新する。
    pub(crate) fn refresh_hidden(&mut self, vr: &mut dyn VrBackend, id: PanelId) {
        let p = &self.panels[id];
        let hidden = p.hidden_self
            || p.stashed.is_some()
            || p.parent.is_some_and(|q| self.panels[q.panel].hidden)
            || self.isolated_out(id);
        if p.closed || p.hidden == hidden {
            return;
        }
        let p = &mut self.panels[id];
        p.hidden = hidden;
        if hidden {
            self.retreat(id);
        } else {
            // 隠すときの退き（隠した時の場所へ向かう）が残っていれば、出し直した場所から引き戻さないよう打ち切る。
            self.glides.remove(&id);
        }
        let kids: Vec<PanelId> = self
            .present
            .iter()
            .copied()
            .filter(|&c| self.panels[c].parent.is_some_and(|q| q.panel == id))
            .collect();
        for c in kids {
            self.refresh_hidden(vr, c);
        }
        let p = &mut self.panels[id];
        let to = if hidden { 0.0 } else { 1.0 };
        p.awaiting = None;
        if !hidden {
            p.reveal_started = Some(Instant::now());
        }
        if !hidden
            && p.opacity == 0.0
            && !p.streamed
            && p.nav_bar_of.is_none()
            && p.surface.has_texture()
        {
            // すぐにフェードインすると、非表示前の画像が一瞬表示される。
            self.animations.remove(&id);
            p.awaiting = p.reveal_started;
        } else if p.animates() && p.surface.has_texture() {
            let motion = if hidden {
                self.style.exit
            } else {
                self.style.enter
            };
            self.animations
                .insert(id, (Animation::new(p.opacity, to, motion), Instant::now()));
        } else {
            self.animations.remove(&id);
            p.opacity = to;
            Self::present(vr, p, false);
        }
        if hidden {
            for h in self.hands.values_mut() {
                if h.hover == Some(id) {
                    h.hover = None;
                }
                if h.dragging.is_some_and(|d| d.0 == id) {
                    h.dragging = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
