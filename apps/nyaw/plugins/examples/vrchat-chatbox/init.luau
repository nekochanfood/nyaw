--!strict
-- OSC（OSCQuery）を試すための例: VRChat のチャットボックスに文を送る。VRChat は OSCQuery で
-- VRChat-Client-<番号> と名乗るので、見つけた最初のものへ送る。
local ui = nyaw.ui

-- チャットボックスに出せる文字数（VRChat の上限）。
local MAX_CHARS = 144
-- 見つけた送り先を出し直す間隔（秒。見つけるのは別のスレッドなので、描き直して出す）。
local REFRESH_SECONDS = 2

local text = ""
local sound = true
local sent: string? = nil
-- 描いたときに出した送り先（送るのは、画面で見せた相手にする）。
local shown: string? = nil
-- 最後に打っている印を知らせた送り先と、そのときの状態。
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

-- 送り先（見つけた VRChat のうち最初のもの。見つけていなければ nil）。
local function target(): string?
	return nyaw.osc.services()[1]
end

-- 打っている印を、今の送り先へ知らせる（送り先が替わったときも、今の状態を知らせる）。
local function tell_typing(to: string?)
	local on = text ~= ""
	-- 送り先が替わったら、前の送り先の打っている印は消しておく。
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
					-- 打っている間は、VRChat の頭の上に打っている印を出す。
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

-- 見つけた送り先は描き直したときに出すので、少しずつ描き直す。送り先が替わったら、打っている印も知らせ直す。
nyaw.timer.every(REFRESH_SECONDS, function()
	tell_typing(shown)
end)
