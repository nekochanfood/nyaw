-- nyaw のプラグインの API（版 1）の型。luau-lsp に `--definitions=@nyaw=<このファイル>` で渡す。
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
-- 文字盤を描く時刻。awake は AOD（見ていない間の暗い表示）から通常の表示へどこまで移ったか（0 が AOD、1 が通常）。
-- AOD は時と分だけを出し、秒や日付は出さない（AOD の間は分が変わったときだけ描き直す）。0 から 1 へ移る間に残りを出す。
-- turns は時針、分針、秒針の向き（12 時から時計回りの周の割合。時針は分で、分針は秒で進む）。ui.hand の turn に渡せる。
type FaceTime = {
	hour: number,
	minute: number,
	second: number,
	date: string,
	awake: number,
	turns: { hour: number, minute: number, second: number },
}
-- 文字盤の図形（文字盤でだけ使える）。文字盤全体（ui.layers の中なら、その範囲）に重ねて描く。方向（turn、from、to）は
-- 12 時から時計回りの周の割合、中心からの距離（from、to、reach）は半径に対する割合（負は反対側）、太さと半径は px。
-- 針や目盛り: 方向 turn の、中心からの距離 from（既定 0）〜 to（既定 1）の線。rounded なら両端を丸める。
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
-- 距離 reach（既定 1）の円周の、方向 from（既定 0）から to（既定 1）までの円弧。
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
-- OSC の引数: 数は 32 ビットの浮動小数点数、{ int = n } は 32 ビットの整数、真偽値は T か F、文字列は s で送る。
type OscArg = number | boolean | string | { int: number }
type SwitchProps = { id: string, on: boolean?, on_change: ((on: boolean) -> ())? }
type SliderProps = { id: string, value: number?, on_change: ((value: number) -> ())? }
-- 文字の入力欄。値はプラグインが持つ（打つたびに on_change に新しい値を渡すので、それを value に入れて描き直す）。
-- 押すと仮想キーボードが出る。secret なら打った文字を伏せて出す。Enter で on_submit に今の値を渡す。値は 1024 バイトまで。
type InputProps = {
	id: string,
	value: string?,
	placeholder: string?,
	secret: boolean?,
	on_change: ((value: string) -> ())?,
	on_submit: ((value: string) -> ())?,
}

declare nyaw: {
	-- ページを登録する。render は描き直すたびに呼ばれ、部品の木を返す。icon はランチャーとバーのボタンのアイコン。
	page: (spec: { title: string, icon: IconName?, render: () -> Element }) -> (),
	watch: {
		-- 腕時計の文字盤を登録する（16 個まで。init.luau を実行している間だけ）。id は英小文字、数字、ハイフンで、設定では <プラグインの ID>/<id> で選ぶ。
		-- render は 400px 四方の文字盤を描く木を返し、実際の大きさへ縮めて描く。地の色は nyaw が塗り、文字盤は操作を受け付けない。
		face: (spec: { id: string, name: string, render: (time: FaceTime) -> Element }) -> (),
	},
	-- プラグインの locales/<言語>.toml の文言。無ければ英語、それも無ければキーそのもの。
	t: (key: string) -> string,
	json: {
		encode: (value: any) -> string,
		decode: (text: string) -> any,
	},
	-- 要約。sha256 は 32 バイトの生のバイト列を返す（obs-websocket の認証などに使う）。
	hash: {
		sha256: (data: string) -> string,
	},
	-- Base64（標準の文字と埋め字）。decode は読めなければ nil。
	base64: {
		encode: (data: string) -> string,
		decode: (text: string) -> string?,
	},
	-- プラグインごとに残す文字列（nyaw を終えても残る）。キーは 1〜128 バイトで、キーと値を合わせて 64 KiB まで。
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
		-- seconds 秒後に 1 回呼ぶ。戻り値は cancel に渡す ID。
		after: (seconds: number, callback: () -> ()) -> number,
		-- seconds 秒ごとに呼ぶ（最短 0.01 秒）。
		every: (seconds: number, callback: () -> ()) -> number,
		cancel: (id: number) -> (),
	},
	-- media の権限が要る。操作は、ページの操作（ハンドラ）から頼み、ハンドラがエラーなく終わってから行う。
	-- render、タイマー、読み込みの中で頼んだ操作は行わない。1 回の呼び出しで頼める操作は 8 件まで。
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
	-- plugin.toml の connect に書いた http か https のオリジンへの要求（connect に http(s) を書いたときだけある）。
	-- 要求は別のスレッドで送り、応答か失敗が来たら callback を呼ぶ。同時に 4 つまで、本文は 1 MiB まで、15 秒で失敗に
	-- する。リダイレクトはたどらない（3xx をそのまま返す）。render の中で頼んだ要求は送らない。戻り値は要求の ID。
	http: {
		request: (spec: HttpRequest, callback: (response: HttpResponse) -> ()) -> number,
	},
	-- plugin.toml の connect に書いた ws か wss のオリジンへの WebSocket（connect に ws(s) を書いたときだけある）。
	-- connect は開く頼みの ID を返す。つながったら on_open、文を受け取ったら on_message、閉じたら on_close（理由。
	-- こちらから閉じたか相手が正しく閉じたなら空）を呼ぶ。同時に 4 つまで、1 つのメッセージは 1 MiB まで（文だけ）。
	-- 読み直したり止めたりすると閉じる。render の中で開く頼みは行わない。
	ws: {
		connect: (url: string, handlers: SocketHandlers?) -> number,
		send: (socket: number, text: string) -> (),
		close: (socket: number) -> (),
	},
	-- OSCQuery（plugin.toml に [oscquery] を書いたときだけある）。このプラグインの OSCQuery のサーバーを LAN に開く。
	osc: {
		-- 受け取るアドレスと、受け取ったら呼ぶ関数を登録する（init.luau を実行している間だけ。64 個まで）。
		-- args は引数の配列（整数も数になる）。
		listen: (address: string, callback: (args: { number | boolean | string }) -> ()) -> (),
		-- mDNS で見つけた OSC の受け口のうち、[oscquery] の send に書いた名前に合うもの。
		services: () -> { string },
		-- service へ OSC のメッセージを送る（send に書いた名前に合うものだけ）。address は / で始める。1 つのメッセージは
		-- 8 KiB まで、1 回の呼び出しで 64 件まで。送るのは呼び終えてからで、届いたかどうかは分からない。render の中で
		-- 頼んだメッセージは送らない。
		send: (service: string, address: string, args: { OscArg }?) -> (),
	},
	-- QR コードリーダー（capture の権限が要る）。on_scan を登録したプラグインが動いている間、両手のグリップで枠を
	-- 出せる。放すと枠の中の QR コードを読み、文字（text）か、読めなかった理由（error）を渡して callback を呼ぶ。
	-- 絵は渡さない。枠の中を写し取れるのは Windows の SteamVR だけで、available が false なら枠を出さない。
	qr: {
		-- 読んだら呼ぶ関数を登録する（init.luau を実行している間だけ）。
		on_scan: (callback: (result: { text: string?, error: string? }) -> ()) -> (),
		available: () -> boolean,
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
