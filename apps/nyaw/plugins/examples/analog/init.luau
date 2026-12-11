--!strict
-- 針の文字盤。外周の輪が 1 分で満ちる。AOD では時針と分針だけを出し、見ると目盛りが伸び、輪と秒針が現れる。
local ui = nyaw.ui

nyaw.watch.face({
	id = "hands",
	name = nyaw.t("name"),
	render = function(time)
		local shown = math.clamp(time.awake * 2 - 0.5, 0, 1)
		local shapes = {}
		if shown > 0 then
			for i = 0, 11 do
				local long = i % 3 == 0
				table.insert(shapes, ui.hand({
					turn = i / 12,
					from = 0.92 - (if long then 0.12 else 0.06) * shown,
					to = 0.92,
					width = if long then 6 else 3,
					rounded = true,
					color = "neutral_text_low",
				}))
			end
			table.insert(shapes, ui.arc({ to = time.second / 60, reach = 0.98, width = 6, rounded = true, color = "accent_solid", opacity = shown }))
		end
		table.insert(shapes, ui.hand({ turn = time.turns.hour, to = 0.5, width = 12, rounded = true }))
		table.insert(shapes, ui.hand({ turn = time.turns.minute, to = 0.75, width = 8, rounded = true }))
		if shown > 0 then
			table.insert(shapes, ui.hand({ turn = time.turns.second, from = -0.15, to = 0.82, width = 3, color = "accent_solid", opacity = shown }))
			table.insert(shapes, ui.dot({ radius = 7, color = "accent_solid", opacity = shown }))
		end
		return ui.layers(shapes)
	end,
})
