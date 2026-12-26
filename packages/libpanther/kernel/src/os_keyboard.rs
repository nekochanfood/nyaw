//! 仮想キーボードから OS のフォアグラウンドアプリへの入力（デスクトップキャプチャーのタッチと同様、UI はカーネルに委譲するのみ）。
//! フォアグラウンドアプリのレイアウト・IME の監視は OS への定期ポーリングのため、使用開始時に起動する。
use super::*;
use std::time::{Duration, Instant};
use subsystems::ime::desktop::{Aim, Command};
use subsystems::keyboard::{Layout, Stroke};
use subsystems::os::keyboard::{Output, Settings, chord};

impl<B: VrBackend> Kernel<B> {
    /// OS のフォアグラウンドアプリのキーボード状態（レイアウト・IME・ロックキー・入力先）。初回呼び出し時に監視を開始する。
    pub fn os_keyboard(&mut self) -> Settings {
        self.os_keyboard
            .get_or_insert_with(desktop::os_keyboard)
            .settings()
    }

    /// ミラーリングパネル `panel` を押す間、OS でも押しておく修飾キー（evdev キーコード）。仮想キーボードで押している修飾キーと、
    /// そのキーボードの入力先のパネルを渡す。ほかのミラーリングパネルのクリックには付けない。
    pub fn set_click_modifiers(&mut self, panel: PanelId, keys: &[u16]) {
        if self.click_modifiers != keys || self.click_target != panel {
            self.click_modifiers = keys.to_vec();
            self.click_target = panel;
            self.click_generation += 1;
        }
    }

    /// 現在の修飾キー（[`Self::set_click_modifiers`] で最後に変更したもの）を付けて、ミラーリングを押せたか（修飾キーを OS で
    /// 押せたものだけ）。修飾キー変更前のクリック結果が遅れて届いても、変更後の修飾キーには数えない。
    pub fn click_modifiers_used(&self) -> bool {
        self.used_click_generation
            .load(std::sync::atomic::Ordering::Acquire)
            == self.click_generation + 1
    }

    /// ミラーリング中のパネルからの入力は、対象ウィンドウがフォアグラウンドになってから送信する（別アプリへの誤入力を防止）。
    /// フォアグラウンドでなければウィンドウをフォアグラウンドに昇格させ、[`PENDING_TTL`] 間のみ順序付きで待機させる。送信先もそのウィンドウに固定するため、
    /// 配送までにフォアグラウンドが変わっても誤送信しない。
    pub(super) fn type_to_os(&mut self, panel: PanelId, stroke: Stroke, layout: Layout) {
        // 出し方を決めた監視の状態と同じ宛先へ送る（再読み込みすると、その間に入力先と配列が変わっていることがある）。
        let settings = self.os_keyboard();
        if let Some(output) = os_output(stroke, &layout, &settings) {
            self.send_to_os(panel, OsInput::Keys(output), settings.foreground);
        }
    }

    /// 変換した文字を、OS で選択中の入力欄へ出す。[`Self::type_to_os`] と同じ順序と宛先で送る。
    pub(super) fn compose_to_os(&mut self, panel: PanelId, command: Command) {
        let foreground = self.os_keyboard().foreground;
        self.send_to_os(panel, OsInput::Composed(command), foreground);
    }

    /// OS 側のコンポーネントへのリクエストを送る。待機中の変換済み文字列があれば、それを出し終えてから送る。
    pub(super) fn flush_desktop_ime(&mut self) {
        let composed = |k: &PendingKey| matches!(k.input, OsInput::Composed(_));
        if self.pending_os_input.iter().any(composed) {
            return;
        }
        for command in self.pending_desktop_ime.drain(..) {
            if let Some(desktop) = &self.subsystems.desktop_ime {
                desktop.send(command);
            }
        }
    }

    /// キーの宛先が内蔵コンポジターのウィンドウとそれ以外で切り替わったら、OS 側のコンポーネントへ通知する（どちらの側にも入力欄が
    /// あるため、通知しないとキーの宛先でない側の欄へ文字が出る）。
    fn aim_desktop_ime(&mut self) {
        let Some(desktop) = &self.subsystems.desktop_ime else {
            return;
        };
        let aim = (self.desktop_ime_aim)();
        if self.desktop_ime_aimed != aim {
            desktop.send(Command::Aim(aim.clone()));
            self.desktop_ime_aimed = aim;
        }
    }

    /// ユーザーが OS へのキー送信を拒否したか（現在の状態）。
    fn denied(&self) -> bool {
        self.os_keyboard
            .as_ref()
            .is_some_and(|w| w.settings().denied)
    }

    /// `foreground` は、入力を作ったときの OS の入力先。
    fn send_to_os(&mut self, panel: PanelId, input: OsInput, foreground: u64) {
        let mirrored = self.mirrored_window(panel);
        if mirrored.is_some_and(|window| window != foreground)
            && !self.pending_os_input.iter().any(|k| k.panel == panel)
        {
            self.focus_desktop(panel);
        }
        // 上限は、ミラーしたウィンドウが前に出るのを待つ入力にだけ掛け、その数で決める（ほかのパネルのキーと前面のウィンドウ宛ての
        // キーは、配送を待つ間だけ溜まる。その数で、ミラーの入力を捨てない）。
        let behind = |window: Option<u64>| window.is_some_and(|window| window != foreground);
        let waiting = || {
            self.pending_os_input
                .iter()
                .filter(|k| behind(k.mirrored))
                .count()
        };
        if !behind(mirrored) || waiting() < PENDING_MAX {
            self.pending_os_input.push(PendingKey {
                panel,
                mirrored,
                target: mirrored.unwrap_or(foreground),
                input,
                since: behind(mirrored).then(Instant::now),
            });
        }
        self.flush_os_input();
    }

    /// 待機中の入力を、送れるようになったものから順に送信する。タイムアウトまたはミラーリング解除されたウィンドウ宛てのものは破棄する。
    /// 同一パネルの入力は順序を保持する（先頭が待つ間は後続も待機する）。キーと変換の文字列は別の経路で届くので、片方を送り終える
    /// まで、もう片方を待たせる（待たないと、確定した文字より先に Enter が届くことがある）。この待ちは、期限に含めない。
    pub(super) fn flush_os_input(&mut self) {
        // 変換した文字を出す前に、キーの宛先の側を伝える。
        self.aim_desktop_ime();
        if self.pending_os_input.is_empty() {
            return;
        }
        let foreground = self.os_keyboard().foreground;
        let (now, pending) = (Instant::now(), std::mem::take(&mut self.pending_os_input));
        let mut waiting: Vec<PanelId> = Vec::new();
        // 先に送るキーを待っている、変換した文字がある。別のパネルのキーも、それを追い越さない。
        let mut composed_waits = false;
        // 先に送る変換した文字を待っている、キーがある。別のパネルの変換した文字も、それを追い越さない。
        let mut keys_wait = false;
        for mut key in pending {
            let desktop = self.subsystems.desktop_ime.as_ref();
            let behind = key.mirrored.is_some_and(|window| window != foreground);
            // 期限は、フォーカスを待っている間だけ数える（配送を待った後に前面が変わったら、そこから数える）。
            if !behind {
                key.since = None;
            } else if key.since.is_none() {
                key.since = Some(now);
            }
            let delivering = match key.input {
                OsInput::Keys(_) => composed_waits || desktop.is_some_and(|d| d.busy()),
                OsInput::Composed(_) => {
                    keys_wait || self.os_keyboard.as_ref().is_some_and(|w| w.busy())
                }
            };
            let expired = key
                .since
                .is_some_and(|since| now.saturating_duration_since(since) > PENDING_TTL);
            if behind && expired || self.mirrored_window(key.panel) != key.mirrored {
                logger::warn!(
                    "dropped OS input that could not be delivered in time",
                    panel = key.panel
                );
            } else if waiting.contains(&key.panel) || behind || delivering {
                composed_waits |= delivering && matches!(key.input, OsInput::Composed(_));
                keys_wait |= delivering && matches!(key.input, OsInput::Keys(_));
                waiting.push(key.panel);
                self.pending_os_input.push(key);
            } else {
                match key.input {
                    OsInput::Keys(output) => {
                        if let Some(watcher) = &self.os_keyboard
                            && let Err(e) = watcher.send(key.target, output)
                        {
                            logger::warn!("failed to send keys to the OS", error = e);
                        }
                    }
                    // ユーザーが OS へのキー送信を許可しなかった（Wayland の portal で拒否した）ときは、変換済み文字列も出さない（OS の
                    // コンポーネントを通すと、キー送信の許可によらず入力欄に入れられる）。表示中の文字列は消せる。
                    // 拒否されたかは、キー送信完了を確認した（`delivering` が `false`）後に読む（送信中に拒否されることがある）。
                    OsInput::Composed(command) if writes(&command) && self.denied() => {
                        logger::warn!(
                            "dropped composed text because sending keys to the OS was not allowed",
                            panel = key.panel
                        );
                    }
                    OsInput::Composed(command) => {
                        if let Some(desktop) = desktop {
                            desktop.send(command);
                        }
                    }
                }
            }
        }
    }
}

/// 今のキーの宛先の側。
pub(super) fn aim() -> Aim {
    Aim {
        embedded: desktop::embedded_focused(),
        x11: desktop::embedded_x11_display(),
    }
}

/// 入力欄に文字を出力するリクエストか（変換中文字列を消去するだけのリクエストは含めない）。
fn writes(command: &Command) -> bool {
    match command {
        Command::Preedit { segments, .. } => segments.iter().any(|s| !s.text.is_empty()),
        Command::Commit { .. } => true,
        _ => false,
    }
}

/// OS へ送る入力。
enum OsInput {
    Keys(Output),
    Composed(Command),
}

/// 送信を待機している OS 入力1件。
pub(super) struct PendingKey {
    panel: PanelId,
    /// パネルがミラーリングしているウィンドウ。フォアグラウンドになるまで待つ。
    mirrored: Option<u64>,
    /// 打った時点の送信先のウィンドウ。
    target: u64,
    input: OsInput,
    /// フォーカスを待ち始めた時刻。フォーカスを待っていない間（配送を待っている間）は `None`。
    since: Option<Instant>,
}

/// フォアグラウンド待機のタイムアウト。フォアグラウンド昇格要求は非同期で、判定も `os::keyboard::Watcher` のポーリング周期で更新される。
const PENDING_TTL: Duration = Duration::from_secs(1);
/// 待機入力の上限数（フォアグラウンドに昇格できないウィンドウへの蓄積を防止する）。
const PENDING_MAX: usize = 64;

/// 仮想キーボードの1操作を OS 送信形式に変換する。OS と同一レイアウトならキーコードを、異なれば文字列を送信する（OS 側レイアウトでの文字化けを防止）。
/// 異なるレイアウトでの変換中（未確定文字）は送信しない。
fn os_output(stroke: Stroke, layout: &Layout, settings: &Settings) -> Option<Output> {
    let native = settings
        .layout
        .as_ref()
        .is_some_and(|(name, variant)| *name == layout.name && *variant == layout.variant);
    if !native
        && !stroke.shortcut()
        && !stroke.text.is_empty()
        && !stroke.text.chars().any(char::is_control)
    {
        Some(Output::Text(stroke.text))
    } else if !native && stroke.composing {
        None
    } else {
        Some(Output::Keys(chord(&stroke.held, stroke.code)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use subsystems::os::keyboard::Watcher;

    #[test]
    fn same_layout_sends_keys_and_other_layouts_send_text() {
        let stroke = Stroke {
            code: 30,
            text: "a".into(),
            ..Stroke::default()
        };
        let us = Layout::new("us", "");
        let os = |layout: Option<(&str, &str)>| Settings {
            layout: layout.map(|(n, v)| (n.into(), v.into())),
            ..Settings::default()
        };
        assert!(matches!(
            os_output(stroke.clone(), &us, &os(Some(("us", "")))),
            Some(Output::Keys(_))
        ));
        assert!(matches!(
            os_output(stroke.clone(), &us, &os(Some(("jp", "")))),
            Some(Output::Text(t)) if t == "a"
        ));
        let composing = Stroke {
            text: String::new(),
            composing: true,
            ..stroke
        };
        assert!(os_output(composing, &us, &os(None)).is_none());
    }

    struct FakeOs {
        foreground: std::sync::Arc<std::sync::atomic::AtomicU64>,
        sent: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl subsystems::os::keyboard::Host for FakeOs {
        fn settings(&mut self) -> Settings {
            Settings {
                foreground: self.foreground.load(std::sync::atomic::Ordering::SeqCst),
                ..Settings::default()
            }
        }
        fn send(&mut self, _: Output) -> std::io::Result<()> {
            self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    /// ミラーリング中パネルからの入力は、フォアグラウンドでなければウィンドウを昇格させて待機し、フォアグラウンドになったら順に送信する。
    #[test]
    fn mirrored_window_input_waits_for_the_foreground_then_resends_in_order() {
        use std::sync::{Arc, atomic::AtomicU64, atomic::AtomicUsize, atomic::Ordering};
        let mut kernel = Kernel::with_backend(vr::mock::MockBackend::default(), Default::default());
        let panel = kernel
            .add_panel("mirror", Pose::IDENTITY, Vec2::ONE, (4, 2))
            .unwrap();
        let (stream, control) = desktop::mock::window_stream(77);
        kernel.set_desktop_stream(panel, stream).unwrap();
        let (foreground, sent) = (Arc::new(AtomicU64::new(9)), Arc::new(AtomicUsize::new(0)));
        kernel.os_keyboard = Some(Watcher::with_host(FakeOs {
            foreground: foreground.clone(),
            sent: sent.clone(),
        }));
        let key = || Stroke {
            code: 30,
            text: "a".into(),
            ..Stroke::default()
        };
        let settle = || std::thread::sleep(std::time::Duration::from_millis(400));
        kernel.os_keyboard();
        settle();
        kernel.type_to_os(panel, key(), Layout::new("us", ""));
        kernel.type_to_os(panel, key(), Layout::new("us", ""));
        settle();
        assert_eq!(
            sent.load(Ordering::SeqCst),
            0,
            "フォアグラウンドでない間は送信しない"
        );
        assert_eq!(control.focuses(), 1, "フォアグラウンド昇格要求は 1 回のみ");
        foreground.store(77, Ordering::SeqCst);
        settle();
        kernel.flush_os_input();
        settle();
        assert_eq!(
            sent.load(Ordering::SeqCst),
            2,
            "フォアグラウンドになったら待機分を送信する"
        );
        kernel.type_to_os(panel, key(), Layout::new("us", ""));
        settle();
        assert_eq!(
            sent.load(Ordering::SeqCst),
            3,
            "フォアグラウンドなら即時送信する"
        );
        assert_eq!(control.focuses(), 0);
    }

    /// 確定した文字列を出し終えるまで、後に打ったキーは送らず、待つ間に捨てもしない。キーの後に確定した文字列も、キーより先に
    /// 出さない。同じフレームで頼まれた切断も、確定した文字列を追い越さない。
    #[test]
    fn keys_wait_until_the_composed_text_is_delivered() {
        use std::sync::{
            Arc, Mutex, atomic::AtomicU64, atomic::AtomicUsize, atomic::Ordering, mpsc,
        };
        use subsystems::ime::{
            Result, Segment,
            desktop::{Desktop, Host},
        };
        type Gate = Arc<Mutex<mpsc::Receiver<()>>>;
        struct Slow(Arc<Mutex<Vec<String>>>, Arc<AtomicUsize>, Gate);
        impl Host for Slow {
            fn announce(&self) {}
            fn preedit(&self, _: &[Segment], _: Option<usize>) -> Result<()> {
                Ok(())
            }
            fn commit(&self, text: &str, _: u64) -> Result<()> {
                // 始めたときまでに送ったキーの数も残す。
                let text = format!("{text}{}", self.1.load(Ordering::SeqCst));
                self.2.lock().unwrap().recv().unwrap();
                self.0.lock().unwrap().push(text);
                Ok(())
            }
        }
        let mut kernel = Kernel::with_backend(vr::mock::MockBackend::default(), Default::default());
        let panel = kernel
            .add_panel("os", Pose::IDENTITY, Vec2::ONE, (4, 2))
            .unwrap();
        let (texts, sent) = (
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(AtomicUsize::new(0)),
        );
        kernel.os_keyboard = Some(Watcher::with_host(FakeOs {
            foreground: Arc::new(AtomicU64::new(9)),
            sent: sent.clone(),
        }));
        while kernel.os_keyboard().foreground != 9 {
            std::thread::sleep(Duration::from_millis(1));
        }
        let (shown, keys) = (texts.clone(), sent.clone());
        let (finish, gate) = mpsc::channel();
        let gate = Arc::new(Mutex::new(gate));
        kernel.set_desktop_ime(Desktop::with_host(
            || true,
            move |_| {
                let host = Slow(shown.clone(), keys.clone(), gate.clone());
                Ok(Box::new(host) as Box<dyn Host>)
            },
        ));
        kernel.request(Request::DesktopIme(Command::Connect));
        kernel.flush_desktop_ime();
        kernel.apply(
            panel,
            PanelCommand::ComposeToOs(Command::Commit {
                text: "猫".into(),
                field: 1,
            }),
        );
        let enter = Stroke {
            code: 28,
            ..Stroke::default()
        };
        kernel.type_to_os(panel, enter.clone(), Layout::new("us", ""));
        // 配送を待っている間は、期限を数えない。
        kernel.pending_os_input[0].since = Some(Instant::now() - PENDING_TTL * 2);
        finish.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while sent.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "the key was never sent");
            if texts.lock().unwrap().is_empty() {
                assert_eq!(kernel.pending_os_input.len(), 1);
            }
            kernel.flush_os_input();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*texts.lock().unwrap(), ["猫0"]);

        kernel.type_to_os(panel, enter, Layout::new("us", ""));
        let command = Command::Commit {
            text: "犬".into(),
            field: 1,
        };
        kernel.request(Request::DesktopIme(Command::Disconnect));
        kernel.apply(panel, PanelCommand::ComposeToOs(command));
        finish.send(()).unwrap();
        while texts.lock().unwrap().len() < 2 {
            assert!(Instant::now() < deadline, "the text was never sent");
            kernel.flush_os_input();
            kernel.flush_desktop_ime();
            std::thread::sleep(Duration::from_millis(5));
        }
        // 確定した文字列がループに入る前に届いていても、切断を送る。
        kernel.flush_desktop_ime();
        assert_eq!(*texts.lock().unwrap(), ["猫0", "犬2"]);
        assert!(kernel.pending_desktop_ime.is_empty());
    }

    /// ユーザーが OS へのキー送信を拒否したときは、変換済み文字列も入力欄に出さない。表示中の文字列は消す。
    #[test]
    fn composed_text_is_not_written_when_sending_keys_was_denied() {
        use subsystems::ime::{Segment, desktop::Desktop};
        struct Denied;
        impl subsystems::os::keyboard::Host for Denied {
            fn settings(&mut self) -> Settings {
                Settings {
                    denied: true,
                    ..Settings::default()
                }
            }
            fn send(&mut self, _: Output) -> std::io::Result<()> {
                Err(std::io::Error::other("denied"))
            }
        }
        let mut kernel = Kernel::with_backend(vr::mock::MockBackend::default(), Default::default());
        let panel = kernel
            .add_panel("os", Pose::IDENTITY, Vec2::ONE, (4, 2))
            .unwrap();
        kernel.os_keyboard = Some(Watcher::with_host(Denied));
        while !kernel.os_keyboard().denied {
            std::thread::sleep(Duration::from_millis(1));
        }
        let (desktop, commands, _) = Desktop::fixed();
        kernel.set_desktop_ime(desktop);
        let clear = Command::Preedit {
            segments: Vec::new(),
            cursor: None,
        };
        for command in [
            Command::Preedit {
                segments: vec![Segment {
                    text: "ねこ".into(),
                    focused: true,
                }],
                cursor: None,
            },
            Command::Commit {
                text: "猫".into(),
                field: 1,
            },
            clear.clone(),
        ] {
            kernel.apply(panel, PanelCommand::ComposeToOs(command));
        }
        assert!(kernel.pending_os_input.is_empty());
        assert_eq!(commands.try_iter().collect::<Vec<_>>(), [clear]);
    }

    /// フォアグラウンドに昇格しないままミラーリング対象ウィンドウが変更された場合、待機中の入力は破棄する（別ウィンドウへの誤入力を防止）。
    #[test]
    fn pending_input_is_dropped_when_the_panel_stops_mirroring_that_window() {
        use std::sync::{Arc, atomic::AtomicU64, atomic::AtomicUsize, atomic::Ordering};
        let mut kernel = Kernel::with_backend(vr::mock::MockBackend::default(), Default::default());
        let panel = kernel
            .add_panel("mirror", Pose::IDENTITY, Vec2::ONE, (4, 2))
            .unwrap();
        let (stream, _control) = desktop::mock::window_stream(77);
        kernel.set_desktop_stream(panel, stream).unwrap();
        let (foreground, sent) = (Arc::new(AtomicU64::new(9)), Arc::new(AtomicUsize::new(0)));
        kernel.os_keyboard = Some(Watcher::with_host(FakeOs {
            foreground: foreground.clone(),
            sent: sent.clone(),
        }));
        kernel.type_to_os(
            panel,
            Stroke {
                code: 30,
                text: "a".into(),
                ..Stroke::default()
            },
            Layout::new("us", ""),
        );
        let (other, _other) = desktop::mock::window_stream(88);
        kernel.set_desktop_stream(panel, other).unwrap();
        foreground.store(88, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(400));
        kernel.flush_os_input();
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert_eq!(sent.load(Ordering::SeqCst), 0);
        assert!(kernel.pending_os_input.is_empty());
    }

    /// キーの宛先の側が替わったら、後のキーと変換した文字より先に、OS 側の部品へ伝える。替わらなければ伝えない。
    #[test]
    fn the_side_of_the_keys_is_told_when_it_changes() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use subsystems::ime::desktop::Desktop;
        static EMBEDDED: AtomicBool = AtomicBool::new(false);
        let mut kernel = Kernel::with_backend(vr::mock::MockBackend::default(), Default::default());
        let (desktop, received, _events) = Desktop::fixed();
        kernel.set_desktop_ime(desktop);
        kernel.desktop_ime_aim = || Aim {
            embedded: EMBEDDED.load(Ordering::SeqCst),
            x11: None,
        };
        let sent = || received.try_iter().collect::<Vec<_>>();
        kernel.flush_os_input();
        assert!(sent().is_empty());
        for embedded in [true, false] {
            EMBEDDED.store(embedded, Ordering::SeqCst);
            kernel.flush_os_input();
            kernel.flush_os_input();
            let aim = Aim {
                embedded,
                x11: None,
            };
            assert_eq!(sent(), [Command::Aim(aim)]);
        }
    }
}
