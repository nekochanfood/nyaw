-- nyaw のプラグインの API（版 1）の型。luau-lsp に `--definitions=@nyaw=<このファイル>` で渡す。
-- 実装は crates/plugins。API を変えたら、この定義も変える（crates/plugins のテストが名前の漏れを検査する）。

type Size = "sm" | "md" | "lg" | "xl" | "xxl"
type Gap = "none" | "xs" | "sm" | "md" | "lg" | "xl"
type Color = "neutral_text" | "neutral_text_low" | "accent_text" | "danger_text"
type IconName =
	"arrow-clockwise"
	| "bell"
	| "broadcast"
	| "camera"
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

type StackProps = { gap: Gap?, [number]: Element }
type TextProps = { id: string?, size: Size?, weight: ("normal" | "bold")?, color: Color? }
type IconProps = { size: Size?, color: Color? }
type ButtonProps = {
	id: string,
	label: string,
	icon: IconName?,
	variant: ("default" | "primary" | "danger" | "ghost")?,
	disabled: boolean?,
	on_press: (() -> ())?,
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
	ui: {
		column: (props: StackProps) -> Element,
		row: (props: StackProps) -> Element,
		text: (text: string, props: TextProps?) -> Element,
		icon: (name: IconName, props: IconProps?) -> Element,
		button: (props: ButtonProps) -> Element,
		switch: (props: SwitchProps) -> Element,
		slider: (props: SliderProps) -> Element,
	},
}
