local markdown = require("@ds/markdown_edit")
local Icon = require("@ds/icon")

local M = {}

export type Trigger = "@" | "/" | "$"
export type Item = {
	value: string,
	label: string,
	detail: string?,
	file: boolean?,
	dir: boolean?,
	icon: Icon.Name?,
}
export type Sources = { [string]: { Item }? }
export type Token = { trigger: Trigger, query: string, from: number, to: number }

local WORD = "[%w%./_:%-]"

local REACH = 1024

local function fenced(text: string, upto: number): boolean
	local fences, from = 0, 1
	while true do
		local s = string.find(text, "```", from, true)
		if s == nil or s + 2 > upto then
			break
		end
		local i = s - 1
		while i >= 1 do
			local c = string.byte(text, i)
			if c == 10 or (c ~= 32 and (c < 9 or c > 13)) then
				break
			end
			i -= 1
		end
		if i < 1 or string.byte(text, i) == 10 then
			fences += 1
		end
		local nl = string.find(text, "\n", s + 3, true)
		if nl == nil then
			break
		end
		from = nl + 1
	end
	return fences % 2 == 1
end

function M.token(text: string, caret: number): Token?
	local lo = math.max(1, caret - REACH + 1)
	local near = string.sub(text, lo, caret)
	local line = string.match(near, "^.*\n()")
	local base = lo - 1 + (if line then line - 1 else 0)
	local before = if line then string.sub(near, line) else near
	local function starts(at: number): boolean
		local prev = if at > 1 then string.sub(before, at - 1, at - 1) else ""
		return prev == "" or string.match(prev, "[%s%(%[{>]") ~= nil
	end
	local function ends(chars: string): number
		local rest = string.match(string.sub(text, caret + 1, caret + REACH), "^" .. chars .. "*") or ""
		return caret + #rest
	end
	local at = #before
	while at > 0 do
		local ch = string.sub(before, at, at)
		if not string.match(ch, WORD) then
			break
		end
		at -= 1
	end
	-- Inside inline code (an odd number of backticks before it on its line, outside a fence) nothing is a mention.
	local function coded(upto: number): boolean
		local _, ticks = string.gsub(string.sub(before, 1, upto - 1), "`", "")
		local _, fences = string.gsub(string.sub(before, 1, upto - 1), "```", "")
		return (ticks - fences * 3) % 2 == 1
	end
	local trigger = string.sub(before, at, at)
	if (trigger == "@" or trigger == "$") and starts(at) and not coded(at) then
		local query = string.sub(before, at + 1)
		local to = ends(WORD)
		if trigger == "$" and string.match(string.sub(text, base + at + 1, to), "^%d") then
			return nil
		end
		if fenced(text, base + at) then
			return nil
		end
		return { trigger = trigger :: Trigger, query = query, from = base + at - 1, to = to }
	end
	local s = string.find(before, "/[%w%._:%-]*$")
	if s and starts(s) and not coded(s) and not fenced(text, base + s) then
		return { trigger = "/", query = string.sub(before, s + 1), from = base + s - 1, to = ends("[%w%._:%-]") }
	end
	return nil
end

function M.pick(text: string, caret: number, item: Item, sources: Sources): (number?, number?, string?, string?)
	local t = M.token(text, caret)
	if not t then
		return nil, nil, nil, nil
	end
	if (item :: any).consume then
		return t.from, t.to, "", ""
	end
	local word = if item.file then M.short(sources[t.trigger] or {}, item) else item.value
	local token = `{t.trigger}{word}`
	local after = string.sub(text, t.to + 1, t.to + 1)
	local replacement = if after == " " then token else `{token} `
	return t.from, t.to, replacement, token
end

-- A span of `text` a query took, in bytes from 1, both ends in.
export type Span = { number }

local BOUNDARY = "[%s_%-%./:%(%[]"

local function boundary(text: string, at: number): boolean
	if at <= 1 then
		return true
	end
	local prev, this = string.sub(text, at - 1, at - 1), string.sub(text, at, at)
	return string.match(prev, BOUNDARY) ~= nil or (string.match(prev, "%l") ~= nil and string.match(this, "%u") ~= nil)
end

-- Whether `a` becomes `b` by at most one slip: a letter wrong, left out, one too many, or two swapped.
local function one_slip(a: string, b: string): boolean
	if a == b then
		return true
	end
	local la, lb = #a, #b
	if math.abs(la - lb) > 1 then
		return false
	end
	local i = 1
	while i <= la and i <= lb and string.byte(a, i) == string.byte(b, i) do
		i += 1
	end
	if la == lb then
		if string.sub(a, i + 1) == string.sub(b, i + 1) then
			return true
		end
		return string.sub(a, i, i) == string.sub(b, i + 1, i + 1)
			and string.sub(a, i + 1, i + 1) == string.sub(b, i, i)
			and string.sub(a, i + 2) == string.sub(b, i + 2)
	end
	return if la > lb then string.sub(a, i + 1) == string.sub(b, i) else string.sub(a, i) == string.sub(b, i + 1)
end

-- How well `query` names `text`, case aside: a score (higher is better) and the spans of `text` it took, or nil where it doesn't. The whole query in one piece beats it spread out; at the start, or at a word's start, beats elsewhere; a query of four letters or more also finds a name it misspells once.
function M.match(text: string, query: string): (number?, { Span })
	if query == "" then
		return 0, {}
	end
	local t, q = string.lower(text), string.lower(query)
	local s = string.find(t, q, 1, true)
	if s then
		local score = 2000 - s - (#t - #q) * 0.25
		if s == 1 then
			score += 600
		elseif boundary(text, s) then
			score += 300
		end
		return score, { { s, s + #q - 1 } }
	end
	local spans: { Span } = {}
	local j, score, last = 1, 1000, -1
	local first = nil :: number?
	for i = 1, #t do
		if j > #q then
			break
		end
		if string.byte(t, i) == string.byte(q, j) then
			first = first or i
			if boundary(text, i) then
				score += 20
			end
			if last == i - 1 and #spans > 0 then
				spans[#spans][2] = i
				score += 10
			else
				table.insert(spans, { i, i })
			end
			last = i
			j += 1
		end
	end
	if j > #q then
		return score - #spans * 15 - (last - (first or 1)) - #t * 0.25, spans
	end
	if #q >= 4 then
		for _, from in { 1, (string.match(t, "^.*/()") or 1) :: number } do
			for len = #q - 1, #q + 1 do
				local piece = string.sub(t, from, from + len - 1)
				if #piece == len and one_slip(piece, q) then
					return 500 - #t * 0.25, {}
				end
			end
		end
	end
	return nil, {}
end

-- How well `query` names `item` by its label or, a little less, by its value; nil where it names neither.
function M.score(item: Item, query: string): number?
	local by_label = M.match(item.label, query)
	local by_value = M.match(item.value, query)
	local best = math.max(by_label or -math.huge, if by_value then by_value - 100 else -math.huge)
	return if best > -math.huge then best else nil
end

function M.filter(items: { Item }, query: string): { Item }
	if query == "" then
		return items
	end
	local scored: { { item: Item, score: number, at: number } } = {}
	for i, it in items do
		local best = M.score(it, query) or -math.huge
		if best > -math.huge then
			table.insert(scored, { item = it, score = best, at = i })
		end
	end
	table.sort(scored, function(a, b): boolean
		if a.score ~= b.score then
			return a.score > b.score
		end
		return a.at < b.at
	end)
	local out: { Item } = {}
	for _, s in scored do
		table.insert(out, s.item)
	end
	return out
end

-- `text` cut to about `most` characters by leaving out its middle: a long path keeps where it starts and where it ends.
function M.middle(text: string, most: number): string
	local n = utf8.len(text) or #text
	if n <= most then
		return text
	end
	local head = math.ceil((most - 1) / 2)
	local tail = most - 1 - head
	local head_end = (utf8.offset(text, head + 1) or (head + 1)) - 1
	local tail_from = utf8.offset(text, n - tail + 1) or (#text - tail + 1)
	return string.sub(text, 1, head_end) .. "…" .. string.sub(text, tail_from)
end

function M.short(items: { Item }, item: Item): string
	local function tail(path: string, parts: number): string
		local segments: { string } = {}
		for seg in string.gmatch(path, "[^/]+") do
			table.insert(segments, seg)
		end
		local from = math.max(1, #segments - parts + 1)
		return table.concat(segments, "/", from)
	end
	local parts = 1
	while parts < 8 do
		local mine = tail(item.value, parts)
		local clash = false
		for _, other in items do
			if other.value ~= item.value and tail(other.value, parts) == mine then
				clash = true
				break
			end
		end
		if not clash then
			return mine
		end
		parts += 1
	end
	return item.value
end

function M.highlight(line: string, state: number): ({ { any } }, number)
	local spans, next = markdown.highlight(line, state)
	if state ~= 0 then
		return spans, next
	end
	local at = 1
	while true do
		local s, e = string.find(line, "[@/$]" .. WORD .. "+", at)
		if not s or not e then
			break
		end
		local from = s
		local token = string.sub(line, s, e)
		local prev = if from > 1 then string.sub(line, from - 1, from - 1) else ""
		local ok = prev == "" or string.match(prev, "[%s%(%[{>]") ~= nil
		local trigger = string.sub(token, 1, 1)
		if ok and trigger == "$" and string.match(token, "^%$%d") then
			ok = false
		end
		if ok and trigger == "/" and string.find(token, "/", 2, true) then
			ok = false
		end
		if ok then
			local last = e
			while last > from and string.match(string.sub(line, last, last), "[%.:,]") do
				last -= 1
			end
			if last > from then
				local ink = if trigger == "@" then "$wavex.composer.token.file" else "$wavex.composer.token.action"
				table.insert(spans, { from, from, "$wavex.composer.token.trigger" } :: any)
				table.insert(spans, { from + 1, last, ink, weight = 500 } :: any)
			end
		end
		at = e + 1
	end
	return spans, next
end

return M
