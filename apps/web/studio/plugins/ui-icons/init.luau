--!strict
local ui = nyaw.ui

local ICONS = {
	"app-window", "arrow-clockwise", "bell", "broadcast",
	"camera", "caret-left", "caret-right", "check",
	"clock", "gear", "heart", "house",
	"info", "link", "microphone", "minus",
	"music-note", "music-notes", "palette", "pause",
	"play", "playlist", "plus", "puzzle-piece",
	"qr-code", "record", "skip-back", "skip-forward",
	"speaker-high", "star", "timer", "video-camera",
	"warning", "x",
}

nyaw.page({
	title = "Icons",
	render = function()
		local rows: { any } = { gap = "md" }
		local cols = 4
		for i = 1, #ICONS, cols do
			local row: { any } = { gap = "md" }
			for j = i, math.min(i + cols - 1, #ICONS) do
				local name: any = ICONS[j]
				table.insert(
					row,
					ui.row({
						width = 216,
						gap = "sm",
						ui.icon(name, { size = "lg" }),
						ui.text(name, { size = "sm", color = "neutral_text_low" }),
					})
				)
			end
			table.insert(rows, ui.row(row))
		end
		return ui.column(rows)
	end,
})
