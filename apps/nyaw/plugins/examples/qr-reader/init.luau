--!strict
-- QR コードリーダー。両手のグリップで QR コードを囲んで放すと、読んだ文字を出す（新しいものから 5 件）。
local ui = nyaw.ui

local MAX_HISTORY = 5
local history: { string } = {}
local failure: string? = nil

nyaw.qr.on_scan(function(result)
	if result.text then
		table.insert(history, 1, result.text)
		if #history > MAX_HISTORY then
			table.remove(history)
		end
		failure = nil
	else
		failure = result.error
	end
end)

nyaw.page({
	title = nyaw.t("title"),
	icon = "qr-code",
	render = function()
		if not nyaw.qr.available() then
			return ui.column({ gap = "md", ui.text(nyaw.t("unavailable"), { color = "neutral_text_low" }) })
		end
		local column = { gap = "md" } :: any
		table.insert(column, ui.text(nyaw.t("how"), { color = "neutral_text_low" }))
		if failure then
			table.insert(column, ui.text(nyaw.t("failed") .. failure, { id = "qr-error", color = "danger_text" }))
		end
		if #history == 0 then
			table.insert(column, ui.text(nyaw.t("empty"), { color = "neutral_text_low" }))
		end
		for i, text in history do
			table.insert(column, ui.text(text, { id = `qr-text-{i}`, size = if i == 1 then "lg" else "md" }))
		end
		table.insert(
			column,
			ui.button({ id = "qr-clear", label = nyaw.t("clear"), disabled = #history == 0, on_press = function()
				history = {}
				failure = nil
			end })
		)
		return ui.column(column)
	end,
})
