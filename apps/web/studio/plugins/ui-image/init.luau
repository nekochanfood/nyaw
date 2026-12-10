--!strict
local ui = nyaw.ui

nyaw.page({
	title = "Image",
	render = function()
		local m = nyaw.media.current()
		local theme: ("light" | "dark")? = if m and m.light == true
			then "light"
			elseif m and m.light == false then "dark"
			else nil
		return ui.layers({
			theme = theme,
			ui.image("media:backdrop", { rounded = true, dim = true }),
			ui.column({
				fill = true,
				padding = "xl",
				justify = "center",
				align = "center",
				gap = "xl",
				ui.text(
					"ui.layers + ui.image(\"media:backdrop\", { dim = true })",
					{ size = "md", weight = "bold" }
				),
				ui.row({
					gap = "xl",
					ui.column({
						align = "center",
						gap = "sm",
						ui.image("media:art", { size = 200, rounded = true }),
						ui.text("media:art (rounded = true)", { size = "sm", color = "neutral_text_low" }),
					}),
					ui.column({
						align = "center",
						gap = "sm",
						ui.image("media:art", { size = 200, rounded = false }),
						ui.text("media:art (rounded = false)", { size = "sm", color = "neutral_text_low" }),
					}),
					ui.column({
						align = "center",
						gap = "sm",
						ui.image("media:app-icon", { size = 200, rounded = true, fallback = "music-notes" }),
						ui.text("fallback = \"music-notes\"", { size = "sm", color = "neutral_text_low" }),
					}),
				}),
			}),
		})
	end,
})
