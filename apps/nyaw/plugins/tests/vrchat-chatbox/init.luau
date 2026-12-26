--!strict
-- OSC（OSCQuery）を試すための例: VRChat のチャットボックスに文を送る。VRChat は OSCQuery で
-- VRChat-Client-<番号> と名乗るので、見つけた最初のものへ送る。
local ui = nyaw.ui

-- チャットボックスに出せる文字数（VRChat の上限）。
local MAX_CHARS = 144
-- 検出した送信先を再表示する間隔（秒。検出は別スレッドのため、再描画で反映する）。
local REFRESH_SECONDS = 2

local text = ""
local sound = true
local sent: string? = nil
-- 描画時に表示した送信先（送信は画面上に表示した相手に対して行う）。
local shown: string? = nil
-- 最後にタイピング状態フラグを通知した送信先と、その状態。
local typing_to: string? = nil
local typing_on = false

-- `s` を MAX_CHARS 文字までに切り詰める（UTF-8 の文字の途中では切らない）。
local function clip(s: string): string
	local count = utf8.len(s)
	if not count or count <= MAX_CHARS then
		return s
	end
	local cut = utf8.offset(s, MAX_CHARS + 1)
	return if cut then string.sub(s, 1, cut - 1) else s
end

-- `{name}` を `value` に置き換えた文言。
local function fill(key: string, name: string, value: string): string
	local out = string.gsub(nyaw.t(key), "{" .. name .. "}", function()
		return value
	end)
	return out
end

-- 送信先（検出した VRChat のうち最初のもの。未検出なら `nil`）。
local function target(): string?
	return nyaw.osc.services()[1]
end

-- タイピング状態フラグを現在の送信先へ通知する（送信先が変わった場合も現在状態を通知する）。
local function tell_typing(to: string?)
	local on = text ~= ""
	-- 送信先が変わったら、前の送信先のタイピング状態フラグをオフにする。
	if typing_to and typing_to ~= to and typing_on then
		nyaw.osc.send(typing_to, "/chatbox/typing", { false })
		typing_to, typing_on = nil, false
	end
	if to and (to ~= typing_to or on ~= typing_on) then
		nyaw.osc.send(to, "/chatbox/typing", { on })
		typing_to, typing_on = to, on
	end
end

local function send()
	local service = shown
	if not service or text == "" then
		return
	end
	-- /chatbox/input: 文、すぐに出すか（キーボードを開かずに出す）、通知音を鳴らすか。
	-- 引数の型（OscArg）はプラグインから参照できないので、any の配列で渡す。
	local args: { any } = { text, true, sound }
	nyaw.osc.send(service, "/chatbox/input", args)
	sent = text
	text = ""
	tell_typing(service)
end

nyaw.page({
	title = nyaw.t("title"),
	icon = "microphone",
	render = function()
		local service = target()
		shown = service
		local children: any = {
			gap = "md",
			if service
				then ui.text(fill("found", "service", service), { color = "neutral_text_low" })
				else ui.text(nyaw.t("not_found"), { color = "danger_text" }),
			ui.input({
				id = "message",
				value = text,
				placeholder = nyaw.t("placeholder"),
				on_change = function(v)
					text = clip(v)
					-- 入力中は VRChat の頭上にタイピング状態を表示する。
					tell_typing(shown)
				end,
				-- Enter では、入力欄に出していた値を送る。
				on_submit = function(v)
					text = clip(v)
					send()
				end,
			}),
			ui.row({
				justify = "between",
				ui.text(nyaw.t("sound"), { truncate = true }),
				ui.switch({
					id = "sound",
					on = sound,
					on_change = function(on)
						sound = on
					end,
				}),
			}),
			ui.button({
				id = "send",
				label = nyaw.t("send"),
				variant = "primary",
				disabled = service == nil or text == "",
				on_press = send,
			}),
		}
		if sent then
			table.insert(children, ui.text(fill("sent", "text", sent), { color = "neutral_text_low" }))
		end
		return ui.column(children)
	end,
})

-- 検出した送信先は再描画時に反映されるため、定期的に再描画する。送信先が変わったらタイピング状態も再通知する。
nyaw.timer.every(REFRESH_SECONDS, function()
	tell_typing(shown)
end)
