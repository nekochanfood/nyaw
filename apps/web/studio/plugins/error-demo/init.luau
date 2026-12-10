--!strict
local ui = nyaw.ui

nyaw.page({
	title = "Error Demo",
	render = function()
		local items: any = nil
		return ui.column({
			ui.text(items.label),
		})
	end,
})
