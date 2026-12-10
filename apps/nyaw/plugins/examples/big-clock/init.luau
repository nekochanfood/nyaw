--!strict
-- 大きな数字の文字盤。AOD では時と分だけを出し、見ると日付が、続いて秒が現れる。
local ui = nyaw.ui

nyaw.watch.face({
	id = "big",
	name = nyaw.t("name"),
	render = function(time)
		local clock = ui.text(string.format("%02d:%02d", time.hour, time.minute), {
			id = "big-clock-time",
			size = 120,
			weight = "bold",
		})
		if time.awake < 0.3 then
			return clock
		end
		local date = ui.text(time.date, { size = 28, color = "neutral_text_low" })
		if time.awake < 0.7 then
			return ui.column({ align = "center", gap = "sm", date, clock })
		end
		local second = ui.text(string.format("%02d", time.second), { size = 40, color = "accent_text" })
		return ui.column({ align = "center", gap = "sm", date, clock, second })
	end,
})
