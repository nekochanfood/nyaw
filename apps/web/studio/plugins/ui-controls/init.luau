--!strict
local ui = nyaw.ui

nyaw.page({
	title = "Controls",
	render = function()
		return ui.column({
			gap = "xl",
			ui.column({
				gap = "sm",
				ui.text("ui.switch", { size = "sm", color = "neutral_text_low", weight = "bold" }),
				ui.row({
					gap = "xl",
					ui.row({
						gap = "md",
						ui.text("on = false", { color = "neutral_text_low" }),
						ui.switch({ id = "sw-off", on = false }),
					}),
					ui.row({
						gap = "md",
						ui.text("on = true", { color = "neutral_text_low" }),
						ui.switch({ id = "sw-on", on = true }),
					}),
				}),
			}),
			ui.column({
				gap = "sm",
				ui.text("ui.slider", { size = "sm", color = "neutral_text_low", weight = "bold" }),
				ui.row({
					gap = "lg",
					width = 520,
					ui.text("0.25", { size = "sm", color = "neutral_text_low" }),
					ui.slider({ id = "sl-low", value = 0.25 }),
				}),
				ui.row({
					gap = "lg",
					width = 520,
					ui.text("0.75", { size = "sm", color = "neutral_text_low" }),
					ui.slider({ id = "sl-high", value = 0.75 }),
				}),
			}),
			ui.column({
				gap = "sm",
				ui.text("ui.progress", { size = "sm", color = "neutral_text_low", weight = "bold" }),
				ui.row({
					gap = "md",
					width = 520,
					ui.text("01:24", { size = "sm", color = "neutral_text_low" }),
					ui.progress({ id = "pr-seek", value = 0.37 }),
					ui.text("03:45", { size = "sm", color = "neutral_text_low" }),
				}),
				ui.row({
					gap = "md",
					width = 520,
					ui.text("75%", { size = "sm", color = "neutral_text_low" }),
					ui.progress({ id = "pr-fill", value = 0.75 }),
				}),
			}),
		})
	end,
})
