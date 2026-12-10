--!strict
local ui = nyaw.ui

nyaw.page({
	title = "Media Widget",
	icon = "music-note",
	render = function()
		local m = nyaw.media.current()
		return ui.column({
			ui.text(if m then m.title else "Nothing playing"),
		})
	end,
})
