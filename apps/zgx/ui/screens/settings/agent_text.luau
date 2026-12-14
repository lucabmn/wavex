--!strict
-- Text an agent wrote (a name, a reason, an address, a command), as Wavex shows it before anyone allows what it asks: every character that would hide, break a line or turn the direction of reading is written out as `\u{…}`, its code point in hex; a backslash is written out (`\u{5c}`) only where `u{` follows it, so a written-out character and one the agent typed as such never read alike, and a path's backslashes stay as they are. The phones' core writes the same text out the same way (`readable` and `shell_word` in crates/client/src/workspace/agents.rs; the same cases in ui/tests/agent_text.test.luau and in its tests). What is shown is never what is run: the request is answered as it was asked.

local M = {}

-- Control characters (line breaks and tabs among them), marks that turn, embed or isolate the direction of reading, and characters of no width or none to see.
local function hides(cp: number): boolean
	return cp < 0x20
		or (cp >= 0x7F and cp <= 0x9F)
		or cp == 0x00AD
		or cp == 0x034F
		or cp == 0x061C
		or cp == 0x115F
		or cp == 0x1160
		or cp == 0x17B4
		or cp == 0x17B5
		or (cp >= 0x180B and cp <= 0x180F)
		or (cp >= 0x200B and cp <= 0x200F)
		or (cp >= 0x2028 and cp <= 0x202E)
		or (cp >= 0x2060 and cp <= 0x206F)
		or cp == 0x3164
		or cp == 0xFEFF
		or cp == 0xFFA0
		or (cp >= 0xFFF0 and cp <= 0xFFFB)
		or (cp >= 0xE0000 and cp <= 0xE0FFF)
end

-- A space other than the plain one: in a command line it would pass two words for one.
local function spacing(cp: number): boolean
	return (cp >= 0x09 and cp <= 0x0D)
		or cp == 0x85
		or cp == 0xA0
		or cp == 0x1680
		or (cp >= 0x2000 and cp <= 0x200A)
		or cp == 0x2028
		or cp == 0x2029
		or cp == 0x202F
		or cp == 0x205F
		or cp == 0x3000
end

local function out_of(cp: number): string
	return string.format("\\u{%x}", cp)
end

-- `text` with what would hide written out; in a `word` of a command line also every space but the plain one and every double quote, which only ever begin and end a word there. A byte that is no UTF-8 is written as `\u{fffd}`. Whether anything was written out comes second.
local function written(text: string, word: boolean): (string, boolean)
	if not string.find(text, "[%c\128-\255]") and not string.find(text, "\\u{", 1, true) and not (word and string.find(text, "\"", 1, true)) then
		return text, false
	end
	local out: { string } = {}
	local changed = false
	local i, n = 1, #text
	while i <= n do
		local b = string.byte(text, i)
		local len, cp = 0, 0
		if b < 0x80 then
			len, cp = 1, b
		elseif b >= 0xC2 and b <= 0xDF then
			len, cp = 2, b - 0xC0
		elseif b >= 0xE0 and b <= 0xEF then
			len, cp = 3, b - 0xE0
		elseif b >= 0xF0 and b <= 0xF4 then
			len, cp = 4, b - 0xF0
		end
		local ok = len > 0 and i + len - 1 <= n
		if ok then
			for k = 1, len - 1 do
				local c = string.byte(text, i + k)
				if c < 0x80 or c > 0xBF then
					ok = false
					break
				end
				cp = cp * 64 + (c - 0x80)
			end
		end
		-- Too long a form, a surrogate, or past the last character: no UTF-8.
		if ok and len == 3 and (cp < 0x800 or (cp >= 0xD800 and cp <= 0xDFFF)) then
			ok = false
		elseif ok and len == 4 and (cp < 0x10000 or cp > 0x10FFFF) then
			ok = false
		end
		if not ok then
			table.insert(out, out_of(0xFFFD))
			changed = true
			i += 1
		else
			local escape = hides(cp)
				or (word and (cp == 0x22 or spacing(cp)))
				or (cp == 0x5C and string.sub(text, i + 1, i + 2) == "u{")
			if escape then
				table.insert(out, out_of(cp))
				changed = true
			else
				table.insert(out, string.sub(text, i, i + len - 1))
			end
			i += len
		end
	end
	return table.concat(out), changed
end

-- What an agent wrote, safe to show: nothing in it hides, breaks a line or turns the direction of reading.
function M.shown(text: string?): string
	if not text then
		return ""
	end
	return (written(text, false))
end

-- Instructions and message bodies keep their lines. Within each, show
-- controls and direction changes just as we do for names and addresses.
function M.multiline(text: string): string
	return (string.gsub(text, "[^\n]+", M.shown))
end

-- One argument of a command line as it is passed: quoted where it holds a space or a quote, had a character written out, or is nothing at all, so where one ends and the next begins is plain.
function M.word(arg: string): string
	local shown, changed = written(arg, true)
	if shown == "" then
		return `""`
	elseif changed or string.find(shown, "[ ']") then
		return `"{shown}"`
	end
	return shown
end

-- The whole command line a local server is started with: every argument, none left out.
function M.command_line(command: string, args: { string }?): string
	local parts = { M.word(command) }
	for _, a in args or {} do
		table.insert(parts, M.word(a))
	end
	return table.concat(parts, " ")
end

return M
