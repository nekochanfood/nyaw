--!strict
--!optimize 2
-- SPDX-License-Identifier: MPL-2.0
-- 画像の中の QR コードを読む（`nyaw.worker` で、別のスレッドで動かす）。通常のもののほか、角丸やドットのもの、白黒を反転した
-- もの、斜めから写したものも読めるよう、位置検出パターン（3つの目玉）の中心を手がかりにする。
-- 流れ: 灰色 → 場所ごとの二値化 → 位置検出パターンの中心 → 3点の組 → 位置合わせパターンで射影変換 → 格子の読み取り →
-- 誤り訂正 → 文字。

-- 版ごとの { 全コード語数, 位置合わせパターンの座標, { ブロック長, データ長, 短いブロックの数 } × 4（書式の2ビットの順: M, L, H, Q） }
local VERSIONS: { { bytes: number, align: { number }, ecc: { { number } } } } = {
	{ bytes = 26, align = {  }, ecc = { { 26, 16, 1 }, { 26, 19, 1 }, { 26, 9, 1 }, { 26, 13, 1 } } },
	{ bytes = 44, align = { 6, 18 }, ecc = { { 44, 28, 1 }, { 44, 34, 1 }, { 44, 16, 1 }, { 44, 22, 1 } } },
	{ bytes = 70, align = { 6, 22 }, ecc = { { 70, 44, 1 }, { 70, 55, 1 }, { 35, 13, 2 }, { 35, 17, 2 } } },
	{ bytes = 100, align = { 6, 26 }, ecc = { { 50, 32, 2 }, { 100, 80, 1 }, { 25, 9, 4 }, { 50, 24, 2 } } },
	{ bytes = 134, align = { 6, 30 }, ecc = { { 67, 43, 2 }, { 134, 108, 1 }, { 33, 11, 2 }, { 33, 15, 2 } } },
	{ bytes = 172, align = { 6, 34 }, ecc = { { 43, 27, 4 }, { 86, 68, 2 }, { 43, 15, 4 }, { 43, 19, 4 } } },
	{ bytes = 196, align = { 6, 22, 38 }, ecc = { { 49, 31, 4 }, { 98, 78, 2 }, { 39, 13, 4 }, { 32, 14, 2 } } },
	{ bytes = 242, align = { 6, 24, 42 }, ecc = { { 60, 38, 2 }, { 121, 97, 2 }, { 40, 14, 4 }, { 40, 18, 4 } } },
	{ bytes = 292, align = { 6, 26, 46 }, ecc = { { 58, 36, 3 }, { 146, 116, 2 }, { 36, 12, 4 }, { 36, 16, 4 } } },
	{ bytes = 346, align = { 6, 28, 50 }, ecc = { { 69, 43, 4 }, { 86, 68, 2 }, { 43, 15, 6 }, { 43, 19, 6 } } },
	{ bytes = 404, align = { 6, 30, 54 }, ecc = { { 80, 50, 1 }, { 101, 81, 4 }, { 36, 12, 3 }, { 50, 22, 4 } } },
	{ bytes = 466, align = { 6, 32, 58 }, ecc = { { 58, 36, 6 }, { 116, 92, 2 }, { 42, 14, 7 }, { 46, 20, 4 } } },
	{ bytes = 532, align = { 6, 34, 62 }, ecc = { { 59, 37, 8 }, { 133, 107, 4 }, { 33, 11, 12 }, { 44, 20, 8 } } },
	{ bytes = 581, align = { 6, 26, 46, 66 }, ecc = { { 64, 40, 4 }, { 145, 115, 3 }, { 36, 12, 11 }, { 36, 16, 11 } } },
	{ bytes = 655, align = { 6, 26, 48, 70 }, ecc = { { 65, 41, 5 }, { 109, 87, 5 }, { 36, 12, 11 }, { 54, 24, 5 } } },
	{ bytes = 733, align = { 6, 26, 50, 74 }, ecc = { { 73, 45, 7 }, { 122, 98, 5 }, { 45, 15, 3 }, { 43, 19, 15 } } },
	{ bytes = 815, align = { 6, 30, 54, 78 }, ecc = { { 74, 46, 10 }, { 135, 107, 1 }, { 42, 14, 2 }, { 50, 22, 1 } } },
	{ bytes = 901, align = { 6, 30, 56, 82 }, ecc = { { 69, 43, 9 }, { 150, 120, 5 }, { 42, 14, 2 }, { 50, 22, 17 } } },
	{ bytes = 991, align = { 6, 30, 58, 86 }, ecc = { { 70, 44, 3 }, { 141, 113, 3 }, { 39, 13, 9 }, { 47, 21, 17 } } },
	{ bytes = 1085, align = { 6, 34, 62, 90 }, ecc = { { 67, 41, 3 }, { 135, 107, 3 }, { 43, 15, 15 }, { 54, 24, 15 } } },
	{ bytes = 1156, align = { 6, 28, 50, 72, 92 }, ecc = { { 68, 42, 17 }, { 144, 116, 4 }, { 46, 16, 19 }, { 50, 22, 17 } } },
	{ bytes = 1258, align = { 6, 26, 50, 74, 98 }, ecc = { { 74, 46, 17 }, { 139, 111, 2 }, { 37, 13, 34 }, { 54, 24, 7 } } },
	{ bytes = 1364, align = { 6, 30, 54, 78, 102 }, ecc = { { 75, 47, 4 }, { 151, 121, 4 }, { 45, 15, 16 }, { 54, 24, 11 } } },
	{ bytes = 1474, align = { 6, 28, 54, 80, 106 }, ecc = { { 73, 45, 6 }, { 147, 117, 6 }, { 46, 16, 30 }, { 54, 24, 11 } } },
	{ bytes = 1588, align = { 6, 32, 58, 84, 110 }, ecc = { { 75, 47, 8 }, { 132, 106, 8 }, { 45, 15, 22 }, { 54, 24, 7 } } },
	{ bytes = 1706, align = { 6, 30, 58, 86, 114 }, ecc = { { 74, 46, 19 }, { 142, 114, 10 }, { 46, 16, 33 }, { 50, 22, 28 } } },
	{ bytes = 1828, align = { 6, 34, 62, 90, 118 }, ecc = { { 73, 45, 22 }, { 152, 122, 8 }, { 45, 15, 12 }, { 53, 23, 8 } } },
	{ bytes = 1921, align = { 6, 26, 50, 74, 98, 122 }, ecc = { { 73, 45, 3 }, { 147, 117, 3 }, { 45, 15, 11 }, { 54, 24, 4 } } },
	{ bytes = 2051, align = { 6, 30, 54, 78, 102, 126 }, ecc = { { 73, 45, 21 }, { 146, 116, 7 }, { 45, 15, 19 }, { 53, 23, 1 } } },
	{ bytes = 2185, align = { 6, 26, 52, 78, 104, 130 }, ecc = { { 75, 47, 19 }, { 145, 115, 5 }, { 45, 15, 23 }, { 54, 24, 15 } } },
	{ bytes = 2323, align = { 6, 30, 56, 82, 108, 134 }, ecc = { { 74, 46, 2 }, { 145, 115, 13 }, { 45, 15, 23 }, { 54, 24, 42 } } },
	{ bytes = 2465, align = { 6, 34, 60, 86, 112, 138 }, ecc = { { 74, 46, 10 }, { 145, 115, 17 }, { 45, 15, 19 }, { 54, 24, 10 } } },
	{ bytes = 2611, align = { 6, 30, 58, 86, 114, 142 }, ecc = { { 74, 46, 14 }, { 145, 115, 17 }, { 45, 15, 11 }, { 54, 24, 29 } } },
	{ bytes = 2761, align = { 6, 34, 62, 90, 118, 146 }, ecc = { { 74, 46, 14 }, { 145, 115, 13 }, { 46, 16, 59 }, { 54, 24, 44 } } },
	{ bytes = 2876, align = { 6, 30, 54, 78, 102, 126, 150 }, ecc = { { 75, 47, 12 }, { 151, 121, 12 }, { 45, 15, 22 }, { 54, 24, 39 } } },
	{ bytes = 3034, align = { 6, 24, 50, 76, 102, 128, 154 }, ecc = { { 75, 47, 6 }, { 151, 121, 6 }, { 45, 15, 2 }, { 54, 24, 46 } } },
	{ bytes = 3196, align = { 6, 28, 54, 80, 106, 132, 158 }, ecc = { { 74, 46, 29 }, { 152, 122, 17 }, { 45, 15, 24 }, { 54, 24, 49 } } },
	{ bytes = 3362, align = { 6, 32, 58, 84, 110, 136, 162 }, ecc = { { 74, 46, 13 }, { 152, 122, 4 }, { 45, 15, 42 }, { 54, 24, 48 } } },
	{ bytes = 3532, align = { 6, 26, 54, 82, 110, 138, 166 }, ecc = { { 75, 47, 40 }, { 147, 117, 20 }, { 45, 15, 10 }, { 54, 24, 43 } } },
	{ bytes = 3706, align = { 6, 30, 58, 86, 114, 142, 170 }, ecc = { { 75, 47, 18 }, { 148, 118, 19 }, { 45, 15, 20 }, { 54, 24, 34 } } },
}
local floor, abs, min, max, sqrt = math.floor, math.abs, math.min, math.max, math.sqrt
local r8, w8 = buffer.readu8, buffer.writeu8
local bxor, band, rshift, lshift = bit32.bxor, bit32.band, bit32.rshift, bit32.lshift

type Finder = { x: number, y: number, pitch: number, hits: number }
type Found = { x: number, y: number, r: number, text: string }
type Map = { number }

-- GF(256)
local EXP, LOG = buffer.create(512), buffer.create(256)
do
	local v = 1
	for i = 0, 254 do
		w8(EXP, i, v)
		w8(EXP, i + 255, v)
		w8(LOG, v, i)
		v = lshift(v, 1)
		if v > 255 then v = bxor(v, 0x11d) end
	end
end
local function mul(a: number, b: number): number
	if a == 0 or b == 0 then return 0 end
	return r8(EXP, r8(LOG, a) + r8(LOG, b))
end

-- ブロック1つの誤り訂正。直せなければ false。
local function correct(block: buffer, n: number, parity: number): boolean
	local function syndromes(): ({ number }, boolean)
		local s, clean = table.create(parity, 0), true
		for i = 0, parity - 1 do
			local v = 0
			for j = 0, n - 1 do
				local d = r8(block, j)
				v = if v == 0 then d else bxor(d, r8(EXP, r8(LOG, v) + i))
			end
			s[i + 1] = v
			if v ~= 0 then clean = false end
		end
		return s, clean
	end
	local s, clean = syndromes()
	if clean then return true end
	-- Berlekamp-Massey
	local sigma, prev = table.create(parity + 1, 0), table.create(parity + 1, 0)
	sigma[1], prev[1] = 1, 1
	local len, m, b = 0, 1, 1
	for i = 0, parity - 1 do
		local d = s[i + 1]
		for j = 1, len do d = bxor(d, mul(sigma[j + 1], s[i - j + 1])) end
		if d == 0 then
			m += 1
		else
			local k = mul(d, r8(EXP, 255 - r8(LOG, b)))
			local old = table.clone(sigma)
			for j = 1, parity + 1 - m do sigma[j + m] = bxor(sigma[j + m], mul(k, prev[j])) end
			if 2 * len <= i then
				len, prev, b, m = i + 1 - len, old, d, 1
			else
				m += 1
			end
		end
	end
	if len * 2 > parity then return false end
	local omega = table.create(parity, 0)
	for i = 0, parity - 1 do
		local v = 0
		for j = 0, min(i, len) do v = bxor(v, mul(sigma[j + 1], s[i - j + 1])) end
		omega[i + 1] = v
	end
	local fixed = 0
	for p = 0, n - 1 do
		local inv = (255 - p) % 255
		local v, dv, o = 0, 0, 0
		for j = 0, len do
			local c = sigma[j + 1]
			if c ~= 0 then
				v = bxor(v, r8(EXP, (r8(LOG, c) + inv * j) % 255))
				if j % 2 == 1 then dv = bxor(dv, r8(EXP, (r8(LOG, c) + inv * (j - 1)) % 255)) end
			end
		end
		if v == 0 then
			if dv == 0 then return false end
			for j = 0, parity - 1 do
				local c = omega[j + 1]
				if c ~= 0 then o = bxor(o, r8(EXP, (r8(LOG, c) + inv * j) % 255)) end
			end
			-- 最初の根が α の0乗なので、大きさに X を掛ける。
			local e = if o == 0 then 0 else r8(EXP, (r8(LOG, o) + p + 255 - r8(LOG, dv)) % 255)
			local at = n - 1 - p
			w8(block, at, bxor(r8(block, at), e))
			fixed += 1
		end
	end
	if fixed ~= len then return false end
	local _, ok = syndromes()
	return ok
end

local FORMATS: { number } = {}
for data = 0, 31 do
	local rem = data
	for _ = 1, 10 do rem = bxor(lshift(rem, 1), rshift(rem, 9) * 0x537) end
	FORMATS[data + 1] = bxor(bxor(lshift(data, 10), band(rem, 0x3ff)), 0x5412)
end

-- 書式（誤り訂正の段とマスク）。どちらかの写しが3ビット以内の誤りなら読める。
local function format(cells: buffer, size: number): number?
	local function cell(x: number, y: number): number return r8(cells, y * size + x) end
	local one, two = 0, 0
	for i = 0, 5 do one += lshift(cell(8, i), i) end
	one += lshift(cell(8, 7), 6) + lshift(cell(8, 8), 7) + lshift(cell(7, 8), 8)
	for i = 9, 14 do one += lshift(cell(14 - i, 8), i) end
	for i = 0, 7 do two += lshift(cell(size - 1 - i, 8), i) end
	for i = 8, 14 do two += lshift(cell(8, size - 15 + i), i) end
	local best, at = 4, nil :: number?
	for i, f in FORMATS do
		for _, v in { one, two } do
			local d, x = 0, bxor(v, f)
			while x ~= 0 do
				x = band(x, x - 1)
				d += 1
			end
			if d < best then best, at = d, i - 1 end
		end
	end
	return at
end

local function masked(mask: number, x: number, y: number): boolean
	if mask == 0 then return (x + y) % 2 == 0 end
	if mask == 1 then return y % 2 == 0 end
	if mask == 2 then return x % 3 == 0 end
	if mask == 3 then return (x + y) % 3 == 0 end
	if mask == 4 then return (x // 3 + y // 2) % 2 == 0 end
	local p = x * y
	if mask == 5 then return p % 2 + p % 3 == 0 end
	if mask == 6 then return (p % 2 + p % 3) % 2 == 0 end
	return ((x + y) % 2 + p % 3) % 2 == 0
end

-- データの入らないセル（版ごとに1度だけ作る）。
local reserved_of: { [number]: buffer } = {}
local function reserved(version: number): buffer
	local known = reserved_of[version]
	if known then return known end
	local size = 17 + 4 * version
	local out = buffer.create(size * size)
	local function rect(x0: number, y0: number, w: number, h: number)
		for y = y0, y0 + h - 1 do buffer.fill(out, y * size + x0, 1, w) end
	end
	rect(0, 0, 9, 9)
	rect(size - 8, 0, 8, 9)
	rect(0, size - 8, 9, 8)
	rect(6, 0, 1, size)
	rect(0, 6, size, 1)
	local at = VERSIONS[version].align
	for i, x in at do
		for j, y in at do
			local corner = (i == 1 and j == 1) or (i == 1 and j == #at) or (i == #at and j == 1)
			if not corner then rect(x - 2, y - 2, 5, 5) end
		end
	end
	if version >= 7 then
		rect(size - 11, 0, 3, 6)
		rect(0, size - 11, 6, 3)
	end
	reserved_of[version] = out
	return out
end

local ALNUM = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:"

local function payload(data: buffer, bytes: number, version: number): string?
	local at, bits = 0, bytes * 8
	local function take(n: number): number
		local v = 0
		for _ = 1, n do
			v = v * 2 + band(rshift(r8(data, at // 8), 7 - at % 8), 1)
			at += 1
		end
		return v
	end
	local group = if version <= 9 then 1 elseif version <= 26 then 2 else 3
	local out: { string } = {}
	while bits - at >= 4 do
		local mode = take(4)
		if mode == 0 then
			break
		elseif mode == 1 then
			local w = ({ 10, 12, 14 })[group]
			if bits - at < w then return nil end
			local n = take(w)
			while n > 0 do
				local k = min(n, 3)
				local need = ({ 4, 7, 10 })[k]
				if bits - at < need then return nil end
				table.insert(out, string.format("%0" .. k .. "d", take(need)))
				n -= k
			end
		elseif mode == 2 then
			local w = ({ 9, 11, 13 })[group]
			if bits - at < w then return nil end
			local n = take(w)
			while n > 0 do
				local need = if n >= 2 then 11 else 6
				if bits - at < need then return nil end
				local v = take(need)
				if n >= 2 then
					local a = v // 45 % 45 + 1
					table.insert(out, string.sub(ALNUM, a, a))
				end
				local b = v % 45 + 1
				table.insert(out, string.sub(ALNUM, b, b))
				n -= 2
			end
		elseif mode == 4 then
			local w = if version <= 9 then 8 else 16
			if bits - at < w then return nil end
			local n = take(w)
			if bits - at < n * 8 then return nil end
			local text = buffer.create(n)
			for i = 0, n - 1 do w8(text, i, take(8)) end
			table.insert(out, buffer.tostring(text))
		elseif mode == 7 then
			local first = take(8)
			if first >= 0xc0 then take(16) elseif first >= 0x80 then take(8) end
			if at > bits then return nil end
		else
			-- 漢字（Shift_JIS）は、今の Rust 版と同じく読まない。
			return nil
		end
	end
	local text = table.concat(out)
	return if utf8.len(text) then text else nil
end

local function decode(cells: buffer, version: number, fmt: number): string?
	local size = 17 + 4 * version
	local info = VERSIONS[version]
	local mask, skip = fmt % 8, reserved(version)
	local raw = buffer.create(info.bytes + 1)
	local n, total = 0, info.bytes * 8
	local right = size - 1
	while right >= 1 do
		if right == 6 then right = 5 end
		local up = band(right + 1, 2) == 0
		for i = 0, size - 1 do
			local y = if up then size - 1 - i else i
			for x = right, right - 1, -1 do
				local p = y * size + x
				if r8(skip, p) == 0 and n < total then
					local v = r8(cells, p)
					if masked(mask, x, y) then v = 1 - v end
					if v == 1 then
						local b = n // 8
						w8(raw, b, r8(raw, b) + lshift(1, 7 - n % 8))
					end
					n += 1
				end
			end
		end
		right -= 2
	end
	local ecc = info.ecc[fmt // 8 + 1]
	local len, short, count = ecc[1], ecc[2], ecc[3]
	local long = (info.bytes - len * count) // (len + 1)
	local blocks, parity = count + long, len - short
	local out, at = buffer.create(short * blocks + long), 0
	local block = buffer.create(len + 1)
	for i = 0, blocks - 1 do
		local extra = if i >= count then 1 else 0
		for j = 0, short - 1 do w8(block, j, r8(raw, j * blocks + i)) end
		if extra == 1 then w8(block, short, r8(raw, short * blocks + i - count)) end
		local from = short * blocks + long
		for j = 0, parity - 1 do w8(block, short + extra + j, r8(raw, from + j * blocks + i)) end
		if not correct(block, len + extra, parity) then return nil end
		buffer.copy(out, at, block, 0, short + extra)
		at += short + extra
	end
	return payload(out, at, version)
end

-- 8px 四方の区画ごとに明暗の境を決め、周りの 5x5 区画の平均で二値化する。
local function binarize(gray: buffer, w: number, h: number, bits: buffer)
	local bw, bh = (w + 7) // 8, (h + 7) // 8
	local points = table.create(bw * bh, 0)
	for by = 0, bh - 1 do
		local y0 = min(by * 8, h - 8)
		for bx = 0, bw - 1 do
			local x0 = min(bx * 8, w - 8)
			local sum, lo, hi = 0, 255, 0
			for y = y0, y0 + 7 do
				local p = y * w + x0
				for i = p, p + 7 do
					local v = r8(gray, i)
					sum += v
					if v < lo then lo = v end
					if v > hi then hi = v end
				end
			end
			local point = sum / 64
			if hi - lo <= 24 then
				-- 平らな区画は明るいとみなす。ただし周りの境より暗ければ、大きな黒の中とみなす。
				point = lo / 2
				if bx > 0 and by > 0 then
					local i = by * bw + bx + 1
					local near = (points[i - bw] + 2 * points[i - 1] + points[i - bw - 1]) / 4
					if lo < near then point = near end
				end
			end
			points[by * bw + bx + 1] = point
		end
	end
	for by = 0, bh - 1 do
		local cy = math.clamp(by, 2, max(bh - 3, 2))
		for bx = 0, bw - 1 do
			local cx = math.clamp(bx, 2, max(bw - 3, 2))
			local sum = 0
			for y = cy - 2, cy + 2 do
				local p = y * bw + cx
				sum += points[p - 1] + points[p] + points[p + 1] + points[p + 2] + points[p + 3]
			end
			local limit = floor(sum / 25)
			for y = by * 8, min(by * 8 + 7, h - 1) do
				local p = y * w
				for i = p + bx * 8, p + min(bx * 8 + 7, w - 1) do
					w8(bits, i, if r8(gray, i) <= limit then 1 else 0)
				end
			end
		end
	end
end

local function threshold(gray: buffer, bits: buffer, n: number, limit: number)
	for i = 0, n - 1 do w8(bits, i, if r8(gray, i) < limit then 1 else 0) end
end

local function ratio_ok(a: number, b: number, c: number, d: number, e: number): boolean
	local p = (a + b + c + d + e) / 7
	local t = p * 0.65
	return p >= 1 and abs(a - p) <= t and abs(b - p) <= t and abs(c - 3 * p) <= p and abs(d - p) <= t and abs(e - p) <= t
end

-- 黒の点 at から前後に step ずつ進み、黒・白・黒・白・黒の並びなら、中央の黒の中心の at からのずれと、1セルの幅。
local function cross(bits: buffer, at: number, step: number, back: number, ahead: number): (number?, number)
	local function run(from: number, dir: number, room: number, want: number): number
		local n = 0
		while n < room and r8(bits, from + n * dir) == want do n += 1 end
		return n
	end
	local up = run(at, -step, back + 1, 1)
	local down = run(at + step, step, ahead, 1)
	local b = run(at - up * step, -step, back + 1 - up, 0)
	local a = run(at - (up + b) * step, -step, back + 1 - up - b, 1)
	local d = run(at + (down + 1) * step, step, ahead - down, 0)
	local e = run(at + (down + d + 1) * step, step, ahead - down - d, 1)
	if not ratio_ok(a, b, up + down, d, e) then return nil, 0 end
	return (down - up + 1) / 2, (a + b + up + down + d + e) / 7
end

local function finders(bits: buffer, w: number, h: number): { Finder }
	local found: { Finder } = {}
	for y = 0, h - 1 do
		local base = y * w
		local a, b, c, d, start, last = 0, 0, 0, 0, 0, 0
		for x = 0, w do
			local v = if x < w then r8(bits, base + x) else 0
			if v ~= last then
				local run = x - start
				if v == 0 and a > 0 and ratio_ok(a, b, c, d, run) then
					local cx = floor(x - run - d - c / 2)
					local dy, py = cross(bits, base + cx, w, y, h - 1 - y)
					if dy then
						local cy = math.clamp(floor(y + dy), 0, h - 1)
						local at = cy * w + cx
						local dx, px = nil :: number?, 0
						if r8(bits, at) == 1 then dx, px = cross(bits, at, 1, cx, w - 1 - cx) end
						if dx and px < py * 2 and py < px * 2 then
							local fx, fy, pitch = cx + dx, y + dy, (px + py) / 2
							local near: Finder? = nil
							for _, f in found do
								if abs(f.x - fx) < pitch and abs(f.y - fy) < pitch then
									near = f
									break
								end
							end
							if near then
								near.hits += 1
								near.x += (fx - near.x) / near.hits
								near.y += (fy - near.y) / near.hits
								near.pitch += (pitch - near.pitch) / near.hits
							elseif #found < 256 then
								table.insert(found, { x = fx, y = fy, pitch = pitch, hits = 1 })
							end
						end
					end
				end
				a, b, c, d = b, c, d, run
				start, last = x, v
			end
		end
	end
	table.sort(found, function(p, q) return p.hits > q.hits end)
	for i = #found, 1, -1 do
		if i > 24 or found[i].hits < 2 then found[i] = nil end
	end
	return found
end

-- セルの座標から画像の座標への射影変換（4点の対応から）。
local function homography(m: { number }, p: { number }): Map?
	local rows: { { number } } = {}
	for i = 0, 3 do
		local x, y, u, v = m[i * 2 + 1], m[i * 2 + 2], p[i * 2 + 1], p[i * 2 + 2]
		rows[i * 2 + 1] = { x, y, 1, 0, 0, 0, -u * x, -u * y, u }
		rows[i * 2 + 2] = { 0, 0, 0, x, y, 1, -v * x, -v * y, v }
	end
	for i = 1, 8 do
		local pivot = i
		for j = i + 1, 8 do
			if abs(rows[j][i]) > abs(rows[pivot][i]) then pivot = j end
		end
		rows[i], rows[pivot] = rows[pivot], rows[i]
		local row = rows[i]
		local k = row[i]
		if abs(k) < 1e-9 then return nil end
		for c = i, 9 do row[c] /= k end
		for j = 1, 8 do
			local f = rows[j][i]
			if j ~= i and f ~= 0 then
				for c = i, 9 do rows[j][c] -= f * row[c] end
			end
		end
	end
	local out = table.create(9, 1)
	for i = 1, 8 do out[i] = rows[i][9] end
	return out
end

local function at(bits: buffer, w: number, h: number, x: number, y: number): number
	if x < 0 or y < 0 or x >= w or y >= h then return 0 end
	return r8(bits, floor(y) * w + floor(x))
end

-- 格子を読む。1セルは中央とその上下左右の5点の多数決。タイミングパターンが合わなければ nil（合わない数も返す）。
local function sample(bits: buffer, w: number, h: number, t: Map, size: number): (buffer?, number)
	local t1, t2, t3, t4, t5, t6, t7, t8 = t[1], t[2], t[3], t[4], t[5], t[6], t[7], t[8]
	local function dark(x: number, y: number): number
		local z = t7 * x + t8 * y + 1
		return at(bits, w, h, (t1 * x + t2 * y + t3) / z, (t4 * x + t5 * y + t6) / z)
	end
	local function cell(x: number, y: number): number
		local cx, cy = x + 0.5, y + 0.5
		local n = dark(cx, cy) + dark(cx - 0.2, cy) + dark(cx + 0.2, cy) + dark(cx, cy - 0.2) + dark(cx, cy + 0.2)
		return if n >= 3 then 1 else 0
	end
	local wrong = 0
	for i = 8, size - 9 do
		local want = 1 - i % 2
		if cell(i, 6) ~= want then wrong += 1 end
		if cell(6, i) ~= want then wrong += 1 end
	end
	if wrong > (size - 16) * 0.5 then return nil, wrong end
	local cells = buffer.create(size * size)
	for y = 0, size - 1 do
		for x = 0, size - 1 do w8(cells, y * size + x, cell(x, y)) end
	end
	return cells, wrong
end

-- f から (dx, dy) の両方向に進んだ、位置検出パターンの端から端まで（7セル）の長さから、1セルの長さ。
local function module_along(bits: buffer, w: number, h: number, f: Finder, dx: number, dy: number): number
	local function reach(sx: number, sy: number): number
		local want, changes = 1, 0
		local limit = f.pitch * 8
		local r = 0
		while r < limit do
			if at(bits, w, h, f.x + sx * r, f.y + sy * r) ~= want then
				changes += 1
				if changes == 3 then return r end
				want = 1 - want
			end
			r += 0.5
		end
		return f.pitch * 3.5
	end
	return (reach(dx, dy) + reach(-dx, -dy)) / 7
end

-- 予想の位置の周りで、位置合わせパターン（5x5）に最も合う所を探す。(ux, uy) と (vx, vy) は1セルの横と縦。
local function find_alignment(bits: buffer, w: number, h: number, px: number, py: number, ux: number, uy: number, vx: number, vy: number, reach: number): { { number } }
	local best: { { number } } = {}
	local step = max(sqrt(ux * ux + uy * uy) / 3, 1)
	local n = math.ceil(reach / step)
	for j = -n, n do
		for i = -n, n do
			local x, y = px + i * step, py + j * step
			if at(bits, w, h, x, y) == 1 then
				local good = 1
				for b = -2, 2 do
					for a = -2, 2 do
						local ring = max(abs(a), abs(b))
						if ring > 0 and at(bits, w, h, x + a * ux + b * vx, y + a * uy + b * vy) == (if ring == 1 then 0 else 1) then good += 1 end
					end
					if good < (b + 3) * 5 - 6 then break end
				end
				if good >= 20 then
					local near = false
					for _, m in best do
						if abs(m[1] / m[4] - x) + abs(m[2] / m[4] - y) < step * 6 then
							near = true
							-- 同じ所の候補は、一致した数で重みを付けて中心を平均する。
							local k = (good - 18) ^ 2
							m[1] += x * k
							m[2] += y * k
							m[4] += k
							m[3] = max(m[3], good)
							break
						end
					end
					if not near then
						local k = (good - 18) ^ 2
						table.insert(best, { x * k, y * k, good, k })
					end
				end
			end
		end
	end
	for _, m in best do
		m[1] /= m[4]
		m[2] /= m[4]
		m[4] = (m[1] - px) ^ 2 + (m[2] - py) ^ 2
	end
	table.sort(best, function(p, q)
		if p[3] ~= q[3] then return p[3] > q[3] end
		return p[4] < q[4]
	end)
	return best
end

local function attempt(bits: buffer, w: number, h: number, version: number, t: Map?): string?
	if not t then return nil end
	local size = 17 + 4 * version
	local cells = sample(bits, w, h, t, size)
	if not cells then return nil end
	local fmt = format(cells, size)
	return if fmt then decode(cells, version, fmt) else nil
end

type Triple = { a: Finder, b: Finder, c: Finder, mu: number, mv: number, k: number, l: number, version: number, cost: number }

-- 2つの位置検出パターンの間のタイミングパターン（中心から、もう一方の辺の向きに3セルずらした線）の白黒の変わる数。
local function transitions(bits: buffer, w: number, h: number, x0: number, y0: number, x1: number, y1: number): number
	local dx, dy = x1 - x0, y1 - y0
	local n = floor(sqrt(dx * dx + dy * dy))
	local last, count = 1, 0
	for i = 0, n do
		local v = at(bits, w, h, x0 + dx * i / n, y0 + dy * i / n)
		if v ~= last then
			count += 1
			last = v
		end
	end
	return count
end

local function measure(bits: buffer, w: number, h: number, a: Finder, b: Finder, c: Finder): Triple
	local ux, uy, vx, vy = b.x - a.x, b.y - a.y, c.x - a.x, c.y - a.y
	local lu, lv = sqrt(ux * ux + uy * uy), sqrt(vx * vx + vy * vy)
	local dux, duy, dvx, dvy = ux / lu, uy / lu, vx / lv, vy / lv
	local au, av = module_along(bits, w, h, a, dux, duy), module_along(bits, w, h, a, dvx, dvy)
	local bu, bv = module_along(bits, w, h, b, dux, duy), module_along(bits, w, h, b, dvx, dvy)
	local cu, cv = module_along(bits, w, h, c, dux, duy), module_along(bits, w, h, c, dvx, dvy)
	local mu, mv = (au + bu) / 2, (av + cv) / 2
	local best, version = math.huge, floor(((lu / mu + lv / mv) / 2 - 10) / 4 + 0.5)
	-- 線の太さの中で少しずらした3本のうち、最も合うものを使う。
	for _, k in { 3, 2.8, 3.2 } do
		local tu = transitions(bits, w, h, a.x + dvx * av * k, a.y + dvy * av * k, b.x + dvx * bv * k, b.y + dvy * bv * k) + 13
		local tv = transitions(bits, w, h, a.x + dux * au * k, a.y + duy * au * k, c.x + dux * cu * k, c.y + duy * cu * k) + 13
		for _, t in { tu, tv, (tu + tv) / 2 } do
			local v = math.clamp(floor((t - 17) / 4 + 0.5), 1, 40)
			local size = 17 + 4 * v
			local cost = (abs(tu - size) + abs(tv - size) + abs((lu / mu + lv / mv) / 2 + 7 - size)) / size
			if cost < best then best, version = cost, v end
		end
	end
	-- 奥行きの変化は、両端の1セルの大きさの比から見積もる。
	local k, l = math.clamp(sqrt(au / bu) - 1, -0.5, 0.5), math.clamp(sqrt(av / cv) - 1, -0.5, 0.5)
	return { a = a, b = b, c = c, mu = mu, mv = mv, k = k, l = l, version = version, cost = best + abs(lu / mu - lv / mv) / (lu / mu) * 0.5 }
end

local function read_triple(bits: buffer, w: number, h: number, triple: Triple): string?
	local a, b, c, mu, mv, guess = triple.a, triple.b, triple.c, triple.mu, triple.mv, triple.version
	local k0, l0 = triple.k, triple.l
	local ux, uy, vx, vy = b.x - a.x, b.y - a.y, c.x - a.x, c.y - a.y
	for _, version in { guess, guess - 1, guess + 1 } do
		if version < 1 or version > 40 then continue end
		local size = 17 + 4 * version
		local span = size - 7
		local model = { 3.5, 3.5, size - 3.5, 3.5, 3.5, size - 3.5, size - 3.5, size - 3.5 }
		if version >= 2 then
			model[7], model[8] = size - 6.5, size - 6.5
			local s = (size - 10) / span
			local z = 1 + k0 * s + l0 * s
			local px, py = a.x + (ux * (1 + k0) + vx * (1 + l0)) * s / z, a.y + (uy * (1 + k0) + vy * (1 + l0)) * s / z
			-- その点での1セルの横と縦（射影変換の微分）。
			local mx, my = (ux * (1 + k0) - k0 * (px - a.x)) / z / span, (uy * (1 + k0) - k0 * (py - a.y)) / z / span
			local nx, ny = (vx * (1 + l0) - l0 * (px - a.x)) / z / span, (vy * (1 + l0) - l0 * (py - a.y)) / z / span
			local spots = find_alignment(bits, w, h, px, py, mx, my, nx, ny, (mu + mv) / 2 * (3 + size * 0.12))
			for i = 1, min(#spots, 3) do
				local text = attempt(bits, w, h, version, homography(model, { a.x, a.y, b.x, b.y, c.x, c.y, spots[i][1], spots[i][2] }))
				if text then return text end
			end
			model[7], model[8] = size - 3.5, size - 3.5
		end
		-- 位置合わせパターンが無いか、合わなければ、奥行きの変化を変えながら、タイミングパターンに合う順に試す。
		local tries: { { wrong: number, cells: buffer } } = {}
		for i = -4, 4 do
			for j = -4, 4 do
				local k, l = k0 + i * 0.04, l0 + j * 0.04
				local z = 1 + k + l
				local t = homography(model, { a.x, a.y, b.x, b.y, c.x, c.y,
					a.x + (ux * (1 + k) + vx * (1 + l)) / z, a.y + (uy * (1 + k) + vy * (1 + l)) / z })
				if t then
					local cells, wrong = sample(bits, w, h, t, size)
					if cells then table.insert(tries, { wrong = wrong + (i * i + j * j) * 0.01, cells = cells }) end
				end
			end
		end
		table.sort(tries, function(p, q) return p.wrong < q.wrong end)
		for i = 1, min(#tries, 6) do
			local fmt = format(tries[i].cells, size)
			local text = if fmt then decode(tries[i].cells, version, fmt) else nil
			if text then return text end
		end
	end
	return nil
end

-- QR コードらしい形とみなす、位置検出パターン3つの並びのずれ（`measure` の cost）の上限。
local LIKELY = 0.25

-- 見つけたコードを `out` に足す。QR コードらしい形なのに読めなかったものがあれば true を返す。
local function read(bits: buffer, w: number, h: number, out: { Found }): boolean
	local found = finders(bits, w, h)
	local triples: { Triple } = {}
	for _, a in found do
		for _, b in found do
			local ux, uy = b.x - a.x, b.y - a.y
			local lu = sqrt(ux * ux + uy * uy)
			if lu < 8 * a.pitch or max(a.pitch, b.pitch) > 2.2 * min(a.pitch, b.pitch) then continue end
			for _, c in found do
				local vx, vy = c.x - a.x, c.y - a.y
				local lv = sqrt(vx * vx + vy * vy)
				if max(a.pitch, c.pitch) > 2.2 * min(a.pitch, c.pitch) or lv < lu * 0.45 or lv > lu * 2.2 then continue end
				if ux * vy - uy * vx < 0.6 * lu * lv or #triples >= 1000 then continue end
				local t = measure(bits, w, h, a, b, c)
				if t.cost < 1 then table.insert(triples, t) end
			end
		end
	end
	table.sort(triples, function(p, q) return p.cost < q.cost end)
	-- 読めたコードの位置検出パターンは使わない。隣のコードのものは、もっと遠くにある。
	local used: { [Finder]: boolean } = {}
	for _, f in found do
		for _, o in out do
			if (f.x - o.x) ^ 2 + (f.y - o.y) ^ 2 < (o.r * 1.05) ^ 2 then used[f] = true end
		end
	end
	local tries, broken = 0, false
	for _, t in triples do
		if used[t.a] or used[t.b] or used[t.c] then continue end
		local x, y = (t.b.x + t.c.x) / 2, (t.b.y + t.c.y) / 2
		local reach = ((t.b.x - t.a.x) ^ 2 + (t.b.y - t.a.y) ^ 2) * 0.09
		local known = false
		for _, o in out do
			if (o.x - x) ^ 2 + (o.y - y) ^ 2 < reach then known = true end
		end
		if known then continue end
		tries += 1
		if tries > 24 then break end
		local text = read_triple(bits, w, h, t)
		if text then
			local r = sqrt((t.b.x - t.c.x) ^ 2 + (t.b.y - t.c.y) ^ 2) / 2
			table.insert(out, { x = x, y = y, r = r, text = text })
			used[t.a], used[t.b], used[t.c] = true, true, true
		elseif t.cost < LIKELY then
			broken = true
		end
	end
	return broken
end

-- 縦横を半分にする（4点の平均）。
local function halve(gray: buffer, w: number, h: number): (buffer, number, number)
	local hw, hh = w // 2, h // 2
	local out = buffer.create(hw * hh)
	for y = 0, hh - 1 do
		for x = 0, hw - 1 do
			local p = y * 2 * w + x * 2
			w8(out, y * hw + x, (r8(gray, p) + r8(gray, p + 1) + r8(gray, p + w) + r8(gray, p + w + 1)) // 4)
		end
	end
	return out, hw, hh
end

-- これより大きい画像は、画像全体で1つの境を試すとき、半分にして読む（時間を抑える）。
local LARGE = 1200 * 1200

-- 読んだ文字（左から順）と、QR コードらしい形はあったのに読めなかったか。
return function(image: { width: number, height: number, pixels: buffer }): { texts: { string }, broken: boolean }
	local w, h, rgba = image.width, image.height, image.pixels
	local out: { Found } = {}
	local n = w * h
	local gray, bits = buffer.create(n), buffer.create(n)
	for i = 0, n - 1 do
		local p = buffer.readu32(rgba, i * 4)
		w8(gray, i, (band(p, 255) * 77 + band(rshift(p, 8), 255) * 150 + band(rshift(p, 16), 255) * 29) // 256)
	end
	-- 場所ごとの二値化は、周りの 5x5 区画（40px 四方）を使う。
	local local_limits = w >= 40 and h >= 40
	local broken = false
	if local_limits then
		binarize(gray, w, h, bits)
		broken = read(bits, w, h, out)
	end
	-- 白黒を反転したコード。
	local inverted = buffer.create(n)
	for i = 0, n - 1 do w8(inverted, i, 255 - r8(gray, i)) end
	if local_limits then
		binarize(inverted, w, h, bits)
		read(bits, w, h, out)
	end
	-- 淡いドットなど、場所ごとの二値化で消えるもののために、画像全体で1つの境を何通りか試す。ほかのコードが読めていても試し、
	-- 写っているものをすべて読む。
	local fw, fh = w, h
	if n > LARGE then
		gray, fw, fh = halve(gray, w, h)
		inverted = halve(inverted, w, h)
		-- 読めたコードの位置も、半分にした画像に合わせる（同じコードを2回出さない）。
		for _, o in out do
			o.x /= 2
			o.y /= 2
			o.r /= 2
		end
	end
	for _, g in { gray, inverted } do
		for _, limit in { 150, 170, 210, 130 } do
			threshold(g, bits, fw * fh, limit)
			read(bits, fw, fh, out)
		end
	end
	table.sort(out, function(p, q) return if p.x ~= q.x then p.x < q.x else p.y < q.y end)
	local texts = {}
	for i, found in out do texts[i] = found.text end
	return { texts = texts, broken = broken and #texts == 0 }
end
