--!strict
local ui = nyaw.ui

nyaw.page({
	title = "Stopwatch",
	icon = "clock",
	render = function()
		return ui.column({
			ui.text("00:00.0", { size = "xxl", weight = "bold" }),
		})
	end,
})
