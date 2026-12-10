--!strict
local ui = nyaw.ui

nyaw.page({
	title = "Buttons",
	render = function()
		return ui.column({
			gap = "xl",
			ui.column({
				gap = "sm",
				ui.text("Variants", { size = "sm", color = "neutral_text_low", weight = "bold" }),
				ui.row({
					gap = "md",
					ui.button({ id = "b-default", label = "default", variant = "default" }),
					ui.button({ id = "b-primary", label = "primary", variant = "primary" }),
					ui.button({ id = "b-danger", label = "danger", variant = "danger" }),
					ui.button({ id = "b-ghost", label = "ghost", variant = "ghost" }),
					ui.button({ id = "b-glass", label = "glass", variant = "glass" }),
				}),
			}),
			ui.column({
				gap = "sm",
				ui.text("With icon & Icon-only", { size = "sm", color = "neutral_text_low", weight = "bold" }),
				ui.row({
					gap = "md",
					ui.button({ id = "b-icon-label", label = "Add", icon = "plus", variant = "primary" }),
					ui.button({ id = "b-icon-reload", label = "Reload", icon = "arrow-clockwise" }),
					ui.button({ id = "b-icon-play", icon = "play", tooltip = "Play" }),
					ui.button({ id = "b-icon-gear", icon = "gear", variant = "ghost", tooltip = "Settings" }),
					ui.button({ id = "b-icon-star", icon = "star", variant = "primary", tooltip = "Favourite" }),
				}),
			}),
			ui.column({
				gap = "sm",
				ui.text("Disabled state", { size = "sm", color = "neutral_text_low", weight = "bold" }),
				ui.row({
					gap = "md",
					ui.button({ id = "b-dis-default", label = "default", disabled = true }),
					ui.button({ id = "b-dis-primary", label = "primary", variant = "primary", disabled = true }),
					ui.button({ id = "b-dis-icon", icon = "skip-forward", disabled = true }),
				}),
			}),
		})
	end,
})
