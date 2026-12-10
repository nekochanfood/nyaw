--!strict
local ui = nyaw.ui

nyaw.page({
	title = "Layout",
	render = function()
		return ui.column({
			fill = true,
			gap = "xl",
			ui.column({
				gap = "sm",
				ui.text("ui.row (justify = \"between\")", { size = "sm", color = "neutral_text_low" }),
				ui.row({
					justify = "between",
					width = 900,
					ui.button({ id = "start", label = "Start" }),
					ui.button({ id = "middle", label = "Center", variant = "primary" }),
					ui.button({ id = "end", label = "End" }),
				}),
			}),
			ui.column({
				gap = "sm",
				ui.text("ui.row (gap = \"xs\" / \"md\" / \"xl\")", { size = "sm", color = "neutral_text_low" }),
				ui.row({
					gap = "xs",
					ui.button({ id = "g-xs-1", label = "xs" }),
					ui.button({ id = "g-xs-2", label = "4 px" }),
					ui.button({ id = "g-xs-3", label = "gap" }),
				}),
				ui.row({
					gap = "md",
					ui.button({ id = "g-md-1", label = "md" }),
					ui.button({ id = "g-md-2", label = "12 px" }),
					ui.button({ id = "g-md-3", label = "gap" }),
				}),
				ui.row({
					gap = "xl",
					ui.button({ id = "g-xl-1", label = "xl" }),
					ui.button({ id = "g-xl-2", label = "24 px" }),
					ui.button({ id = "g-xl-3", label = "gap" }),
				}),
			}),
			ui.column({
				gap = "sm",
				ui.text("ui.column (align = \"start\" / \"center\" / \"end\")", { size = "sm", color = "neutral_text_low" }),
				ui.row({
					gap = "xl",
					ui.column({
						width = 260,
						align = "start",
						gap = "xs",
						ui.text("align = \"start\"", { size = "sm", color = "neutral_text_low" }),
						ui.button({ id = "a-start", label = "Item" }),
					}),
					ui.column({
						width = 260,
						align = "center",
						gap = "xs",
						ui.text("align = \"center\"", { size = "sm", color = "neutral_text_low" }),
						ui.button({ id = "a-center", label = "Item" }),
					}),
					ui.column({
						width = 260,
						align = "end",
						gap = "xs",
						ui.text("align = \"end\"", { size = "sm", color = "neutral_text_low" }),
						ui.button({ id = "a-end", label = "Item" }),
					}),
				}),
			}),
		})
	end,
})
