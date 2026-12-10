--!strict
local ui = nyaw.ui

nyaw.page({
	title = "Text",
	render = function()
		return ui.column({
			gap = "lg",
			ui.text("Sizes", { size = "sm", color = "neutral_text_low", weight = "bold" }),
			ui.column({
				gap = "xs",
				ui.text("xxl — 48 px", { size = "xxl", weight = "bold" }),
				ui.text("xl — 32 px", { size = "xl", weight = "bold" }),
				ui.text("lg — 24 px", { size = "lg" }),
				ui.text("md — 19 px (default)", { size = "md" }),
				ui.text("sm — 14 px", { size = "sm" }),
			}),
			ui.text("Weights & Colours", { size = "sm", color = "neutral_text_low", weight = "bold" }),
			ui.row({
				gap = "xl",
				align = "start",
				ui.column({
					gap = "xs",
					ui.text("weight = \"normal\"", { weight = "normal" }),
					ui.text("weight = \"bold\"", { weight = "bold" }),
				}),
				ui.column({
					gap = "xs",
					ui.text("neutral_text (default)", { color = "neutral_text" }),
					ui.text("neutral_text_low", { color = "neutral_text_low" }),
					ui.text("accent_text", { color = "accent_text" }),
					ui.text("danger_text", { color = "danger_text" }),
				}),
			}),
			ui.text("Truncation (truncate = true, max_width = 360)", { size = "sm", color = "neutral_text_low", weight = "bold" }),
			ui.text(
				"Long text is clipped with an ellipsis when truncate is enabled and max_width is reached.",
				{ truncate = true, max_width = 360 }
			),
		})
	end,
})
