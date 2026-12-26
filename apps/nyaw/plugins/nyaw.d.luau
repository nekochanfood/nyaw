-- SPDX-License-Identifier: MIT
-- nyaw プラグイン API（バージョン1）の型定義。`luau-lsp` に `--definitions=@nyaw=<このファイル>` で渡す。
-- 実装は crates/plugins。API を変えたら、この定義も変える（crates/plugins のテストが名前の漏れを検査する）。

type Size = "sm" | "md" | "lg" | "xl" | "xxl"
type Gap = "none" | "xs" | "sm" | "md" | "lg" | "xl"
type Color = "neutral_text" | "neutral_text_low" | "accent_text" | "danger_text" | "accent_solid"
type Align = "start" | "center" | "end"
type Tone = "light" | "dark"
-- ui.image で出せる画像（media: は media の権限が要る）。
type ImageSource = "media:art" | "media:backdrop" | "media:app-icon"
type IconName =
	"app-window"
	| "arrow-clockwise"
	| "bell"
	| "broadcast"
	| "camera"
	| "caret-left"
	| "caret-right"
	| "check"
	| "clock"
	| "gear"
	| "heart"
	| "house"
	| "info"
	| "link"
	| "microphone"
	| "minus"
	| "music-note"
	| "music-notes"
	| "palette"
	| "pause"
	| "play"
	| "playlist"
	| "plus"
	| "puzzle-piece"
	| "qr-code"
	| "record"
	| "skip-back"
	| "skip-forward"
	| "speaker-high"
	| "star"
	| "timer"
	| "video-camera"
	| "warning"
	| "x"

-- 画面の部品。nyaw.ui の関数で作る。
type Element = { kind: string }

-- align は並べる向きと直交する向きの揃え方、justify は並べる向きの詰め方。fill は親の大きさいっぱいに広げる。
-- theme は中の部品に使うテーマ（背景の画像の明暗に合わせるとき）。
type StackProps = {
	gap: Gap?,
	align: Align?,
	justify: (Align | "between")?,
	fill: boolean?,
	padding: Gap?,
	width: number?,
	theme: Tone?,
	[number]: Element,
}
-- 子を重ねる（後の子ほど手前）。ページの一番外に置くと、余白を取らずにページ全体に重ねる。
type LayersProps = { theme: Tone?, [number]: Element }
type TextProps = {
	id: string?,
	-- 名前か px（文字盤の大きな数字などに使う）。
	size: (Size | number)?,
	weight: ("normal" | "bold")?,
	color: Color?,
	truncate: boolean?,
	max_width: number?,
}
type IconProps = { size: Size?, color: Color? }
-- size を省くと、親の大きさいっぱいに広げて切り抜く。dim は文字が読めるよう背景の色を重ねる。
type ImageProps = { size: number?, rounded: boolean?, dim: boolean?, fallback: IconName? }
-- label か icon（image）のどちらかが要る。glass は画像の上に置くゴーストのボタン。
type ButtonProps = {
	id: string,
	label: string?,
	icon: IconName?,
	image: ImageSource?,
	variant: ("default" | "primary" | "danger" | "ghost" | "glass")?,
	tooltip: string?,
	disabled: boolean?,
	on_press: (() -> ())?,
}
-- 進み具合（0..1）。on_seek を渡すと、押した位置（0..1）で呼ぶ。
type ProgressProps = { id: string, value: number?, on_seek: ((at: number) -> ())? }

-- nyaw.media.current の値。時間は秒。light は背景の画像が明るいか（画像が無ければ nil）。
type Media = {
	title: string,
	artist: string,
	album: string,
	playing: boolean,
	position: number,
	duration: number?,
	light: boolean?,
	sessions: number,
	app: { name: string, can_open: boolean },
	controls: { play_pause: boolean, next: boolean, previous: boolean, seek: boolean },
}
-- 文字盤を描画する時刻。`awake` は AOD（非注視時の暗表示）から通常表示への遷移度（0が AOD、1が通常）。
-- AOD では時と分のみ表示し、秒や日付は省略する（AOD 中は分が変わったときのみ再描画する）。0から1へ遷移する間に残りを表示する。
-- `turns` は時針・分針・秒針の向き（12時から時計回りの周の割合。時針は分で、分針は秒で進む）。`ui.hand` の `turn` に渡せる。
-- `clock_hour` は12時間制・24時間制の設定に合わせた時の数字。`period` は12時間制なら `"AM"` / `"PM"`、24時間制なら `nil`。
type FaceTime = {
	hour: number,
	clock_hour: number,
	period: string?,
	minute: number,
	second: number,
	date: string,
	awake: number,
	turns: { hour: number, minute: number, second: number },
}
-- 文字盤の図形（文字盤専用）。文字盤全体（`ui.layers` 内ならその範囲）に重ねて描画する。方向（`turn`、`from`、`to`）は
-- 12時から時計回りの周の割合、中心からの距離（`from`、`to`、`reach`）は半径に対する割合（負は反対側）、太さと半径は px。
-- 針や目盛り: 方向 `turn` の、中心からの距離 `from`（既定0）〜 `to`（既定1）の線。`rounded` なら両端を丸める。
type HandProps = {
	turn: number,
	from: number?,
	to: number?,
	width: number?,
	rounded: boolean?,
	color: Color?,
	opacity: number?,
}
-- 方向 turn・距離 reach を中心とする円。
type DotProps = { turn: number?, reach: number?, radius: number?, color: Color?, opacity: number? }
-- 距離 `reach`（既定1）の円周の、方向 `from`（既定0）から `to`（既定1）までの円弧。
type ArcProps = {
	from: number?,
	to: number?,
	reach: number?,
	width: number?,
	rounded: boolean?,
	color: Color?,
	opacity: number?,
}
type HttpRequest = {
	url: string,
	method: ("GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD")?,
	headers: { [string]: string }?,
	body: string?,
}
-- 応答（status、headers、body）か、送れなかったときは error だけ。
type HttpResponse = { status: number?, headers: { [string]: string }?, body: string?, error: string? }
type SocketHandlers = {
	on_open: (() -> ())?,
	on_message: ((text: string) -> ())?,
	on_close: ((reason: string) -> ())?,
}
-- OSC 引数: 数値は32ビット浮動小数点数、`{ int = n }` は32ビット整数、真偽値は `T` / `F`、文字列は `s` で送信する。
type OscArg = number | boolean | string | { int: number }
type SwitchProps = { id: string, on: boolean?, on_change: ((on: boolean) -> ())? }
type SliderProps = { id: string, value: number?, on_change: ((value: number) -> ())? }
-- テキスト入力欄。値はプラグイン側で保持する（入力ごとに `on_change` に新しい値を渡すため、`value` に反映して再描画する）。
-- 押すと仮想キーボードが開く。`secret` なら入力文字を伏字にする。Enter で `on_submit` に現在値を渡す。値は1024バイトまで。
type InputProps = {
	id: string,
	value: string?,
	placeholder: string?,
	secret: boolean?,
	on_change: ((value: string) -> ())?,
	on_submit: ((value: string) -> ())?,
}

declare nyaw: {
	-- ページを登録する。`render` は再描画ごとに呼ばれ、UI ツリーを返す。`icon` はランチャーとバーのボタンのアイコン。
	page: (spec: { title: string, icon: IconName?, render: () -> Element }) -> (),
	watch: {
		-- 手首の時計の文字盤を登録する（16個まで。`init.luau` 実行中のみ）。`id` は英小文字・数字・ハイフンで、設定では `<プラグイン ID>/<id>` で選ぶ。
		-- `render` は400px 四方の文字盤の UI ツリーを返し、実際のサイズへ縮小して描画する。背景色は nyaw が塗り、文字盤は操作を受け付けない。
		face: (spec: { id: string, name: string, render: (time: FaceTime) -> Element }) -> (),
	},
	-- プラグインの locales/<言語>.toml の文言。無ければ英語、それも無ければキーそのもの。
	t: (key: string) -> string,
	json: {
		encode: (value: any) -> string,
		decode: (text: string) -> any,
	},
	-- 要約。`sha256` は32バイトの生のバイト列を返す（`obs-websocket` の認証などに使用）。
	hash: {
		sha256: (data: string) -> string,
	},
	-- Base64（標準の文字と埋め字）。decode は読めなければ nil。
	base64: {
		encode: (data: string) -> string,
		decode: (text: string) -> string?,
	},
	-- プラグインごとの永続文字列（nyaw 終了後も保持）。キーは1〜128バイト、キーと値の合計は64 KiB まで。
	-- set に nil を渡すと消す。書いたものは、呼び終えてからファイルに書く。暗号化はしない。
	storage: {
		get: (key: string) -> string?,
		set: (key: string, value: string?) -> (),
	},
	-- バーのボタン。visible(true) なら固定していなくても出し、visible(false) なら固定していても出さない。
	-- visible(nil) で固定に従う（既定）。ページを登録したプラグインだけがバーに出る。
	bar: {
		visible: (visible: boolean?) -> (),
	},
	timer: {
		-- `seconds` 秒後に1回呼ぶ。戻り値は `cancel` に渡す ID。
		after: (seconds: number, callback: () -> ()) -> number,
		-- `seconds` 秒ごとに呼ぶ（最短0.01秒）。
		every: (seconds: number, callback: () -> ()) -> number,
		cancel: (id: number) -> (),
	},
	-- `media` 権限が必要。操作はページのイベントハンドラーから要求し、ハンドラーがエラーなく終了した後に実行する。
	-- `render`・タイマー・読み込み中に要求した操作は実行しない。1回の呼び出しで要求できる操作は8件まで。
	media: {
		-- 再生中のメディア（何も再生していなければ nil）。
		current: () -> Media?,
		play_pause: () -> (),
		next: () -> (),
		previous: () -> (),
		seek: (seconds: number) -> (),
		-- 再生中のメディアを、次（forward が true）か前のセッションに切り替える。
		switch: (forward: boolean) -> (),
		-- 再生中のアプリのウィンドウを開く。
		open_app: () -> (),
	},
	-- `plugin.toml` の `connect` に記載した http / https オリジンへの要求（`connect` に http(s) がある場合のみ存在）。
	-- 要求は別スレッドで送信し、応答または失敗時に `callback` を呼ぶ。同時4件まで、本文は1 MiB まで、15秒でタイムアウトする。
	-- リダイレクトは追従しない（3xx をそのまま返す）。`Host` ヘッダーは指定できない。
	-- ホスト名がこの PC や LAN アドレスを指す場合は失敗する（ws も同様）。`render` 中の要求は送信しない。戻り値は要求 ID。
	http: {
		request: (spec: HttpRequest, callback: (response: HttpResponse) -> ()) -> number,
	},
	-- `plugin.toml` の `connect` に記載した ws / wss オリジンへの WebSocket（`connect` に ws(s) がある場合のみ存在）。
	-- `connect` は接続要求の ID を返す。接続時に `on_open`、メッセージ受信時に `on_message`、切断時に `on_close`（理由。
	-- 正常終了時は空）を呼ぶ。同時4件まで、1メッセージは1 MiB まで（テキストのみ）。
	-- リロードまたは停止時に切断する。`render` 中の接続要求は行わない。
	ws: {
		connect: (url: string, handlers: SocketHandlers?) -> number,
		send: (socket: number, text: string) -> (),
		close: (socket: number) -> (),
	},
	-- OSCQuery（`plugin.toml` に `[oscquery]` がある場合のみ存在）。このプラグインの OSCQuery サーバーを LAN に開く。
	osc: {
		-- 受信アドレスとコールバックを登録する（`init.luau` 実行中のみ。64個まで）。
		-- `args` は引数の配列（整数も数値になる）。
		listen: (address: string, callback: (args: { number | boolean | string }) -> ()) -> (),
		-- mDNS で検出した OSC 受信先のうち、`[oscquery]` の `send` に一致するもの。
		services: () -> { string },
		-- `service` へ OSC メッセージを送信する（`send` に一致するもののみ）。`address` は `/` で始める。1メッセージは
		-- 8 KiB まで、1回の呼び出しで64件まで。送信は呼び出し終了後に行い、到達確認は行わない。`render` 中に
		-- 要求したメッセージは送信しない。
		send: (service: string, address: string, args: { OscArg }?) -> (),
	},
	ui: {
		column: (props: StackProps) -> Element,
		row: (props: StackProps) -> Element,
		layers: (props: LayersProps) -> Element,
		image: (src: ImageSource, props: ImageProps?) -> Element,
		progress: (props: ProgressProps) -> Element,
		text: (text: string, props: TextProps?) -> Element,
		icon: (name: IconName, props: IconProps?) -> Element,
		button: (props: ButtonProps) -> Element,
		switch: (props: SwitchProps) -> Element,
		slider: (props: SliderProps) -> Element,
		input: (props: InputProps) -> Element,
		hand: (props: HandProps) -> Element,
		dot: (props: DotProps) -> Element,
		arc: (props: ArcProps) -> Element,
	},
}
