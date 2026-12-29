--!strict
-- SPDX-License-Identifier: MPL-2.0
-- nyaw に同梱する腕時計の文字盤。寸法は直径400px の文字盤での値で、色と AOD の規則は crates/screens/wrist/AGENT.md の
-- 「デザインのルール」に従う。文字盤は1つ1関数で、移り変わりの動きも関数ごとに決める。
local ui = nyaw.ui

-- 文字盤の直径。
local BASE = 400
local TAU = 2 * math.pi

type Shapes = LayersProps
type Points = { number }

-- 移り変わり `t.awake` のうち `from`〜`to` の区間の進み具合（0〜1）。要素ごとに区間をずらして、順に現れるようにする。
local function phase(t: FaceTime, from: number, to: number): number
	return math.clamp((t.awake - from) / (to - from), 0, 1)
end

local function lerp(from: number, to: number, t: number): number
	return from + (to - from) * t
end

local function spoke(turn: number, from: number, to: number, width: number, color: FaceColor?, opacity: number?): Element
	return ui.hand({ turn = turn, from = from, to = to, width = width, color = color, opacity = opacity })
end

local function rounded_spoke(turn: number, from: number, to: number, width: number, color: FaceColor?, opacity: number?): Element
	return ui.hand({ turn = turn, from = from, to = to, width = width, rounded = true, color = color, opacity = opacity })
end

-- 等幅フォントの `text`（ASCII）の幅（半径に対する割合）。0xProto の字幅は、どの文字もフォントサイズの 0.62 倍。
local function mono_width(text: string, size: number): number
	return #text * 0.62 * size / (BASE / 2)
end

-- 等幅フォントの `text` を、左端 `x`・中央の高さ `y` に置く。
local function mono(x: number, y: number, size: number, text: string, color: FaceColor?, opacity: number?): Element
	local middle = x + mono_width(text, size) / 2
	return ui.label(text, { font = "mono", size = size, x = middle, y = y, color = color, opacity = opacity })
end

-- 時刻の数字（時は設定に合わせて12時間か24時間）。
local function hh_mm(t: FaceTime): string
	return string.format("%02d:%02d", t.clock_hour, t.minute)
end

-- 両端の丸い目盛り。丸みを含めて、中心からの距離 `from`〜`to` に収める。
local function tick(turn: number, from: number, to: number, width: number, color: FaceColor?, opacity: number?): Element
	local cap = width / BASE
	-- 太さより短い目盛りは、丸い点にする。
	to -= cap
	return rounded_spoke(turn, math.min(from + cap, to - 0.001), to, width, color, opacity)
end

-- クロノメーター: 1秒刻みの端の丸い目盛りと、根元だけ細い針。目盛りは偶数の秒が長く、1〜12時の位置がさらに長い。
-- AOD は時針と分針、12・3・6・9時の目盛りだけ。通常の表示へ移るときは、目盛りが12時から時計回りに順に伸び、秒針が
-- 中心から伸びる。
local function chronometer(t: FaceTime): Element
	-- 目盛りの外側の端。
	local RIM = 0.96
	local shapes: Shapes = {}
	for i = 0, 59 do
		local length, width = 0.045, 3
		if i % 5 == 0 then
			length, width = 0.155, 7
		elseif i % 2 == 0 then
			length = 0.085
		end
		local asleep = if i % 15 == 0 then 0.06 else 0
		length = lerp(asleep, length, phase(t, i / 100, i / 100 + 0.4))
		if length > 0 then
			table.insert(shapes, tick(i / 60, RIM - length, RIM, width))
		end
	end
	-- 根元の細い軸と、その先の両端の丸い太い棒。
	for _, hand in { { turn = t.turns.hour, length = 0.5 }, { turn = t.turns.minute, length = 0.73 } } do
		table.insert(shapes, spoke(hand.turn, 0, 0.2, 6))
		table.insert(shapes, rounded_spoke(hand.turn, 0.21, hand.length, 18))
	end
	table.insert(shapes, ui.dot({ radius = 8 }))
	local sweep = phase(t, 0.4, 1)
	if sweep > 0 then
		table.insert(shapes, spoke(t.turns.second, -0.2 * sweep, 0.94 * sweep, 4, "accent_solid"))
		table.insert(shapes, ui.dot({ radius = 10 * sweep, color = "accent_solid" }))
		table.insert(shapes, ui.dot({ radius = 3.5 * sweep, color = "#000000" }))
	end
	return ui.layers(shapes)
end

-- 両端の丸い、同じ太さの線だけの時針と分針（オービットとレーダーで共通）。
local function plain_hands(shapes: Shapes, t: FaceTime)
	table.insert(shapes, rounded_spoke(t.turns.hour, 0, 0.44, 13))
	table.insert(shapes, rounded_spoke(t.turns.minute, 0, 0.7, 13))
end

-- オービット: 秒針の代わりに、秒の数字が縁に沿って曲がって回る。反対側には短い日付が並んで回る。
-- AOD は時針と分針だけ。通常の表示へ移るときは、秒と日付が中心から外へ飛び出す。
local function orbit(t: FaceTime): Element
	local out = t.awake
	-- 秒と日付の中心までの距離。
	local reach = lerp(0.3, 0.82, out)
	-- 秒は頭を外へ、日付は頭を中心へ向ける。2つは1本の棒の両端のように、同じ向きで回る。
	local shapes: Shapes = {
		ui.label(string.format("%02d", t.second), {
			size = 44,
			turn = t.turns.second,
			reach = reach,
			bend = "over",
			color = "accent_solid",
			opacity = out,
		}),
		ui.label(t.date_short, { size = 28, turn = t.turns.second + 0.5, reach = reach, bend = "under", opacity = out }),
	}
	plain_hands(shapes, t)
	return ui.layers(shapes)
end

-- 2024の12・3・6・9のドットの数字。
local NUMBERS_2024 = {
	{
		"  #  #####",
		" ##      #",
		"# #  #####",
		"  #  #",
		"  #  #####",
	},
	{ "#####", "    #", "#####", "    #", "#####" },
	{ "#####", "#", "#####", "#   #", "#####" },
	{ "#####", "#   #", "#####", "    #", "#####" },
}
-- 12時から時計回りに4つの面の色。
local QUARTERS_2024 = { "#373737", "#2d2d2d", "#242424", "#1a1a1a" }

-- 2024: 十字の線で切った、明るさの違う4つの面。12・3・6・9はドットの数字で、秒は縁を回る円で示す。
-- AOD は時針と分針だけ。AOD へ移るときは、先に背景が黒く沈み、遅れて目盛り、最後に秒の円が消える（戻るときは逆の順）。
local function y2024(t: FaceTime): Element
	-- 目盛りと秒の丸の中心までの距離。
	local TRACK = 0.89
	local ground, marks, dot = phase(t, 0.4, 1), phase(t, 0.15, 0.6), phase(t, 0, 0.25)
	local shapes: Shapes = {}
	if ground > 0 then
		for i, color in QUARTERS_2024 do
			local from = (i - 1) / 4
			table.insert(shapes, ui.sector({ from = from, to = from + 0.25, color = color, opacity = ground }))
		end
		for _, turn in { 0, 0.25 } do
			table.insert(shapes, spoke(turn, -1, 1, 2.5, "#505050", ground))
		end
	end
	if marks > 0 then
		for i = 0, 59 do
			-- 偶数の時だけ、太く丸い目盛りにする。
			local half, width = 0.02, 3.5
			if i % 10 == 0 then
				half, width = 0.058, 11
			end
			table.insert(shapes, tick(i / 60, TRACK - half, TRACK + half, width, "#bdbdbd", marks))
		end
	end
	if ground > 0 then
		for i, rows in NUMBERS_2024 do
			table.insert(shapes, ui.pixels({ turn = (i - 1) / 4, reach = 0.66, rows = rows, size = 5, color = "#8f8f8f", opacity = ground }))
		end
	end
	-- 時針は、少し暗い白。
	table.insert(shapes, rounded_spoke(t.turns.hour, 0, 0.49, 23, "#a0a0a0"))
	table.insert(shapes, rounded_spoke(t.turns.minute, 0, 0.73, 23))
	if dot > 0 then
		table.insert(shapes, ui.dot({ turn = t.turns.second, reach = TRACK, radius = 11.5, opacity = dot }))
	end
	return ui.layers(shapes)
end

-- レーダー: 秒針がアクセントカラーの光の尾を引いて回る。背景は同心円と方位の線。
-- AOD は時針と分針だけ。通常の表示へ移るときは、同心円が中心から波のように広がったあと、秒針が手前から今の位置まで
-- 回り込み、その後ろに尾が開く。戻るときは、秒針がさらに先へ進み、尾が秒針へ閉じながら消える。秒針と尾は1つの光の帯
-- なので、長さと濃さは常にそろえる。
local function radar(t: FaceTime): Element
	-- 尾の長さ（周の割合）と、重ねる扇形の数。重なるほど濃くなり、秒針の側が明るくなる。
	local TRAIL, LAYERS = 0.3, 40
	-- 現れるときと消えるときに、秒針が進む量（周の割合）。
	local SWING = 0.25
	local RINGS = { 0.24, 0.48, 0.72, 0.96 }
	local GRID = 0.22
	local ping, sweep = phase(t, 0, 0.55), phase(t, 0.35, 1)
	local ahead = if t.leaving then SWING else -SWING
	local beam = t.turns.second + ahead * (1 - sweep)
	local light = math.min(sweep * 2, 1)
	local shapes: Shapes = {}
	if ping > 0 then
		for i = 0, 11 do
			local from = if i % 3 == 0 then 0 else RINGS[3]
			local to = RINGS[4] * ping
			if from < to then
				table.insert(shapes, spoke(i / 12, from, to, 2, nil, GRID))
			end
		end
		for _, ring in RINGS do
			table.insert(shapes, ui.arc({ reach = ring * ping, width = 2, opacity = GRID }))
		end
	end
	if sweep > 0 then
		-- 明るさは枚数で変える（1枚の色を薄くすると、丸めの誤差が重なって色味が変わる）。
		local layers = math.ceil(LAYERS * light)
		for i = 1, layers do
			local from = beam - TRAIL * sweep * i / layers
			table.insert(shapes, ui.sector({ from = from, to = beam, reach = RINGS[4], color = "accent_solid", opacity = 0.028 }))
		end
		table.insert(shapes, spoke(beam, 0, RINGS[4], 5, "accent_solid", light))
	end
	plain_hands(shapes, t)
	if sweep > 0 then
		table.insert(shapes, ui.dot({ radius = 11, color = "accent_solid", opacity = light }))
	end
	return ui.layers(shapes)
end

-- 4時は、時計の慣習に合わせて IV ではなく IIII と書く。
local NUMERALS = { "XII", "I", "II", "III", "IIII", "V", "VI", "VII", "VIII", "IX", "X", "XI" }

-- 位置 (x, y) から方向 `turn` に伸びる、左右対称の細長い形。`along` は位置からの距離と、そこでの幅の半分の並びで、
-- どちらも `scale` 倍する。
local function blade(x: number, y: number, turn: number, along: { { number } }, scale: number): Points
	local sin, cos = math.sin(turn * TAU), math.cos(turn * TAU)
	local points: Points = {}
	local function place(reach: number, side: number)
		reach *= scale
		side *= scale
		table.insert(points, x + reach * sin + side * cos)
		table.insert(points, y - reach * cos + side * sin)
	end
	for _, p in along do
		place(p[1], -p[2])
	end
	for i = #along, 1, -1 do
		place(along[i][1], along[i][2])
	end
	return points
end

-- 円の輪郭。`blade` と同じ時計回りで、`hole` なら逆に回って穴になる。
local function circle(x: number, y: number, radius: number, hole: boolean): Points
	local step = (if hole then -TAU else TAU) / 64
	local points: Points = {}
	for i = 0, 63 do
		table.insert(points, x + radius * math.cos(i * step))
		table.insert(points, y + radius * math.sin(i * step))
	end
	return points
end

-- 位置 (x, y) を中心とする半径 `radius` のリング。太さ `width` は内側へ取る。
local function ring(x: number, y: number, radius: number, width: number): { Points }
	return { circle(x, y, radius, false), circle(x, y, radius - width, true) }
end

-- 時針: 途中に円形のリングが付き、その先は先端まで細くなる。
local function antique_hour(turn: number): Element
	-- リングの中心までの距離、外側の半径、太さ。
	local AT, RADIUS, WIDTH = 0.31, 0.05, 0.018
	local contours = ring(AT * math.sin(turn * TAU), -AT * math.cos(turn * TAU), RADIUS, WIDTH)
	-- 軸と先は、リングの太さの中で終える（穴にはみ出さない）。
	local rim = RADIUS - WIDTH / 2
	table.insert(contours, blade(0, 0, turn, { { 0, 0.011 }, { AT - rim, 0.008 } }, 1))
	table.insert(contours, blade(0, 0, turn, { { AT + rim, 0.012 }, { 0.55, 0.001 } }, 1))
	return ui.path({ contours = contours })
end

-- 分針: 途中が縦長のひし形にふくらんで中が抜け、その先は先端まで長く細くなる。
local function antique_minute(turn: number): Element
	-- ひし形の中心までの距離と、縦横の半分。
	local AT, HALF, SWELL = 0.458, 0.083, 0.032
	local outline = {
		{ 0, 0.011 },
		{ AT - HALF, 0.007 },
		{ AT, SWELL },
		{ AT + HALF, 0.009 },
		{ 0.88, 0.001 },
	}
	local reach, inner = HALF * 0.62, SWELL * 0.56
	-- 左右の符号を逆にして、逆に回る輪郭（穴）にする。
	local hole = { { AT - reach, 0 }, { AT, -inner }, { AT + reach, 0 } }
	return ui.path({ contours = { blade(0, 0, turn, outline, 1), blade(0, 0, turn, hole, 1) } })
end

-- アンティーク: 古い懐中時計のような、細いローマ数字と細い針の静かな文字盤。縁に分の線路（2本の細いリングと、その間の
-- 目盛り）、内側にローマ数字、6時側に小さな秒針を置く。
-- AOD は時針と分針だけ。通常の表示へ移るときは、何も動かさず、数字、線路、秒針の順に静かに浮かび上がる。
local function antique(t: FaceTime): Element
	-- 分の線路の、内側と外側のリングの距離。
	local INNER, OUTER = 0.91, 0.955
	-- 小さな秒の文字盤の、中心までの距離と、半径。
	local Y, RADIUS = 0.36, 0.2
	local letters, rails, seconds = phase(t, 0, 0.6), phase(t, 0.2, 0.8), phase(t, 0.4, 1)
	local shapes: Shapes = {}
	for i, numeral in NUMERALS do
		local turn = (i - 1) / 12
		-- 数字の足を中心に向ける。
		table.insert(shapes, ui.label(numeral, { font = "serif", size = 35, turn = turn, reach = 0.76, spin = turn, opacity = 0.85 * letters }))
	end
	if rails > 0 then
		local faint = 0.6 * rails
		table.insert(shapes, ui.arc({ reach = INNER, width = 1.2, opacity = faint }))
		table.insert(shapes, ui.arc({ reach = OUTER, width = 1.2, opacity = faint }))
		for i = 0, 59 do
			table.insert(shapes, spoke(i / 60, INNER, OUTER, if i % 5 == 0 then 4 else 1.2, nil, faint))
		end
	end
	if seconds > 0 then
		local faint = 0.45 * seconds
		table.insert(shapes, ui.path({ contours = ring(0, Y, RADIUS, 1.2 / (BASE / 2)), opacity = faint }))
		for i = 0, 11 do
			local inner = if i % 3 == 0 then 0.76 else 0.88
			table.insert(shapes, ui.path({ contours = { blade(0, Y, i / 12, { { inner, 0.02 }, { 1, 0.02 } }, RADIUS) }, opacity = faint }))
		end
		table.insert(shapes, ui.path({
			contours = {
				blade(0, Y, t.turns.second, { { 0, 0.045 }, { 0.86, 0.02 } }, RADIUS),
				circle(0, Y, 0.014, false),
			},
			color = "accent_solid",
			opacity = seconds,
		}))
	end
	table.insert(shapes, antique_hour(t.turns.hour))
	table.insert(shapes, antique_minute(t.turns.minute))
	table.insert(shapes, ui.dot({ radius = 6 }))
	return ui.layers(shapes)
end

-- ズーム: 文字盤の縁ぎりぎりまで大きくした、2x2の太い数字。上段が時、下段が分（アクセントカラー）。
-- AOD は小さく、分も白い。通常の表示へ移るときは、数字が縁に届くまで拡大し、分がアクセントカラーに染まる。
local function zoom(t: FaceTime): Element
	-- 数字の高さ（AOD, 通常の表示）。通常の表示は、どの時刻でも縁で切れない最大の大きさ。
	local height = lerp(0.5, 0.7, t.awake)
	-- 「0」の幅と、隣り合う数字の隙間（どちらも数字の高さに対する割合）。
	local WIDTH, GAP = 670 / 720, 0.06
	local gap = height * GAP / 2
	local x, y = gap + WIDTH * height / 2, gap + height / 2
	local shapes: Shapes = {}
	local digits = {
		{ t.clock_hour // 10, -x, -y },
		{ t.clock_hour % 10, x, -y },
		{ t.minute // 10, -x, y },
		{ t.minute % 10, x, y },
	}
	for i, d in digits do
		local color: FaceColor = if i <= 2 then "neutral_text" else { from = "neutral_text", to = "accent_solid", at = t.awake }
		table.insert(shapes, ui.digit({ digit = d[1], x = d[2], y = d[3], height = height, color = color }))
	end
	return ui.layers(shapes)
end

local WEEKDAYS = { "Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat" }
local MONTHS = { "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec" }

-- エッジ: 余白を広く取り、左下に時刻と日付、右上に秒だけを、細い文字で置いた静かな文字盤。時刻の下に、左端をそろえて
-- 日付（英語の月と曜日）を、少し暗い白で置く。秒がアクセントカラー。文字の大きさはすべて同じ。
-- AOD は時刻だけ。通常の表示へ移るときは、日付が時刻の下から、秒が右上の外側から、わずかに動きながら浮かび上がる。
local function edge(t: FaceTime): Element
	-- 時刻と日付の左端。
	local LEFT = -0.56
	local shown = t.awake
	local function put(x: number, y: number, text: string, color: FaceColor?, opacity: number?): Element
		return ui.label(text, { size = 32, x = x, y = y, anchor = "start", color = color, opacity = opacity })
	end
	local shapes: Shapes = { put(LEFT, 0.31, hh_mm(t)) }
	if shown > 0 then
		local date = `{WEEKDAYS[t.weekday]} {MONTHS[t.month]} {t.day}`
		table.insert(shapes, put(LEFT, lerp(0.44, 0.5, shown), date, nil, 0.7 * shown))
		table.insert(shapes, put(0.4, lerp(-0.6, -0.5, shown), string.format("%02d", t.second), "accent_solid", shown))
	end
	return ui.layers(shapes)
end

-- 上端から下端まで、左端 `from` から右端 `to` までの面。文字盤の縁からはみ出す分は、縁に沿って切る。
local function slab(top: number, bottom: number, from: number, to: number): Points
	-- 縁の丸みが折れて見えない細かさ（実物の大きさで、1段がおよそ 4px）。
	local steps = math.max(math.ceil((bottom - top) * BASE / 8), 1)
	local points: Points = {}
	local function put(i: number, x: number)
		local y = lerp(top, bottom, i / steps)
		local rim = math.sqrt(math.max(1 - y * y, 0))
		table.insert(points, math.clamp(x, -rim, rim))
		table.insert(points, y)
	end
	for i = 0, steps do
		put(i, from)
	end
	for i = steps, 0, -1 do
		put(i, to)
	end
	return points
end

-- テープ: 警告テープのような面と、機器の刻印のような文字で組んだデジタル文字盤。時刻を中央に1行で置かず、時を左上、分を
-- 右下にずらして置く。その間を、日付と秒を刷ったアクセントカラーのテープが縁から縁まで横切る。小さく添える文字も、時差と
-- 週番号という本物の情報だけにする。
-- AOD は時と分だけで、間を詰めて置く。通常の表示へ移るときは、テープが左から走り込み、時と分を上下へ押し広げる。
local function tape(t: FaceTime): Element
	-- テープの幅の半分。
	local TAPE = 0.115
	-- 時と分を左右へずらす量。
	local STAGGER = 0.17
	-- 時差と週番号の、中心から文字の端までの距離。
	local BESIDE = 0.5
	local run, words = phase(t, 0, 0.7), phase(t, 0.6, 1)
	local apart = lerp(0.28, 0.41, phase(t, 0, 0.5))
	-- 刻印のフォントの文字。
	local function engrave(x: number, y: number, size: number, text: string, color: FaceColor?, opacity: number?): Element
		return ui.label(text, { font = "engraved", size = size, x = x, y = y, color = color, opacity = opacity })
	end
	local shapes: Shapes = {}
	if run > 0 then
		local tip = lerp(-1, 1, run)
		table.insert(shapes, ui.path({ contours = { slab(-TAPE, TAPE, -1, tip) }, color = "accent_solid" }))
		-- 日付と秒の間の、斜めの縞。
		for i = 0, 3 do
			local from, half = 0.25 + i * 0.075, TAPE * 0.62
			if from + 0.12 < tip then
				local stripe = { from + 0.08, -half, from + 0.12, -half, from + 0.04, half, from, half }
				table.insert(shapes, ui.path({ contours = { stripe }, color = "#000000" }))
			end
		end
	end
	table.insert(shapes, engrave(-STAGGER, -apart, 120, string.format("%02d", t.clock_hour)))
	table.insert(shapes, engrave(STAGGER, apart, 120, string.format("%02d", t.minute)))
	if words > 0 then
		local small = 0.75 * words
		local week = string.format("W%02d", t.week)
		table.insert(shapes, engrave(-0.36, 0, 26, string.upper(t.date), "on_accent", words))
		table.insert(shapes, engrave(0.79, 0, 30, string.format("%02d", t.second), "on_accent", words))
		table.insert(shapes, mono(BESIDE, -0.21, 19, t.utc_offset, nil, small))
		table.insert(shapes, mono(-BESIDE - mono_width(week, 19), 0.21, 19, week, nil, small))
	end
	return ui.layers(shapes)
end

type Rgb = number
type Sky = { hour: number, colors: { Rgb }, stars: number }

-- 1日の空の色（上端・中央・下端の `0xRRGGBB`）と星の明るさ。間は直線でつなぐ。白い文字が読めるよう、文字の載る上端から
-- 秒の下端までは明るくしすぎない。
local DAY: { Sky } = {
	{ hour = 0, colors = { 0x02040e, 0x080e28, 0x141d42 }, stars = 1 },
	{ hour = 4, colors = { 0x03061a, 0x0c1434, 0x1f2a58 }, stars = 1 },
	{ hour = 5.2, colors = { 0x101a42, 0x4a3c74, 0xc8705c }, stars = 0.35 },
	{ hour = 6.3, colors = { 0x2b4d8c, 0x9a6484, 0xe49d5b }, stars = 0 },
	{ hour = 8, colors = { 0x1c62b4, 0x3a86cc, 0x83a8bc }, stars = 0 },
	{ hour = 12, colors = { 0x0c4fae, 0x2478cc, 0x79b3d9 }, stars = 0 },
	{ hour = 15.5, colors = { 0x1656a8, 0x3a7dc0, 0x98adb5 }, stars = 0 },
	{ hour = 17, colors = { 0x274a90, 0x94627a, 0xf09e4b }, stars = 0 },
	{ hour = 18, colors = { 0x1c2560, 0x833f6c, 0xf26a44 }, stars = 0.05 },
	{ hour = 19, colors = { 0x0b1238, 0x32265c, 0x8c4468 }, stars = 0.5 },
	{ hour = 20.5, colors = { 0x04071c, 0x0e1638, 0x242c5c }, stars = 1 },
	{ hour = 24, colors = { 0x02040e, 0x080e28, 0x141d42 }, stars = 1 },
}

-- 2色を `t`（0〜1）で混ぜる。
local function mix(a: Rgb, b: Rgb, t: number): Rgb
	local color = 0
	for _, shift in { 16, 8, 0 } do
		local from = bit32.band(bit32.rshift(a, shift), 0xff)
		local to = bit32.band(bit32.rshift(b, shift), 0xff)
		color = color * 256 + math.round(lerp(from, to, t))
	end
	return color
end

-- `hour` 時（小数）の空の色と、星の明るさ。
local function sky_at(hour: number): ({ Rgb }, number)
	local next = 2
	while next < #DAY and DAY[next].hour <= hour do
		next += 1
	end
	local a, b = DAY[next - 1], DAY[next]
	local t = (hour - a.hour) / (b.hour - a.hour)
	local colors = {}
	for i = 1, 3 do
		colors[i] = mix(a.colors[i], b.colors[i], t)
	end
	return colors, lerp(a.stars, b.stars, t)
end

-- スカイ: 背景が、時刻に合わせた空の色のグラデーションになる。日付と時刻を中央より少し上に重ね（時刻の幅は文字盤の幅の
-- 半分）、秒を日付と上下対称の位置に置く。夜は星が出る。
-- AOD は黒地の中央に時刻だけ。通常の表示へ移るときは、夜が明けるように空の色が下から上へ差し、時刻が上がって日付と秒が
-- 現れる。
local function sky(t: FaceTime): Element
	local STARS = 70
	local colors, stars = sky_at(t.hour + t.minute / 60)
	local dawn = { phase(t, 0.4, 1), phase(t, 0.2, 0.8), phase(t, 0, 0.6) }
	local function lit(i: number): string
		return string.format("#%06x", mix(0, colors[i], dawn[i]))
	end
	stars *= dawn[1]
	local shapes: Shapes = {}
	if dawn[3] > 0 then
		table.insert(shapes, ui.backdrop({ top = lit(1), middle = lit(2), bottom = lit(3) }))
	end
	if stars > 0 then
		for i = 0, STARS - 1 do
			-- 偏りなく散らばる、決まった位置（黄金比と、それに似た比の端数）。下ほど空が明るいので、星は薄くする。
			local function part(ratio: number): number
				return i * ratio % 1
			end
			local turn, reach = part(0.618034), math.sqrt(part(0.754878)) * 0.96
			local height = 0.5 + reach * math.cos(turn * TAU) / 2
			local bright = stars * lerp(0.35, 1, part(0.56984)) * math.sqrt(height)
			table.insert(shapes, ui.dot({ turn = turn, reach = reach, radius = lerp(0.7, 1.9, part(0.324718)), opacity = bright }))
		end
	end
	local shown = phase(t, 0.4, 1)
	local time = string.format("%d:%02d", t.clock_hour, t.minute)
	table.insert(shapes, ui.label(time, { size = 74, weight = "bold", reach = lerp(0, 0.2, phase(t, 0, 0.8)) }))
	table.insert(shapes, ui.label(t.date, { size = 22, weight = "medium", reach = 0.45, opacity = shown }))
	table.insert(shapes, ui.label(string.format("%02d", t.second), { size = 22, weight = "medium", turn = 0.5, reach = 0.45, opacity = shown }))
	return ui.layers(shapes)
end

-- ターミナル: Linux のシェルで `date` を実行した画面に、日付と時刻が出る。日付と時刻を順に表示し、最後の行に、次の入力を
-- 待つカーソルが1秒ごとに点滅する。プロンプトのユーザー名とホスト名がアクセントカラー。
-- AOD は時と分だけ。通常の表示へ移るときは、時刻が左へ寄りながら、ほかの行と秒が上から順に1文字ずつ打ち出される。
local function terminal(t: FaceTime): Element
	-- プロンプトの、ユーザー名とホスト名、続く部分。
	local USER, PATH = "nyaw@wrist", ":~$ "
	-- 時刻と、それ以外の行の文字の大きさ。
	local TIME, LINE = 60, 21
	-- 最後の行の高さ。
	local LAST = 0.38
	local slide = phase(t, 0, 0.7)
	local left = -mono_width("00:00:00", TIME) / 2
	local clock = hh_mm(t)
	local x = lerp(-mono_width(clock, TIME) / 2, left, slide)
	local y = lerp(0, 0.13, slide)
	local shapes: Shapes = {}
	local function line(x: number, y: number, size: number, text: string, color: FaceColor?)
		if text ~= "" then
			table.insert(shapes, mono(x, y, size, text, color))
		end
	end
	-- `text` の先頭から `at`（0〜1）の割合の文字。
	local function typed(text: string, at: number): string
		return string.sub(text, 1, math.round(#text * at))
	end
	local function prompt(y: number, command: string, at: number)
		local text = typed(USER .. PATH .. command, at)
		line(left, y, LINE, string.sub(text, 1, #USER), "accent_solid")
		line(left + mono_width(USER, LINE), y, LINE, string.sub(text, #USER + 1))
	end
	prompt(-0.45, "date +%F", phase(t, 0, 0.4))
	prompt(-0.1, if t.period then "date +%X" else "date +%T", phase(t, 0.4, 0.8))
	prompt(LAST, "", phase(t, 0.7, 1))
	line(left, -0.29, LINE, typed(string.format("%04d-%02d-%02d", t.year, t.month, t.day), phase(t, 0.3, 0.6)))
	line(x, y, TIME, clock)
	line(x + mono_width(clock, TIME), y, TIME, typed(string.format(":%02d", t.second), phase(t, 0.7, 1)))
	if t.awake >= 1 and t.second % 2 == 0 then
		local from = left + mono_width(USER, LINE) + mono_width(PATH, LINE)
		local to, half = from + mono_width(" ", LINE), 0.6 * LINE / (BASE / 2)
		local cursor = { from, LAST - half, to, LAST - half, to, LAST + half, from, LAST + half }
		table.insert(shapes, ui.path({ contours = { cursor } }))
	end
	return ui.layers(shapes)
end

-- 選ぶ画面に並ぶ順。`id` は設定ファイルの値になり、表示名の文言のキーも兼ねる。
local FACES: { { id: string, kind: "analog" | "digital", render: (t: FaceTime) -> Element } } = {
	{ id = "chronometer", kind = "analog", render = chronometer },
	{ id = "orbit", kind = "analog", render = orbit },
	{ id = "2024", kind = "analog", render = y2024 },
	{ id = "radar", kind = "analog", render = radar },
	{ id = "antique", kind = "analog", render = antique },
	{ id = "zoom", kind = "digital", render = zoom },
	{ id = "edge", kind = "digital", render = edge },
	{ id = "tape", kind = "digital", render = tape },
	{ id = "sky", kind = "digital", render = sky },
	{ id = "terminal", kind = "digital", render = terminal },
}
for _, face in FACES do
	nyaw.watch.face({ id = face.id, name_key = face.id, kind = face.kind, render = face.render })
end
