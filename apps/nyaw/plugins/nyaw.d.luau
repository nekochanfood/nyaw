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
	| "arrow-square-out"
	| "bell"
	| "broadcast"
	| "camera"
	| "caret-left"
	| "caret-right"
	| "check"
	| "clock"
	| "copy"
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
export type Element = { kind: string }

-- align は並べる向きと直交する向きの揃え方、justify は並べる向きの詰め方。fill は親の大きさいっぱいに広げる。
-- theme は中の部品に使うテーマ（背景の画像の明暗に合わせるとき）。
type StackProps = {
	-- 名前か px。
	gap: (Gap | number)?,
	align: Align?,
	justify: (Align | "between")?,
	fill: boolean?,
	padding: Gap?,
	width: number?,
	-- `ui.row` の中で、残りの幅いっぱいに広げる。
	grow: boolean?,
	theme: Tone?,
	[number]: Element,
}
-- 子を重ねる（後の子ほど手前）。ページの一番外に置くと、余白を取らずにページ全体に重ねる。
export type LayersProps = { theme: Tone?, [number]: Element }
type TextProps = {
	id: string?,
	-- 名前か px（文字盤の大きな数字などに使う）。
	size: (Size | number)?,
	weight: ("normal" | "medium" | "bold")?,
	-- 文字盤と手首の画面では、図形と同じ色（`FaceColor`）も使える。
	color: FaceColor?,
	opacity: number?,
	-- 文字の大きさに対する行の高さ（0.5〜4）。
	line_height: number?,
	truncate: boolean?,
	max_width: number?,
}
type IconProps = { size: (Size | number)?, color: Color? }
type SpinnerProps = { size: number? }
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
	-- 押した後のように、背景を出したままにする。
	selected: boolean?,
	-- 直径（px）を決めた丸いボタンにする。文字と画像の無い、アイコンだけのボタンに使える。
	size: number?,
	-- `size` を決めたボタンの、アイコンの大きさ（px。省くと直径の半分）。
	icon_size: number?,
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
-- `weekday` は1（日曜）〜7（土曜）、`week` は ISO 8601の週番号、`utc_offset` は `"+09:00"` の形の時差。`date` と `date_short`
-- （曜日なし）は表示言語での日付。`leaving` は AOD へ戻る遷移なら `true`（現れるときと消えるときで動きを変えるときに使う）。
export type FaceTime = {
	year: number,
	month: number,
	day: number,
	weekday: number,
	week: number,
	utc_offset: string,
	hour: number,
	clock_hour: number,
	period: string?,
	minute: number,
	second: number,
	date: string,
	date_short: string,
	awake: number,
	leaving: boolean,
	turns: { hour: number, minute: number, second: number },
}
-- 文字盤の図形（文字盤専用）。文字盤全体（`ui.layers` 内ならその範囲）に重ねて描画する。方向（`turn`、`from`、`to`）は
-- 12時から時計回りの周の割合、中心からの距離（`from`、`to`、`reach`）は半径に対する割合（負は反対側）、太さと半径は px。
-- 文字盤の図形の色。`Color` の名前、`"on_accent"`（`accent_solid` の上に載せる文字の色）、`"#rrggbb"`、または2色を `at`（0〜1）
-- で混ぜた色。文字盤の背景はテーマによらず黒なので、文字盤に限り生の色を使える。
export type FaceColor = string | { from: string, to: string, at: number }
-- 針や目盛り: 方向 `turn` の、中心からの距離 `from`（既定0）〜 `to`（既定1）の線。`rounded` なら両端を丸める。
type HandProps = {
	turn: number,
	from: number?,
	to: number?,
	width: number?,
	rounded: boolean?,
	color: FaceColor?,
	opacity: number?,
}
-- 方向 turn・距離 reach を中心とする円。
type DotProps = { turn: number?, reach: number?, radius: number?, color: FaceColor?, opacity: number? }
-- 距離 `reach`（既定1）の円周の、方向 `from`（既定0）から `to`（既定1）までの円弧。
type ArcProps = {
	from: number?,
	to: number?,
	reach: number?,
	width: number?,
	rounded: boolean?,
	color: FaceColor?,
	opacity: number?,
}
-- 中心から距離 `reach`（既定1）までの、方向 `from`（既定0）から `to`（既定1）までの扇形。
type SectorProps = { from: number?, to: number?, reach: number?, color: FaceColor?, opacity: number? }
-- 輪郭の中を塗る。`contours` は `{ x1, y1, x2, y2, ... }` の並びで、座標は中心を原点とする半径に対する割合（右と下が正）。
-- 同じ向きの重なりは塗りつぶし、逆向きに回る輪郭は穴になる。点は1つの文字盤で20000個まで。
type PathProps = { contours: { { number } }, color: FaceColor?, opacity: number? }
-- ドット絵。`rows` は1行1文字列で、`#` が一辺 `size`（px、既定4）の正方形、空白が隙間。方向 `turn`・距離 `reach` が中央。
type PixelsProps = {
	rows: { string },
	size: number?,
	turn: number?,
	reach: number?,
	color: FaceColor?,
	opacity: number?,
}
-- 太い数字1つ（0〜9）を、中央の位置 `x`・`y` と高さ `height`（既定0.5）で描く（どれも半径に対する割合）。輪郭を図形として描く
-- ため、大きさを滑らかに変えられる。
type DigitProps = {
	digit: number,
	x: number?,
	y: number?,
	height: number?,
	color: FaceColor?,
	opacity: number?,
}
-- 位置を決めて置く文字。位置は、方向 `turn` と距離 `reach`、または中心を原点とする `x`・`y`（半径に対する割合、右と下が正）で
-- 決める（既定は中央）。`anchor` はその位置に合わせる所（既定は文字の中央、`"start"` は左端）。`spin` は時計回りに回す量（周の割合）。
-- `bend` は円周に沿って曲げる: `"over"` は文字の頭を外側、`"under"` は内側に向ける。`size` は px（既定19）。
type LabelProps = {
	turn: number?,
	reach: number?,
	x: number?,
	y: number?,
	anchor: ("center" | "start")?,
	spin: number?,
	bend: ("over" | "under")?,
	size: number?,
	weight: ("normal" | "medium" | "bold")?,
	font: ("mono" | "serif" | "engraved")?,
	color: FaceColor?,
	opacity: number?,
}
-- 文字盤の全体を塗る、上端・中央・下端の色の縦のグラデーション。
type BackdropProps = { top: FaceColor, middle: FaceColor, bottom: FaceColor }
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
-- HUD の内容。配列の部分は、上から並べる丸い面（3つまで）。`key` が替わると、前の内容をフェードで消し、面を伸び縮みさせて
-- 新しい内容につなぐ（`fade = false` なら、すぐに出す）。`width` は面の幅（px。広すぎればパネルに収める）で、省くと内容に合わせる（面が1つのとき
-- だけ）。`pointable` は、指して操作するものがあるとき（頭の小さな動きに付いてこないようにする）。`true` にしないとレーザーが素通りし、
-- ボタンなどを押せない。
export type HudContent = { key: string, width: number?, pointable: boolean?, fade: boolean?, [number]: Element }
-- 枠の中を写し取った画像。`nyaw.worker.run` にそのまま渡すと、`{ width, height, pixels }`（`pixels` は RGBA8 の `buffer`）として
-- 届く。ピクセルは、ここからは読めない。
export type FrameImage = { width: number, height: number }
-- 計算の結果（`value`）か、失敗したときは `error` だけ。
type WorkerResult = { value: any?, error: string? }
type SwitchProps = { id: string, on: boolean?, on_change: ((on: boolean) -> ())? }
-- `on_change` は動かすたび、`on_release` は離したときに1回、そのときの値で呼ぶ。`variant = "seek"` はシークバー用の見た目で、
-- `ui.progress` と同じ幅に広がり、指すかつかんでいる間だけハンドルとアクセント色を出す。
type SliderProps = {
	id: string,
	value: number?,
	variant: ("default" | "seek")?,
	on_change: ((value: number) -> ())?,
	on_release: ((value: number) -> ())?,
}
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
	-- 題名は `title` か、`locales/` の文言のキー `title_key`（表示言語を切り替えると題名も替わる）で書く。
	page: (spec: { title: string?, title_key: string?, icon: IconName?, render: () -> Element }) -> (),
	watch: {
		-- 手首の時計の文字盤を登録する（16個まで。`init.luau` 実行中のみ）。`id` は英小文字・数字・ハイフンで、設定では `<プラグイン ID>/<id>` で選ぶ。
		-- `render` は400px 四方の文字盤の UI ツリーを返し、実際のサイズへ縮小して描画する。背景色は nyaw が塗り、文字盤は操作を受け付けない。
		-- 名前は `name` か、`locales/` の文言のキー `name_key`（表示言語を切り替えると名前も替わる）で書く。`kind` は選ぶ画面の絞り込みに使う。
		face: (spec: {
			id: string,
			name: string?,
			name_key: string?,
			kind: ("analog" | "digital")?,
			render: (time: FaceTime) -> Element,
		}) -> (),
		-- 手首の時計に、文字盤の隣に並べてスワイプで切り替える画面を登録する（4個まで。`init.luau` 実行中のみ）。`id` の書き方と
		-- 400px 四方の座標は文字盤と同じで、円に切り抜き、背景は黒、テーマはダークで描く。文字盤の図形と、`ui.button` を使える。
		-- 左右の動きは切り替えに使うため、`ui.progress`、`ui.slider`、`ui.input` は使えない。`visible` を省くと並べる。
		screen: (spec: { id: string, visible: boolean?, render: () -> Element }) -> (),
		-- 登録した画面 `id` を、並べるか決める（`render` 中は呼べない）。
		visible: (id: string, visible: boolean) -> (),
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
		-- ページを開かずに `on_press` を呼ぶボタンを登録する（1つだけ。`init.luau` 実行中のみ）。題名はツールチップに出す。`last` なら
		-- ランチャーの後に置く。
		button: (spec: { title: string?, title_key: string?, icon: IconName?, last: boolean?, on_press: () -> () }) -> (),
	},
	-- ダッシュボード（コンパクトでは、コンポーズモードのボタン）。`hide` は、ユーザーが押した操作のハンドラーからだけ呼べる。
	dashboard: {
		is_open: () -> boolean,
		hide: () -> (),
		-- 開いたか閉じたら呼ぶ関数を登録する（1つだけ。nil で外す）。
		on_change: (callback: ((open: boolean) -> ())?) -> (),
	},
	-- 頭にゆるく付いてくる、視界の下寄りの細いパネル（1つのプラグインに1枚）。`open` は、ユーザーが押した操作のハンドラーから
	-- だけ呼べる。`render` は描くたびに呼ぶ。
	hud: {
		open: (render: () -> HudContent) -> (),
		close: () -> (),
	},
	-- 両手のグリップで出す枠（`capture` 権限が必要）。ユーザーが枠を放すと、その中の画面を1枚だけ写し取って渡す。枠の見た目、音、
	-- 振動は nyaw が決める。
	frame: {
		-- 枠の中を写し取れるランタイムか。
		available: () -> boolean,
		-- 写し取れるかを、読み込んだ直後と、変わったときに受け取る関数を登録する（1つだけ。nil で外す）。
		on_available: (callback: ((available: boolean) -> ())?) -> (),
		-- 枠を出せるようにする。ユーザーが押した操作のハンドラーからだけ呼べ、`nyaw.hud` を出している間だけ働く。放すと `on_release`、
		-- 画像が届くと `on_image`（`image` か、写し取れなかった理由の `error`）を1回呼んで終わる。
		start: (handlers: {
			on_release: (() -> ())?,
			on_image: (captured: { image: FrameImage?, error: string? }) -> (),
		}) -> (),
		stop: () -> (),
	},
	-- 文字をクリップボードへ写す（64 KiB まで。ユーザーが押した操作のハンドラーからだけ呼べる）。`callback` に、写せたかを渡す。
	clipboard: {
		copy: (text: string, callback: ((ok: boolean) -> ())?) -> (),
	},
	-- http か https の URL を、確認のダイアログを出してからブラウザーで開く（ユーザーが押した操作のハンドラーからだけ呼べる）。
	open_url: (url: string) -> (),
	-- プラグインの `.wav` ファイル（4 MiB まで）を1回鳴らす。HUD を出していれば、そこから聞こえる。
	sound: {
		play: (file: string) -> (),
	},
	timer: {
		-- `seconds` 秒後に1回呼ぶ。戻り値は `cancel` に渡す ID。
		after: (seconds: number, callback: () -> ()) -> number,
		-- `seconds` 秒ごとに呼ぶ（最短0.01秒）。
		every: (seconds: number, callback: () -> ()) -> number,
		cancel: (id: number) -> (),
	},
	-- `media` 権限が必要。操作はページか手首の画面のイベントハンドラーから要求し、ハンドラーがエラーなく終了した後に実行する。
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
		-- 再生中のメディアが変わったら呼ぶ関数を登録する（1つだけ。後から登録したものに替わり、nil で外す）。読み込んだ直後にも
		-- 1回呼ぶ。曲、再生と停止、再生元、受け付ける操作、シークで呼び、再生に伴って位置が進むだけでは呼ばない。
		on_change: (callback: (() -> ())?) -> (),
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
	-- 画像処理などの重い計算を、別スレッドの VM で行う（画面を止めない）。
	worker: {
		-- プラグインの `.luau` ファイル `file`（`init.luau` 以外）を読み、返された関数（`return function(input) ... end`）に
		-- `input` を渡して呼ぶ。戻り値か失敗を `callback` に渡す。戻り値は計算の ID。
		-- 計算は要求した順に1つずつ、毎回新しい VM で行う。その VM の `nyaw` には `json`、`hash`、`base64` だけがある。
		-- 渡せる値は、真偽値、数値、文字列、`buffer` と、それらのテーブル（複製して渡す）。文字列と `buffer` は合計32 MiB、
		-- テーブルの項目は20000個、入れ子は32段まで。1つの計算は10秒、512 MiB まで。同時に要求できる計算は、実行中と結果待ちを含めて8件まで。
		-- `render` 中は呼べない。計算が失敗しても、プラグインは止まらない。
		run: (file: string, input: any, callback: (result: WorkerResult) -> ()) -> number,
		-- 計算を取り消す（`callback` は呼ばない）。
		cancel: (id: number) -> (),
	},
	ui: {
		column: (props: StackProps) -> Element,
		row: (props: StackProps) -> Element,
		layers: (props: LayersProps) -> Element,
		image: (src: ImageSource, props: ImageProps?) -> Element,
		progress: (props: ProgressProps) -> Element,
		text: (text: string, props: TextProps?) -> Element,
		icon: (name: IconName, props: IconProps?) -> Element,
		spinner: (props: SpinnerProps?) -> Element,
		button: (props: ButtonProps) -> Element,
		switch: (props: SwitchProps) -> Element,
		slider: (props: SliderProps) -> Element,
		input: (props: InputProps) -> Element,
		hand: (props: HandProps) -> Element,
		dot: (props: DotProps) -> Element,
		arc: (props: ArcProps) -> Element,
		sector: (props: SectorProps) -> Element,
		path: (props: PathProps) -> Element,
		pixels: (props: PixelsProps) -> Element,
		digit: (props: DigitProps) -> Element,
		label: (text: string, props: LabelProps?) -> Element,
		backdrop: (props: BackdropProps) -> Element,
	},
}
