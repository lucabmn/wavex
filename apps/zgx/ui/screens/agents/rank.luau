-- Places in an order the person makes by hand, as texts that sort: a task's rank in its lane, a group's place among the groups. A place between two others is a text between theirs, so moving one thing writes one thing.

local M = {}

local FIRST, COUNT = string.byte("a"), 26

local function digit(s: string, i: number): number?
	local b = string.byte(s, i)
	if not b then
		return nil
	end
	return math.clamp(b - FIRST, 0, COUNT - 1)
end

-- A text that sorts after `low` and before `high`; none of either is the start or the end. It never ends in the lowest letter, so there is always room before it.
function M.between(low: string?, high: string?): string
	local a, b = low or "", high
	local out: { string } = {}
	local i = 1
	while true do
		local x = digit(a, i) or 0
		local y = if b then digit(b, i) or COUNT else COUNT
		if y - x > 1 then
			table.insert(out, string.char(FIRST + x + (y - x) // 2))
			return table.concat(out)
		end
		table.insert(out, string.char(FIRST + x))
		-- Past the letter where they part, only `low` bounds what follows.
		if y ~= x then
			b = nil
		end
		i += 1
	end
end

-- `count` places in order, all after `low`.
function M.after(low: string?, count: number): { string }
	local out: { string } = {}
	local last = low
	for _ = 1, count do
		last = M.between(last, nil)
		table.insert(out, last :: string)
	end
	return out
end

return M
