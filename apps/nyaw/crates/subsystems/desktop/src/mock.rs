//! OS のキャプチャ・入力注入を使わず、上位層から本番と同一のインターフェースで検証する。
use super::*;

pub fn source(name: &str, kind: SourceKind) -> Source {
    Source {
        name: name.into(),
        kind,
        icon: None,
        app: None,
        target: 0,
    }
}

pub fn with_target(mut source: Source, target: isize) -> Source {
    source.target = target;
    source
}

pub struct Controller {
    update: Arc<Mutex<Option<Update>>>,
    input: Receiver<Input>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    rejected: Arc<AtomicBool>,
    min_interval: Arc<AtomicU64>,
    cursor: Arc<Mutex<Option<Arc<Cursor>>>>,
    popups: Arc<Mutex<Arc<[Popup]>>>,
    typing: Arc<AtomicBool>,
    size_limits: Arc<Mutex<Option<SizeLimits>>>,
}

pub fn stream() -> (Stream, Controller) {
    stream_of(None)
}

/// ウィンドウ `window` をキャプチャしているストリーム（[`Stream::window`]）。
pub fn window_stream(window: u64) -> (Stream, Controller) {
    stream_of(Some(window))
}

fn stream_of(window: Option<u64>) -> (Stream, Controller) {
    let update = Arc::new(Mutex::new(None));
    let stop = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(AtomicBool::new(false));
    let rejected = Arc::new(AtomicBool::new(false));
    let min_interval = Arc::new(AtomicU64::new(0));
    let cursor = Arc::new(Mutex::new(None));
    let popups = Arc::new(Mutex::new(Arc::from([])));
    let typing = Arc::new(AtomicBool::new(false));
    let size_limits = Arc::new(Mutex::new(None));
    let (tx, rx) = mpsc::sync_channel(64);
    (
        Stream {
            update: update.clone(),
            input: tx,
            stop: stop.clone(),
            paused: paused.clone(),
            rejected: rejected.clone(),
            min_interval: min_interval.clone(),
            cursor: cursor.clone(),
            pointer: Arc::new(Mutex::new(None)),
            popups: popups.clone(),
            typing: typing.clone(),
            size_limits: size_limits.clone(),
            window,
        },
        Controller {
            update,
            input: rx,
            stop,
            paused,
            rejected,
            min_interval,
            cursor,
            popups,
            typing,
            size_limits,
        },
    )
}

impl Controller {
    pub fn publish(&self, update: Update) {
        *self.update.lock().unwrap() = Some(update);
    }
    /// 要求されている取得の間隔の下限（[`Stream::set_min_interval`]）。
    pub fn min_interval(&self) -> std::time::Duration {
        std::time::Duration::from_nanos(self.min_interval.load(Ordering::Relaxed))
    }
    /// OS カーソルが変更されたことを通知する（[`Stream::cursor`]）。
    pub fn set_cursor(&self, cursor: Option<Cursor>) {
        *self.cursor.lock().unwrap() = cursor.map(Arc::new);
    }
    /// 取得元の手前に出ているメニューが変わったことを通知する（[`Stream::popups`]）。
    pub fn set_popups(&self, popups: Vec<Popup>) {
        *self.popups.lock().unwrap() = popups.into();
    }
    pub fn touches(&self) -> Vec<Touch> {
        self.input
            .try_iter()
            .filter_map(|input| match input {
                Input::Touch(touch) => Some(touch),
                _ => None,
            })
            .collect()
    }
    pub fn buttons(&self) -> Vec<(Touch, Button)> {
        self.input
            .try_iter()
            .filter_map(|input| match input {
                Input::Button(touch, button) => Some((touch, button)),
                _ => None,
            })
            .collect()
    }
    pub fn scrolls(&self) -> Vec<(f32, f32, f32, f32)> {
        self.input
            .try_iter()
            .filter_map(|input| match input {
                Input::Scroll { x, y, dx, dy } => Some((x, y, dx, dy)),
                _ => None,
            })
            .collect()
    }
    /// フォーカス要求を受けた回数（[`Stream::focus`]）。
    pub fn focuses(&self) -> usize {
        self.input
            .try_iter()
            .filter(|input| matches!(input, Input::Focus))
            .count()
    }
    /// 文字を入力する欄にフォーカスが移った・外れたことを通知する（[`Stream::typing`]）。
    pub fn set_typing(&self, typing: bool) {
        self.typing.store(typing, Ordering::Release);
    }
    /// ウィンドウの大きさの範囲が変わったことを通知する（[`Stream::size_limits`]）。
    pub fn set_size_limits(&self, limits: Option<SizeLimits>) {
        *self.size_limits.lock().unwrap() = limits;
    }
    /// 閉じるよう頼まれた回数（[`Stream::close`]）。
    pub fn closes(&self) -> usize {
        self.input
            .try_iter()
            .filter(|input| matches!(input, Input::Close))
            .count()
    }
    /// 頼まれた大きさ（[`Stream::resize`]）。
    pub fn resizes(&self) -> Vec<(u32, u32)> {
        self.input
            .try_iter()
            .filter_map(|input| match input {
                Input::Resize(w, h) => Some((w, h)),
                _ => None,
            })
            .collect()
    }
    pub fn minimizes(&self) -> usize {
        self.input
            .try_iter()
            .filter(|input| matches!(input, Input::Minimize))
            .count()
    }
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    /// 貸し出した画像を取り込めなかったと伝えられたか（[`Stream::reject_external`]）。
    pub fn external_rejected(&self) -> bool {
        self.rejected.load(Ordering::Acquire)
    }
    /// キャプチャの一時停止が要求されているか（[`Stream::set_paused`]）。
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(id: u32, x: f32, y: f32) -> Touch {
        Touch {
            id,
            phase: TouchPhase::Move,
            x,
            y,
        }
    }

    /// 検証用のストリームは本番と同じ入力の検査を通り、受け取る側（[`Controller`]）が操作を種類ごとに取り出せる。
    #[test]
    fn input_reaches_the_controller_after_validation() {
        let (stream, controller) = window_stream(7);
        assert_eq!(stream.window(), Some(7));
        // 範囲の外の座標は、受け付ける範囲（-1〜2）に収める。
        stream.touch(touch(0, 5.0, -5.0)).unwrap();
        let touches = controller.touches();
        assert_eq!(touches.len(), 1);
        assert_eq!((touches[0].x, touches[0].y), (2.0, -1.0));
        stream.button(touch(1, 0.5, 0.5), Button::Right).unwrap();
        let buttons = controller.buttons();
        assert_eq!((buttons[0].0.id, buttons[0].1), (1, Button::Right));
        stream.scroll(0.25, 0.75, 1.0, -2.0).unwrap();
        assert_eq!(controller.scrolls(), vec![(0.25, 0.75, 1.0, -2.0)]);
        stream.focus().unwrap();
        stream.minimize().unwrap();
        stream.close().unwrap();
        stream.resize(800, 600).unwrap();
        assert_eq!(controller.resizes(), vec![(800, 600)]);
        stream.close().unwrap();
        assert_eq!(controller.closes(), 1);
        // 種類ごとの取り出しは、ほかの種類の操作も読み捨てる（呼ぶ順に、その時点までの操作を消費する）。
        assert_eq!(controller.focuses(), 0);
    }

    /// 本番の検査と同じく、接点の番号が 2 以上や有限でない座標は、入力として送らずに失敗する。
    #[test]
    fn invalid_input_is_rejected_and_never_delivered() {
        let (stream, controller) = stream();
        assert!(stream.touch(touch(2, 0.0, 0.0)).is_err());
        assert!(stream.touch(touch(0, f32::NAN, 0.0)).is_err());
        assert!(
            stream
                .button(touch(0, f32::INFINITY, 0.0), Button::Left)
                .is_err()
        );
        assert!(stream.scroll(0.0, 0.0, f32::NAN, 0.0).is_err());
        assert!(controller.touches().is_empty());
        assert!(controller.scrolls().is_empty());
        assert!(!controller.stopped());
    }

    /// 取得の設定と、OS 側の状態（カーソル、メニュー、入力欄、大きさの範囲）が、双方向に伝わる。
    #[test]
    fn settings_and_window_state_cross_between_the_two_ends() {
        let (stream, controller) = stream();
        assert!(!controller.paused());
        stream.set_paused(true);
        assert!(controller.paused());
        assert_eq!(controller.min_interval(), Duration::ZERO);
        stream.set_min_interval(Duration::from_millis(33));
        assert_eq!(controller.min_interval(), Duration::from_millis(33));
        // 初めての通知だけが真になる。
        assert!(!controller.external_rejected());
        assert!(stream.reject_external());
        assert!(!stream.reject_external());
        assert!(controller.external_rejected());

        assert!(stream.cursor().is_none());
        assert!(stream.popups().is_empty());
        assert!(!stream.typing());
        assert_eq!(stream.size_limits(), None);
        controller.set_typing(true);
        assert!(stream.typing());
        let limits = SizeLimits {
            min: (10, 20),
            max: (0, 0),
        };
        controller.set_size_limits(Some(limits));
        assert_eq!(stream.size_limits(), Some(limits));
        assert_eq!(stream.window(), None);
    }

    /// 入力が詰まると、押下・解放を落としたまま操作を続けないよう、セッションごと止める。終了した後も止まる。
    #[test]
    fn a_full_input_queue_stops_the_session() {
        let (stream, controller) = stream();
        let mut failed = false;
        for _ in 0..100 {
            if stream.focus().is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed);
        assert!(controller.stopped());

        let (stream, controller) = stream_of(None);
        assert!(!controller.stopped());
        drop(stream);
        assert!(controller.stopped());
    }
}
