//! OS のキャプチャー・入力注入を使わず、上位層から本番と同一のインターフェースで検証する。
use super::*;
use std::sync::mpsc::Sender;

pub fn source(name: &str, kind: SourceKind) -> Source {
    Source {
        name: name.into(),
        kind,
        icon: None,
        app: None,
        floating: false,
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
    size_limits: Arc<Mutex<Option<SizeLimits>>>,
    text: Arc<Text>,
}

/// 選択の読み取りと貼り付けの記録（OS には触れない）。
#[derive(Default)]
struct Text {
    asked: Mutex<Vec<Sender<Selection>>>,
    drag_image: Mutex<Option<Icon>>,
    dragging_item: Mutex<bool>,
    typed: Mutex<Vec<(u32, String)>>,
}

impl crate::text::TextHost for Text {
    fn drag_is_item(&self, _source: &Source) -> bool {
        *self.dragging_item.lock().unwrap()
    }

    fn drag_image(&self, _source: &Source) -> Option<Icon> {
        self.drag_image.lock().unwrap().clone()
    }

    fn selection(&self, _source: Option<Source>, _press: [f32; 2], reply: Sender<Selection>) {
        self.asked.lock().unwrap().push(reply);
    }

    fn type_text(&self, pid: u32, text: String) {
        self.typed.lock().unwrap().push((pid, text));
    }
}

pub fn stream() -> (Stream, Controller) {
    stream_of(None)
}

/// ウィンドウ `window` をキャプチャーしているストリーム（[`Stream::window`]）。
pub fn window_stream(window: u64) -> (Stream, Controller) {
    stream_of(Some(window))
}

/// ウィンドウの標準の幅（[`Stream::standard_width`]）を指定した [`window_stream`]。
pub fn sized_window_stream(window: u64, standard_width: u32) -> (Stream, Controller) {
    let (mut stream, controller) = window_stream(window);
    stream.standard_width = Some(standard_width);
    (stream, controller)
}

fn stream_of(window: Option<u64>) -> (Stream, Controller) {
    let update = Arc::new(Mutex::new(None));
    let stop = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(AtomicBool::new(false));
    let rejected = Arc::new(AtomicBool::new(false));
    let min_interval = Arc::new(AtomicU64::new(0));
    let cursor = Arc::new(Mutex::new(None));
    let popups = Arc::new(Mutex::new(Arc::from([])));
    let size_limits = Arc::new(Mutex::new(None));
    let (tx, rx) = mpsc::sync_channel(64);
    let text = Arc::new(Text::default());
    let source = Source {
        name: "mock".into(),
        kind: window.map_or(SourceKind::Screen, |_| SourceKind::Window),
        icon: None,
        app: None,
        floating: false,
        target: window.unwrap_or(1) as isize,
    };
    (
        Stream {
            source: Some(source),
            text: text.clone(),
            update: update.clone(),
            input: tx,
            stop: stop.clone(),
            paused: paused.clone(),
            rejected: rejected.clone(),
            min_interval: min_interval.clone(),
            cursor: cursor.clone(),
            pointer: Arc::new(Mutex::new(None)),
            popups: popups.clone(),
            size_limits: size_limits.clone(),
            window,
            standard_width: None,
            thread: None,
            finished: None,
        },
        Controller {
            text,
            update,
            input: rx,
            stop,
            paused,
            rejected,
            min_interval,
            cursor,
            popups,
            size_limits,
        },
    )
}

/// 届いた入力の種類（[`Controller::queued`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Queued {
    Run,
    /// 確認結果。
    Gate(bool),
    Touch(TouchPhase),
    Button(TouchPhase),
    Scroll,
    Other,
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
    /// 届いた処理（[`Stream::run_in_order`]・[`Stream::gate`]）を実行し、件数を返す。ほかの入力は捨てる。
    pub fn run_queued(&self) -> usize {
        self.queued()
            .into_iter()
            .filter(|q| matches!(q, Queued::Run | Queued::Gate(_)))
            .count()
    }
    /// 届いた入力を届いた順に並べる。処理（[`Stream::run_in_order`]・[`Stream::gate`]）はその場で実行する。
    pub fn queued(&self) -> Vec<Queued> {
        self.input
            .try_iter()
            .map(|input| match input {
                Input::Run(run) => {
                    run();
                    Queued::Run
                }
                Input::RunOrStop(run) => {
                    run();
                    Queued::Run
                }
                Input::Gate(_, check) => Queued::Gate(check()),
                Input::Touch(touch) => Queued::Touch(touch.phase),
                Input::Button(touch, _) => Queued::Button(touch.phase),
                Input::Scroll { .. } => Queued::Scroll,
                _ => Queued::Other,
            })
            .collect()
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
    /// 届いた選択の読み取り（[`Stream::selection`]）に `selection` を返し、返した件数を返す。
    pub fn answer_selection(&self, selection: &Selection) -> usize {
        let asked = std::mem::take(&mut *self.text.asked.lock().unwrap());
        for reply in &asked {
            let _ = reply.send(selection.clone());
        }
        asked.len()
    }
    /// ドラッグ中の内容がファイルか（[`Stream::dragging_item`]）を差し替える。
    pub fn set_dragging_item(&self, item: bool) {
        *self.text.dragging_item.lock().unwrap() = item;
    }

    /// ドラッグ中のアプリが出す画像（[`Stream::drag_image`]）を差し替える。
    pub fn set_drag_image(&self, image: Option<Icon>) {
        *self.text.drag_image.lock().unwrap() = image;
    }
    /// 届いた接点と、別の取得元の上へ操作した場合（[`Stream::drag_to`]）はその取得元の識別子。
    /// 届いた、プロセスのウィンドウへのドロップ（[`Stream::drop_into`]）の（接点, プロセス）。
    pub fn drops(&self) -> Vec<(u32, u32)> {
        self.input
            .try_iter()
            .filter_map(|input| match input {
                Input::DropInto(touch, pid) => Some((touch.id, pid)),
                _ => None,
            })
            .collect()
    }
    pub fn drags(&self) -> Vec<(Touch, Option<isize>)> {
        self.input
            .try_iter()
            .filter_map(|input| match input {
                Input::Touch(touch) | Input::Button(touch, _) => Some((touch, None)),
                Input::Over(touch, onto) => Some((touch, Some(onto.target))),
                _ => None,
            })
            .collect()
    }
    /// 入力した（[`Stream::type_into`]）プロセスと文字。
    pub fn typed(&self) -> Vec<(u32, String)> {
        std::mem::take(&mut *self.text.typed.lock().unwrap())
    }
    /// フォーカス要求を受けた回数（[`Stream::focus`]）。
    pub fn focuses(&self) -> usize {
        self.input
            .try_iter()
            .filter(|input| matches!(input, Input::Focus))
            .count()
    }
    /// ウィンドウの大きさの範囲が変わったことを通知する（[`Stream::size_limits`]）。
    pub fn set_size_limits(&self, limits: Option<SizeLimits>) {
        *self.size_limits.lock().unwrap() = limits;
    }
    /// 閉じるよう要求された回数（[`Stream::close`]）。
    pub fn closes(&self) -> usize {
        self.input
            .try_iter()
            .filter(|input| matches!(input, Input::Close))
            .count()
    }
    /// 要求された大きさ（[`Stream::resize`]）。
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
    /// キャプチャーの一時停止が要求されているか（[`Stream::set_paused`]）。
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

    /// 本番の検査と同じく、接点番号が2以上や有限でない座標は入力として送らずに失敗する。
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
        // 初めての通知だけが `true` になる。
        assert!(!controller.external_rejected());
        assert!(stream.reject_external());
        assert!(!stream.reject_external());
        assert!(controller.external_rejected());

        assert!(stream.cursor().is_none());
        assert!(stream.popups().is_empty());
        assert_eq!(stream.size_limits(), None);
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
