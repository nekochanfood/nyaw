--!strict
-- カウンターページ。ボタンで加算し、スイッチをオンにすると1秒ごとに加算する。
local ui = nyaw.ui

local count = 0
local ticking: number? = nil

nyaw.page({
	title = nyaw.t("title"),
	icon = "timer",
	render = function()
		return ui.column({
			gap = "lg",
			ui.text(tostring(count), { id = "counter-value", size = "xxl", weight = "bold" }),
			ui.row({
				ui.button({ id = "counter-add", label = nyaw.t("add"), icon = "plus", variant = "primary", on_press = function()
					count += 1
				end }),
				ui.button({ id = "counter-reset", label = nyaw.t("reset"), on_press = function()
					count = 0
				end }),
			}),
			ui.row({
				ui.text(nyaw.t("auto"), { color = "neutral_text_low" }),
				ui.switch({ id = "counter-auto", on = ticking ~= nil, on_change = function(on: boolean)
					if on then
						ticking = nyaw.timer.every(1, function()
							count += 1
						end)
					elseif ticking then
						nyaw.timer.cancel(ticking)
						ticking = nil
					end
				end }),
			}),
		})
	end,
})
