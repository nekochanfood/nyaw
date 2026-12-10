-- nyaw のプラグインの API（版 1）の型。luau-lsp に `--definitions=@nyaw=<このファイル>` で渡す。
-- 実装は crates/plugins。API を変えたら、この定義も変える（crates/plugins のテストが名前の漏れを検査する）。

type Size = "sm" | "md" | "lg" | "xl" | "xxl"
type Gap = "none" | "xs" | "sm" | "md" | "lg" | "xl"
type Color = "neutral_text" | "neutral_text_low" | "accent_text" | "danger_text"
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
	size: Size?,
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
type SwitchProps = { id: string, on: boolean?, on_change: ((on: boolean) -> ())? }
type SliderProps = { id: string, value: number?, on_change: ((value: number) -> ())? }

declare nyaw: {
	-- ページを登録する。render は描き直すたびに呼ばれ、部品の木を返す。icon はランチャーとバーのボタンのアイコン。
	page: (spec: { title: string, icon: IconName?, render: () -> Element }) -> (),
	-- プラグインの locales/<言語>.toml の文言。無ければ英語、それも無ければキーそのもの。
	t: (key: string) -> string,
	json: {
		encode: (value: any) -> string,
		decode: (text: string) -> any,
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
	},
}
