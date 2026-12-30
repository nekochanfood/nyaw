--!strict
-- SPDX-License-Identifier: MIT
-- nyaw に同梱する、再生中の画面。再生中のメディアがある間だけ、バーのボタンと、手首の時計の画面を出す。
local ui = nyaw.ui
local media = nyaw.media

-- シークバーの行の幅（px）。曲名とアーティストもこの幅で省略する。
local WIDTH = 560
-- アーティストと案内の文字の大きさ（px）。
local TEXT_SIZE = 16
-- 要素に渡せる文字列長の上限（バイト）。曲名などがこれを超えると UI ツリーが拒否され、プラグインが停止する。
local MAX_TEXT = 4096

-- `s` を MAX_TEXT バイトまでに切り詰める。UTF-8 の文字の途中（続きのバイト 10xxxxxx の手前）では切らない。
local function clip(s: string): string
	if #s <= MAX_TEXT then
		return s
	end
	local n = MAX_TEXT
	while n > 0 and bit32.band(string.byte(s, n + 1), 0xC0) == 0x80 do
		n -= 1
	end
	return string.sub(s, 1, n)
end

-- 秒を「分:秒」（1時間以上なら「時:分:秒」）へ整形する。
local function clock(seconds: number): string
	local s = math.floor(seconds)
	if s >= 3600 then
		return string.format("%d:%02d:%02d", s // 3600, s // 60 % 60, s % 60)
	end
	return string.format("%d:%02d", s // 60, s % 60)
end

-- 操作のボタンのアイコン（型定義の名前はプラグインからは参照できないので、使うものをここに書く）。
type Icon = "caret-left" | "caret-right" | "skip-back" | "skip-forward" | "play" | "pause"

-- 背景の画像の上に置く、アイコンだけのボタン。押せないときは薄く出す。
local function control(id: string, icon: Icon, key: string, enabled: boolean, press: () -> ())
	return ui.button({
		id = id,
		icon = icon,
		variant = "glass",
		tooltip = nyaw.t(key),
		disabled = not enabled,
		on_press = press,
	})
end

-- ページ: ジャケットをぼかした背景に、アプリのボタン、ジャケット、曲名、アーティスト、シークバー、再生の操作を置く。
local function page(): Element
	local m = media.current()
	if not m then
		return ui.column({
			fill = true,
			align = "center",
			justify = "center",
			ui.text(nyaw.t("nothing_playing"), { size = TEXT_SIZE, color = "neutral_text_low" }),
		})
	end
	-- 背景の画像が明るければライトテーマ（暗い文字）、暗ければダークテーマで描く。
	local theme: ("light" | "dark")? = if m.light == true then "light" elseif m.light == false then "dark" else nil
	local top = ui.row({
		justify = "between",
		ui.button({
			id = "now-playing-app",
			label = clip(m.app.name),
			image = "media:app-icon",
			icon = "app-window",
			variant = "glass",
			tooltip = nyaw.t(if m.app.can_open then "open_app" else "app_unavailable"),
			disabled = not m.app.can_open,
			on_press = media.open_app,
		}),
		-- メディアのセッションが複数あるときだけ、前後のメディアへの切り替えを出す。
		if m.sessions > 1
			then ui.row({
				gap = "sm",
				control("now-playing-previous-media", "caret-left", "previous_media", true, function()
					media.switch(false)
				end),
				control("now-playing-next-media", "caret-right", "next_media", true, function()
					media.switch(true)
				end),
			})
			else ui.row({}),
	})
	local duration = m.duration
	local seek = if duration and m.controls.seek
		then function(at: number)
			media.seek(at * duration)
		end
		else nil
	return ui.layers({
		theme = theme,
		ui.image("media:backdrop", { rounded = true, dim = true }),
		ui.column({ fill = true, padding = "lg", top }),
		ui.column({
			fill = true,
			align = "center",
			justify = "center",
			gap = 20,
			ui.image("media:art", { size = 280, rounded = true, fallback = "music-notes" }),
			ui.column({
				align = "center",
				gap = "sm",
				ui.text(clip(m.title), {
					id = "now-playing-title",
					size = "lg",
					weight = "bold",
					truncate = true,
					max_width = WIDTH,
				}),
				ui.text(clip(m.artist), {
					size = TEXT_SIZE,
					color = "neutral_text_low",
					truncate = true,
					max_width = WIDTH,
				}),
			}),
			ui.column({
				align = "center",
				gap = 16,
				ui.row({
					gap = "sm",
					width = WIDTH,
					ui.text(clock(m.position), { id = "now-playing-position", size = "sm", color = "neutral_text_low" }),
					ui.progress({
						id = "now-playing-seek",
						value = if duration then m.position / math.max(duration, 0.001) else 0,
						on_seek = seek,
					}),
					ui.text(if duration then clock(duration) else "--:--", {
						id = "now-playing-duration",
						size = "sm",
						color = "neutral_text_low",
					}),
				}),
				ui.row({
					gap = "lg",
					control("now-playing-previous", "skip-back", "previous", m.controls.previous, media.previous),
					control(
						"now-playing-play-pause",
						if m.playing then "pause" else "play",
						if m.playing then "pause" else "play",
						m.controls.play_pause,
						media.play_pause
					),
					control("now-playing-next", "skip-forward", "next", m.controls.next, media.next),
				}),
			}),
		}),
	})
end

-- 手首の画面: ジャケットを暗くして円いっぱいに敷き、曲名、アーティスト、再生の操作を重ねる。再生位置は縁のリングで示す
-- だけにする（横に動かすシークバーは、画面を切り替えるスワイプと区別できない）。寸法は直径400px の画面での値。
local TEXT = 320
local BUTTON, PLAY, GLYPH = 72, 84, 36
local RING, RING_WIDTH = 0.96, 6

local function round(id: string, icon: Icon, key: string, size: number, enabled: boolean, press: () -> ())
	return ui.button({
		id = id,
		icon = icon,
		variant = "glass",
		size = size,
		icon_size = GLYPH,
		-- 再生のボタンは、押せる間はいつも背景を出して目立たせる。
		selected = size == PLAY and enabled,
		tooltip = nyaw.t(key),
		disabled = not enabled,
		on_press = press,
	})
end

local function watch(): Element
	local m = media.current()
	if not m then
		return ui.layers({})
	end
	local layers: { Element } = { ui.image("media:art", { dim = true }) }
	if m.duration and m.duration > 0 then
		local played = math.clamp(m.position / m.duration, 0, 1)
		table.insert(layers, ui.arc({ reach = RING, width = RING_WIDTH, color = "#ffffff", opacity = 0.25 }))
		table.insert(layers, ui.arc({ to = played, reach = RING, width = RING_WIDTH, rounded = true, color = "#ffffff" }))
	end
	table.insert(layers, ui.column({
		fill = true,
		align = "center",
		justify = "center",
		gap = 18.8,
		ui.column({
			align = "center",
			gap = 3.2,
			ui.text(clip(m.title), {
				id = "wrist-title",
				size = 36,
				line_height = 1.3,
				weight = "bold",
				color = "#ffffff",
				truncate = true,
				max_width = TEXT,
			}),
			ui.text(clip(m.artist), {
				size = 24,
				line_height = 1.3,
				color = "#ffffff",
				opacity = 0.8,
				truncate = true,
				max_width = TEXT,
			}),
		}),
		ui.row({
			gap = 14,
			round("wrist-previous", "skip-back", "previous", BUTTON, m.controls.previous, media.previous),
			round(
				"wrist-play-pause",
				if m.playing then "pause" else "play",
				if m.playing then "pause" else "play",
				PLAY,
				m.controls.play_pause,
				media.play_pause
			),
			round("wrist-next", "skip-forward", "next", BUTTON, m.controls.next, media.next),
		}),
	}))
	return ui.layers(layers :: any)
end

nyaw.page({ title_key = "title", icon = "playlist", render = page })
nyaw.watch.screen({ id = "now-playing", visible = false, render = watch })

-- 再生中のメディアがある間だけ、バーのボタンと手首の画面を出す。再生している間は、再生位置を進めるため毎秒再描画する。
local ticking: number? = nil
media.on_change(function()
	local m = media.current()
	nyaw.bar.visible(m ~= nil)
	nyaw.watch.visible("now-playing", m ~= nil)
	if m and m.playing then
		ticking = ticking or nyaw.timer.every(1, function() end)
	elseif ticking then
		nyaw.timer.cancel(ticking)
		ticking = nil
	end
end)
