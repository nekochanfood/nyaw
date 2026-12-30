--!strict
-- SPDX-License-Identifier: MPL-2.0
-- nyaw に同梱する QR コードリーダー。バーのボタンを押すとダッシュボードを隠し、両手の枠で囲んだ画面から QR コードを読む。
-- HUD を、ガイド → スピナー（読んでいる間）→ 結果と替える。
local ui, hud, frame = nyaw.ui, nyaw.hud, nyaw.frame

-- HUD の寸法（px）。面の高さは70px。結果は、パネルいっぱいの幅にする（広すぎる幅は、nyaw がパネルに収める）。
local FULL, SQUARE = 720, 70
-- ガイドのアイコンを置く場所の幅、アイコンの大きさ、文の右の余白（アイコンの左の余白とそろえる）。
local MARK, ICON, GAP = 54, 28, 13
local SPINNER = 32
-- 結果の文字の大きさ（px）。
local TEXT_SIZE = 16

type Result = {
	-- 読んだ文字（左から順）。読めなければ空で、failure に理由の文言のキー。
	texts: { string },
	failure: string?,
	selected: number,
	copied: boolean,
	-- 出してからダッシュボードを開いたか（開いて閉じたら消す）。
	opened: boolean,
}

local stage: "none" | "guide" | "reading" | "result" = "none"
local result: Result? = nil
-- 読み取りを始めた回数。前の回の結果を出さないために使う。
local round = 0
local job: number? = nil

local function button(id: string, icon: any, key: string, press: () -> (), primary: boolean?): Element
	return ui.button({
		id = id,
		icon = icon,
		tooltip = nyaw.t(key),
		variant = if primary then "primary" else "default",
		on_press = press,
	})
end

local function guide(): HudContent
	return {
		key = "guide",
		ui.row({
			gap = "none",
			padding = "sm",
			fill = true,
			ui.row({ width = MARK, justify = "center", ui.icon("qr-code", { size = ICON }) }),
			ui.text(nyaw.t("guide"), { id = "qr-guide", truncate = true }),
			ui.row({ width = GAP }),
		}),
	}
end

local function reading(): HudContent
	return {
		key = "reading",
		width = SQUARE,
		pointable = true,
		-- 読み始めた最初の描画から見せる。
		fade = false,
		ui.row({ fill = true, justify = "center", ui.spinner({ size = SPINNER }) }),
	}
end

-- 読み取りをやめ、HUD を閉じる。
local function close()
	stage, result = "none", nil
	round += 1
	if job then
		nyaw.worker.cancel(job)
		job = nil
	end
	frame.stop()
	hud.close()
end

local start: () -> ()

local function is_url(text: string): boolean
	local scheme, rest = string.match(text, "^(%a+)://(.+)$")
	return rest ~= nil and scheme ~= nil and (string.lower(scheme) == "http" or string.lower(scheme) == "https")
end

-- 読んだ文字か、読めなかった理由。
local function text(r: Result): Element
	local shown = r.texts[r.selected]
	return ui.row({
		grow = true,
		padding = "sm",
		ui.text(shown or nyaw.t(r.failure or "unreadable"), {
			id = "qr-text",
			size = TEXT_SIZE,
			weight = "medium",
			color = if shown then "neutral_text" else "neutral_text_low",
			truncate = true,
		}),
	})
end

local function shown_result(r: Result): HudContent
	local shown, many = r.texts[r.selected], #r.texts > 1
	local actions: { Element } = {}
	if shown then
		local selected = r.selected
		table.insert(actions, button("qr-copy", if r.copied then "check" else "copy", if r.copied then "copied" else "copy", function()
			nyaw.clipboard.copy(shown, function(ok)
				if ok and r.selected == selected then
					r.copied = true
				end
			end)
		end))
		if is_url(shown) then
			table.insert(actions, button("qr-open", "arrow-square-out", "open", function()
				nyaw.open_url(shown)
			end, true))
		end
	end
	local function step(by: number)
		return function()
			r.selected = (r.selected - 1 + by) % #r.texts + 1
			r.copied = false
		end
	end
	local main = ui.row({
		fill = true,
		gap = "sm",
		padding = "sm",
		ui.row({
			gap = "sm",
			grow = many,
			button("qr-close", "x", "close", close),
			button("qr-retry", "arrow-clockwise", "retry", function()
				start()
			end),
		}),
		if many
			-- ページ送りは中央に固定し、URL の有無でボタンの位置を動かさない。
			then ui.row({
				gap = "sm",
				button("qr-previous", "caret-left", "previous", step(-1)),
				ui.text(`{r.selected} / {#r.texts}`, { id = "qr-page", size = TEXT_SIZE }),
				button("qr-next", "caret-right", "next", step(1)),
			})
			else text(r),
		ui.row({ gap = "sm", grow = many, justify = "end", table.unpack(actions) } :: any),
	})
	local content: any = { key = "result", width = FULL, pointable = true }
	if many then
		-- 文字は、ボタンの上の段に、幅いっぱいに出す。
		table.insert(content, text(r))
	end
	table.insert(content, main)
	return content
end

local function render(): HudContent
	if stage == "result" and result then
		return shown_result(result)
	end
	return if stage == "guide" then guide() else reading()
end

-- 読み終えた。`read` が無ければ、画像を写し取れなかったか、読む途中で失敗した。
local function finish(read: { texts: { string }, broken: boolean }?)
	job = nil
	-- 読み終えたときにダッシュボードを開いていれば（同じフレームに開いて枠を放したなど）、やめたものとして出さない。
	if nyaw.dashboard.is_open() then
		return close()
	end
	local found = if read then read.texts else {}
	stage = "result"
	result = {
		texts = found,
		failure = if read and not read.broken then "not_found" else "unreadable",
		selected = 1,
		copied = false,
		opened = false,
	}
	nyaw.sound.play(if #found > 0 then "success.wav" else "failure.wav")
end

start = function()
	close()
	nyaw.dashboard.hide()
	stage = "guide"
	local this = round
	hud.open(render)
	frame.start({
		on_release = function()
			stage = "reading"
		end,
		on_image = function(captured)
			-- 読んでいる間にやめたか、次の読み取りを始めていれば、前の結果は出さない。
			if this ~= round then
				return
			end
			stage = "reading"
			if not captured.image then
				return finish(nil)
			end
			job = nyaw.worker.run("decode.luau", captured.image, function(done)
				if this == round then
					finish(done.value)
				end
			end)
		end,
	})
end

nyaw.bar.button({ title_key = "title", icon = "qr-code", last = true, on_press = start })

-- 枠の中を写し取れるランタイムでだけ、ボタンを出す。
nyaw.bar.visible(false)
frame.on_available(function(available)
	nyaw.bar.visible(available)
end)

nyaw.dashboard.on_change(function(open)
	if stage == "guide" or stage == "reading" then
		-- 読み取り中にダッシュボードを開いたら、やめる。
		if open then
			close()
		end
	elseif stage == "result" and result then
		if open then
			result.opened = true
		elseif result.opened then
			close()
		end
	end
end)
