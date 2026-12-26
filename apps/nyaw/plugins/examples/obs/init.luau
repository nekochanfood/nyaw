--!strict
-- OBS のコントローラー。obs-websocket（v5）につなぎ、録画と配信の開始と停止、リプレイの保存、シーンの切り替え、
-- 音声の消音を行う。つながっている間だけ、バーにボタンを出す。つなぐ先とパスワードは、このページで入れて残す。
local ui = nyaw.ui

local DEFAULT_HOST = "localhost"
local DEFAULT_PORT = "4455"
-- つないだことがあれば、切れた後この秒数ごとにつなぎ直す（OBS を後から起動しても、ボタンが出るように）。
local RETRY_SECONDS = 10
-- WebSocket がつながってから、OBS の認証の手順を終えるまでの時間の上限（終えなければ切り、つなぎ直す）。
local IDENTIFY_SECONDS = 10
-- 応答を待つ要求の数（応答を返さない相手に、待つ関数をためない）。
local MAX_WAITING = 64
-- 結果を待つユーザー操作の数（状態のリロードとは別にカウントする。押下回数分のみのため通常は超えない）。
local MAX_ACTIONS = 32
-- obs-websocket のイベントの種類（General、Scenes、Inputs、Outputs）。
local EVENTS = 1 + 4 + 8 + 64

type State = "idle" | "connecting" | "connected"
type Input = { name: string, muted: boolean }

local host = nyaw.storage.get("host") or DEFAULT_HOST
local port = nyaw.storage.get("port") or DEFAULT_PORT
local password = nyaw.storage.get("password") or ""
-- wss でつなぐか（OBS は TLS を持たないので、TLS を終える中継を置いたときに使う）。
local secure = nyaw.storage.get("secure") == "1"
-- 一度つなげたら、次からは自分でつなぐ（「切る」を押したらやめる）。
local auto = nyaw.storage.get("auto") == "1"

local socket: number? = nil
local state: State = "idle"
local problem: string? = nil
-- OBS が操作（録画、配信、リプレイ、シーン、消音）を受け付けなかったか。
local refused = false
local recording = false
local streaming = false
-- リプレイバッファーが動いているか（OBS で有効にしていなければ nil）。
local replay: boolean? = nil
local scenes: { string } = {}
local current: string? = nil
local inputs: { Input } = {}
local waiting: { [string]: (ok: boolean, data: any) -> () } = {}
local waiting_count = 0
-- 結果を待っているユーザー操作（要求 ID）。拒否された場合はページに表示する。
local actions: { [string]: boolean } = {}
local actions_count = 0
-- この接続で、名乗り（Identify）を送ったか（送る前の Identified は受け付けない）。
local identify_sent = false
local next_request = 0
local retry: number? = nil

local connect: () -> ()

local function send(op: number, d: any)
	if socket then
		nyaw.ws.send(socket, nyaw.json.encode({ op = op, d = d }))
	end
end

-- 要求 `kind` を送り、応答で `done` を呼ぶ（成功したか、応答のデータ）。
local function request(kind: string, data: any?, done: ((ok: boolean, data: any) -> ())?, action: boolean?)
	if done and waiting_count >= MAX_WAITING then
		return
	end
	next_request += 1
	local id = tostring(next_request)
	if done then
		waiting[id] = done
		waiting_count += 1
	end
	if action and actions_count < MAX_ACTIONS then
		actions[id] = true
		actions_count += 1
	end
	send(6, { requestType = kind, requestId = id, requestData = data })
end

-- UI 要素に表示可能な名前か（空でなく、長すぎない文字列）。接続先が返した名前は描画前にここで検証する。
local MAX_NAME = 256
-- 表示するシーンと音声入力の数（UI ツリーの要素数上限に収めるため）。
local MAX_ITEMS = 64
-- 問い合わせる入力の数（音声の無い入力も含む。メモリーと問い合わせの数を抑える）。
local MAX_INPUTS = 512
local function name_ok(name: any): boolean
	return type(name) == "string" and name ~= "" and #name <= MAX_NAME
end

-- ユーザー操作を要求する。OBS に拒否された場合はページに表示する。
local function act(kind: string, data: any?)
	-- 拒否表示は次の操作を要求するまで維持する（他の操作の成功で消さない）。
	refused = false
	-- ユーザー操作（録画停止等）は状態リロードの要求数にかかわらず送信し、結果は ID で別に待機する。
	request(kind, data, nil, true)
end

local function refresh_scenes()
	request("GetSceneList", nil, function(ok, data)
		if not ok or type(data) ~= "table" or type(data.scenes) ~= "table" then
			return
		end
		-- OBS の一覧は下のシーンから並ぶので、OBS の画面と同じく上から並べ直す。出せない名前は飛ばす。
		local list: { string } = {}
		for i = #data.scenes, 1, -1 do
			local scene = data.scenes[i]
			if #list < MAX_ITEMS and type(scene) == "table" and name_ok(scene.sceneName) then
				table.insert(list, scene.sceneName)
			end
		end
		scenes = list
		current = if name_ok(data.currentProgramSceneName) then data.currentProgramSceneName else nil
	end)
end

local function refresh_inputs()
	request("GetInputList", nil, function(ok, data)
		if not ok or type(data) ~= "table" or type(data.inputs) ~= "table" then
			return
		end
		local found: { Input } = {}
		inputs = found
		local names: { string } = {}
		for _, input in data.inputs do
			if #names < MAX_INPUTS and type(input) == "table" and name_ok(input.inputName) then
				table.insert(names, input.inputName)
			end
		end
		-- ミュート可能な（音声のある）入力のみ列挙する。1回の呼び出しで送信できる件数に上限があるため、応答を受けてから
		-- 次の入力を問い合わせる。一覧を再取得したら、古い一覧への問い合わせを打ち切る。
		local function ask(i: number)
			local name = names[i]
			-- 並べるのは、消音できた（音声のある）入力を MAX_ITEMS 個まで。
			if not name or inputs ~= found or #found >= MAX_ITEMS then
				return
			end
			request("GetInputMute", { inputName = name }, function(muted_ok, muted)
				if muted_ok and inputs == found and type(muted) == "table" and type(muted.inputMuted) == "boolean" then
					table.insert(found, { name = name, muted = muted.inputMuted })
				end
				ask(i + 1)
			end)
		end
		ask(1)
	end)
end

local function refresh()
	-- 応答の状態（真偽値でなければ nil。そのときは状態を変えない）。
	local active = function(ok: boolean, data: any): boolean?
		if ok and type(data) == "table" and type(data.outputActive) == "boolean" then
			return data.outputActive
		end
		return nil
	end
	request("GetRecordStatus", nil, function(ok, data)
		recording = if active(ok, data) ~= nil then active(ok, data) :: boolean else recording
	end)
	request("GetStreamStatus", nil, function(ok, data)
		streaming = if active(ok, data) ~= nil then active(ok, data) :: boolean else streaming
	end)
	request("GetReplayBufferStatus", nil, function(ok, data)
		-- 失敗（リプレイバッファーを有効にしていない）なら、ボタンを出さない。
		replay = if ok then active(ok, data) else nil
	end)
	refresh_scenes()
	refresh_inputs()
end

local function on_event(kind: string, data: any)
	if type(data) ~= "table" then
		return
	end
	-- 状態は真偽値のときのみ更新する（異なる型なら最後に確認した状態を維持する）。
	local active = data.outputActive
	if type(active) ~= "boolean" then
		active = nil
	end
	if kind == "RecordStateChanged" then
		if active ~= nil then
			recording = active
		end
	elseif kind == "StreamStateChanged" then
		if active ~= nil then
			streaming = active
		end
	elseif kind == "ReplayBufferStateChanged" then
		if active ~= nil then
			replay = active
		end
	elseif kind == "CurrentProgramSceneChanged" then
		current = if name_ok(data.sceneName) then data.sceneName else current
	elseif kind == "SceneListChanged" or kind == "SceneNameChanged" then
		refresh_scenes()
	elseif kind == "InputMuteStateChanged" then
		for _, input in inputs do
			if input.name == data.inputName and type(data.inputMuted) == "boolean" then
				input.muted = data.inputMuted
			end
		end
	elseif kind == "InputCreated" or kind == "InputRemoved" or kind == "InputNameChanged" then
		refresh_inputs()
	end
end

-- obs-websocket の認証の文字列: base64(sha256(base64(sha256(パスワード .. salt)) .. challenge))。
local function authentication(secret_word: string, salt: string, challenge: string): string
	local secret = nyaw.base64.encode(nyaw.hash.sha256(secret_word .. salt))
	return nyaw.base64.encode(nyaw.hash.sha256(secret .. challenge))
end

-- 接続の状態を、つないでいないときのものに戻す（つなぎ直した先の状態を、前の OBS の状態と取り違えないため）。
local function forget_state()
	state = "idle"
	waiting = {}
	waiting_count = 0
	actions = {}
	actions_count = 0
	identify_sent = false
	refused = false
	recording = false
	streaming = false
	replay = nil
	scenes = {}
	current = nil
	inputs = {}
	-- つないでいないときは固定に従う（固定していればバーに残し、押して接続先を入れられるようにする）。
	nyaw.bar.visible(nil)
end

-- obs-websocket のメッセージを1件処理する（`secret_word` は接続時のパスワード）。
local function handle(secret_word: string, message: any)
	local op, d = message.op, message.d
	if op == 0 then
		-- Hello: 認証が要れば、その文字列を添えて名乗る。
		local identify: { [string]: any } = { rpcVersion = 1, eventSubscriptions = EVENTS }
		if d.authentication then
			identify.authentication =
				authentication(secret_word, d.authentication.salt, d.authentication.challenge)
		end
		send(1, identify)
		identify_sent = true
	elseif op == 2 and identify_sent then
		-- Identified: つながった。
		state = "connected"
		problem = nil
		if not auto then
			auto = true
			nyaw.storage.set("auto", "1")
		end
		nyaw.bar.visible(true)
		refresh()
	elseif op == 5 then
		on_event(d.eventType, d.eventData)
	elseif op == 7 then
		-- 応答の形式を検証してから待機中のハンドラーを解除する（不正な形式では解除せず、後続の正しい応答を待つ）。
		local status = d.requestStatus
		if type(status) ~= "table" or type(status.result) ~= "boolean" then
			return
		end
		if actions[d.requestId] then
			actions[d.requestId] = nil
			actions_count -= 1
			if not status.result then
				refused = true
			end
		end
		local done = waiting[d.requestId]
		if done then
			waiting[d.requestId] = nil
			waiting_count -= 1
			done(status.result, d.responseData)
		end
	end
end

-- ソケット `mine` からのメッセージ。切ったり、つなぎ直したりした後の、前のソケットからのメッセージは無視する。
local function on_message(mine: number, secret_word: string, text: string)
	if socket ~= mine then
		return
	end
	local ok, message = pcall(nyaw.json.decode, text)
	if not ok or type(message) ~= "table" or type(message.d) ~= "table" then
		return
	end
	-- 形の違うメッセージ（項目が無い、型が違う）で止まらないよう、読めないものは捨てる。
	pcall(handle, secret_word, message)
end

-- 自分でつなぐ設定なら、少し待ってからつなぎ直す（開けなかったときも、切れたときも）。
local function schedule_retry()
	if auto and not retry then
		retry = nyaw.timer.after(RETRY_SECONDS, function()
			retry = nil
			if not socket then
				connect()
			end
		end)
	end
end

local function on_close(mine: number, reason: string)
	if socket ~= mine then
		return
	end
	socket = nil
	forget_state()
	if reason ~= "" then
		problem = reason
	end
	schedule_retry()
end

connect = function()
	if socket then
		return
	end
	-- 宛先と暗号化とパスワードは、つなぐときのものを使う（つないでいる間に入力欄を変えても混ぜない）。
	local scheme = if secure then "wss" else "ws"
	local secret_word = password
	local mine = 0
	-- IPv6 のアドレスは、URL の中では角括弧で囲む。
	local authority = if string.find(host, ":", 1, true) and string.sub(host, 1, 1) ~= "["
		then `[{host}]`
		else host
	local ok, opened = pcall(nyaw.ws.connect, `{scheme}://{authority}:{port}`, {
		-- 認証の時間の上限は、WebSocket がつながってから数える（つなぐまでの上限は nyaw が持つ）。
		on_open = function()
			nyaw.timer.after(IDENTIFY_SECONDS, function()
				if socket == mine and state == "connecting" then
					-- 先にソケットを外し、閉じる前に届いた Identified を受け付けない。
					problem = "OBS did not finish identifying"
					socket = nil
					forget_state()
					nyaw.ws.close(mine)
					schedule_retry()
				end
			end)
		end,
		on_message = function(text)
			on_message(mine, secret_word, text)
		end,
		on_close = function(reason)
			on_close(mine, reason)
		end,
	})
	if ok then
		mine = opened
		socket = opened
		state = "connecting"
	else
		-- 宛先が読めないなど、開けなかった。自分でつなぐ設定なら、直したころにまた試す。
		problem = tostring(opened)
		schedule_retry()
	end
end

-- 入力欄で編集している接続先（「つなぐ」を押すまで、つなぐときと自分でつなぐときには使わない）。
local draft = { host = host, port = port, password = password, secure = secure }

-- 「つなぐ」: 編集した接続先を確定して残し、それでつなぐ。つないでいる途中（ソケットがある間）は何もしない
-- （確定した接続先と、つないでいる相手を食い違わせないため）。
local function commit()
	if socket then
		return
	end
	host, port, password, secure = draft.host, draft.port, draft.password, draft.secure
	nyaw.storage.set("host", host)
	nyaw.storage.set("port", port)
	nyaw.storage.set("password", if password == "" then nil else password)
	nyaw.storage.set("secure", if secure then "1" else nil)
	connect()
end

-- 切る: 自分でつなぐのをやめ、今のソケットを閉じる（閉じる前に届いたメッセージは、もう受け付けない）。
local function disconnect()
	auto = false
	nyaw.storage.set("auto", nil)
	if retry then
		nyaw.timer.cancel(retry)
		retry = nil
	end
	local closing = socket
	socket = nil
	forget_state()
	if closing then
		nyaw.ws.close(closing)
	end
end

local function settings()
	local failed = if problem
		then string.gsub(nyaw.t("failed"), "{reason}", function()
			return problem :: string
		end)
		else nil
	-- 部品は、出すものだけを足していく（配列に nil を入れない）。型の名前はプラグインから参照できないので any にする。
	local children: any = {
		gap = "md",
		ui.text(nyaw.t("not_connected"), { color = "neutral_text_low" }),
		ui.input({
			id = "host",
			value = draft.host,
			placeholder = nyaw.t("host"),
			on_change = function(v)
				draft.host = v
			end,
		}),
		ui.input({
			id = "port",
			value = draft.port,
			placeholder = nyaw.t("port"),
			on_change = function(v)
				draft.port = v
			end,
		}),
		ui.input({
			id = "password",
			value = draft.password,
			placeholder = nyaw.t("password"),
			secret = true,
			on_change = function(v)
				draft.password = v
			end,
			on_submit = function()
				commit()
			end,
		}),
		ui.row({
			justify = "between",
			ui.text(nyaw.t("secure"), { truncate = true }),
			ui.switch({
				id = "secure",
				on = draft.secure,
				on_change = function(on)
					draft.secure = on
				end,
			}),
		}),
		ui.button({
			id = "connect",
			label = if state == "connecting" then nyaw.t("connecting") else nyaw.t("connect"),
			variant = "primary",
			disabled = state == "connecting",
			on_press = commit,
		}),
	}
	-- この PC の外へ暗号化せずにつなぐなら、平文で流れることを示す。
	-- この PC と分かる名前か、数字のループバックのアドレスだけを、この PC とみなす。
	local target = draft.host
	local loopback = target == "localhost"
		or target == "::1"
		or target == "[::1]"
		or string.match(target, "^127%.%d+%.%d+%.%d+$") ~= nil
	if not draft.secure and not loopback then
		table.insert(children, ui.text(nyaw.t("insecure"), { color = "danger_text" }))
	end
	-- つなぎ直しを続けている間も、やめられるようにする。
	if auto or retry or socket then
		table.insert(
			children,
			ui.button({ id = "disconnect", label = nyaw.t("disconnect"), variant = "ghost", on_press = disconnect })
		)
	end
	if failed then
		table.insert(children, ui.text(failed, { color = "danger_text" }))
	end
	return ui.column(children)
end

local function controls()
	-- 要求する操作は描画時の状態で確定し、ボタン表示と一致させる。
	local record_request = if recording then "StopRecord" else "StartRecord"
	local stream_request = if streaming then "StopStream" else "StartStream"
	local outputs: any = {
		gap = "sm",
		ui.button({
			id = "record",
			icon = "record",
			label = if recording then nyaw.t("stop_recording") else nyaw.t("start_recording"),
			variant = if recording then "danger" else "default",
			-- トグルではなく描画時の表示どおりに要求する（描画後に状態が変わってから押しても逆操作にならない）。
			on_press = function()
				act(record_request)
			end,
		}),
		ui.button({
			id = "stream",
			icon = "broadcast",
			label = if streaming then nyaw.t("stop_streaming") else nyaw.t("start_streaming"),
			variant = if streaming then "danger" else "default",
			on_press = function()
				act(stream_request)
			end,
		}),
	}
	if replay then
		table.insert(
			outputs,
			ui.button({
				id = "replay",
				icon = "video-camera",
				label = nyaw.t("save_replay"),
				on_press = function()
					act("SaveReplayBuffer")
				end,
			})
		)
	end
	local scene_buttons: any = { gap = "xs" }
	for i, name in scenes do
		table.insert(
			scene_buttons,
			ui.button({
				id = `scene-{i}`,
				label = name,
				variant = if name == current then "primary" else "default",
				on_press = function()
					act("SetCurrentProgramScene", { sceneName = name })
				end,
			})
		)
	end
	local audio: any = { gap = "xs" }
	for i, input in inputs do
		table.insert(
			audio,
			ui.row({
				justify = "between",
				ui.text(input.name, { truncate = true }),
				ui.switch({
					id = `mute-{i}`,
					on = not input.muted,
					-- 反転ではなく選択した状態を要求する（その間に他所でミュート状態が変わっても逆操作にならない）。
					on_change = function(on)
						act("SetInputMute", { inputName = input.name, inputMuted = not on })
					end,
				}),
			})
		)
	end
	local column: any = {
		gap = "lg",
		ui.row(outputs),
		ui.text(nyaw.t("scenes"), { weight = "bold" }),
		ui.column(scene_buttons),
		ui.text(nyaw.t("audio"), { weight = "bold" }),
		ui.column(audio),
		ui.button({ id = "disconnect", label = nyaw.t("disconnect"), variant = "ghost", on_press = disconnect }),
	}
	if refused then
		table.insert(column, 2, ui.text(nyaw.t("refused"), { color = "danger_text" }))
	end
	return ui.column(column)
end

nyaw.page({
	title = nyaw.t("title"),
	icon = "video-camera",
	render = function()
		return if state == "connected" then controls() else settings()
	end,
})

if auto then
	connect()
end
