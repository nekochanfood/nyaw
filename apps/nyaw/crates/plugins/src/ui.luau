-- nyaw.ui: 画面の部品を作る関数。部品は種類（kind）を持つテーブルで、nyaw が検査して描く。
-- 配列の部分は子、名前の付いた項目は属性になる（ui.column{ gap = "lg", ui.text("a"), ui.text("b") }）。
local ui = {}

local function kind(name)
	return function(props)
		props = props or {}
		props.kind = name
		return props
	end
end

ui.column = kind("column")
ui.row = kind("row")
ui.layers = kind("layers")
ui.progress = kind("progress")
ui.button = kind("button")
ui.switch = kind("switch")
ui.slider = kind("slider")
ui.input = kind("input")
ui.spinner = kind("spinner")
-- 文字盤の図形（文字盤でだけ使える）。
ui.hand = kind("hand")
ui.dot = kind("dot")
ui.arc = kind("arc")
ui.sector = kind("sector")
ui.path = kind("path")
ui.pixels = kind("pixels")
ui.digit = kind("digit")
ui.backdrop = kind("backdrop")

function ui.text(text, props)
	props = props or {}
	props.kind = "text"
	props.text = text
	return props
end

function ui.label(text, props)
	props = props or {}
	props.kind = "label"
	props.text = text
	return props
end

function ui.icon(name, props)
	props = props or {}
	props.kind = "icon"
	props.name = name
	return props
end

function ui.image(src, props)
	props = props or {}
	props.kind = "image"
	props.src = src
	return props
end

return ui
