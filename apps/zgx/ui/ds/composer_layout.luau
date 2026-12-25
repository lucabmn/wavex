local M = {}

local LINE, ONE_LINE = 22, 47
local TEXT_TOP, TEXT_BOTTOM, TEXT_MIN, TEXT_MAX = 16, 4, 76, 260
local CONTROL, TEXT_SIDE, TEXT_OPEN_SIDE = 28, 8, 16
local INSET_LINE = (ONE_LINE - CONTROL) / 2
local ACTIONS, ACTIONS_OVER, HYSTERESIS = 42, 3, 32
M.BORDER = 1
M.TEXT_MIN_VIEWPORT = TEXT_MIN - TEXT_TOP - TEXT_BOTTOM
M.TEXT_MAX_VIEWPORT = TEXT_MAX - TEXT_TOP - TEXT_BOTTOM

export type Sample = { unwrapped_width: number, wrapped_height: number, line_height: number }
export type Input = {
	width: number,
	sample: Sample?,
	trailing_width: number,
	control_corner: number,
	header_height: number,
	header_gap: number,
	expanded: boolean,
	cargo: boolean,
	asking: boolean,
	dictating: boolean,
	multiline: boolean,
	-- Whether a control stands at the start of the line (the attach button); nil is yes. Without one the text takes its place.
	leading: boolean?,
}
export type Controls = {
	leading: { left: number, bottom: number, height: number },
	trailing: { right: number, bottom: number, height: number },
	voice: { left: number, right: number, bottom: number },
}
export type Geometry = {
	width: number,
	mode: "compact" | "expanded",
	expanded: boolean,
	next_text_expanded: boolean,
	natural_height: number,
	height: number,
	header_height: number,
	tray_inset: number,
	line_height: number,
	compact_inset: number,
	compact_text: { left: number, right: number },
	text: { left: number, right: number, width: number, top: number, height: number },
	controls: Controls,
}

function M.measurement(width: number)
	return { left = TEXT_OPEN_SIDE, width = math.max(0, width - M.BORDER * 2 - TEXT_OPEN_SIDE * 2) }
end

function M.estimate(text: string, line_height: number): Sample?
	local need = M.capped_lines(line_height)
	local lines, at = 1, 1
	while lines < need do
		local newline = string.find(text, "\n", at, true)
		if newline == nil then
			return nil
		end
		lines += 1
		at = newline + 1
	end
	return M.estimate_lines(lines, line_height)
end

function M.capped_lines(line_height: number): number
	return math.ceil((TEXT_MAX - TEXT_TOP - TEXT_BOTTOM) / math.max(1, line_height))
end

function M.estimate_lines(lines: number, line_height: number): Sample?
	local need = M.capped_lines(line_height)
	if lines < need then
		return nil
	end
	return { unwrapped_width = 0, wrapped_height = need * line_height, line_height = line_height }
end

local UNBOUND = { width = true, natural_height = true }
local function same_fields(a: any, b: any): boolean
	if type(a) ~= "table" or type(b) ~= "table" then
		return a == b
	end
	for key, value in a do
		if not UNBOUND[key] and not same_fields(value, b[key]) then
			return false
		end
	end
	for key in b do
		if not UNBOUND[key] and a[key] == nil then
			return false
		end
	end
	return true
end
function M.same_target(a: Geometry, b: Geometry): boolean
	return same_fields(a, b)
end

local function chrome_of(control_corner: number)
	-- A round control sits in a round corner, concentric; a tighter corner than that leaves them no nearer the edge than
	-- on the single line, so opening the box moves them nothing sideways.
	local inset = math.max(INSET_LINE, control_corner - CONTROL / 2)
	return {
		inset = inset,
		tray_inset = inset + M.BORDER,
		actions_height = math.max(ACTIONS, inset + CONTROL + ACTIONS_OVER),
	}
end

function M.calculate(p: Input, previous_text_expanded: boolean): Geometry
	local chrome = chrome_of(p.control_corner)
	local tail = if p.trailing_width > 0 then p.trailing_width else CONTROL * 2 + TEXT_SIDE
	local lead = p.leading ~= false
	-- With nothing at its start, the line's text begins where an opened box's does, so opening it moves nothing sideways.
	local line_left = if lead then INSET_LINE + CONTROL + TEXT_SIDE else TEXT_OPEN_SIDE
	local line_right = TEXT_SIDE + tail + INSET_LINE
	local room = p.width - M.BORDER * 2 - line_left - line_right
	local forced = p.expanded or p.cargo or p.asking or p.dictating
	local next_text_expanded = previous_text_expanded
	local expanded = forced
	if not forced and p.width > 0 then
		if p.multiline then
			expanded = true
		elseif p.sample == nil then
			expanded = previous_text_expanded
		elseif previous_text_expanded then
			expanded = p.sample.unwrapped_width > room - HYSTERESIS
		else
			expanded = p.sample.unwrapped_width > room
		end
		next_text_expanded = expanded
	end
	local head = if p.cargo or p.asking then math.max(0, p.header_height) else 0
	local line_height = if p.sample then math.max(1, p.sample.line_height) else LINE
	local compact_line = math.clamp(math.max(LINE, line_height), LINE, ONE_LINE)
	local natural_text = if p.sample then math.max(p.sample.wrapped_height, p.sample.line_height) else LINE
	local natural_box = natural_text + TEXT_TOP + TEXT_BOTTOM
	-- Under a question or an approval the words are an aside to it: a line, growing as they're typed, not an empty page.
	local box = math.clamp(natural_box, if p.asking then LINE + TEXT_TOP + TEXT_BOTTOM else TEXT_MIN, TEXT_MAX)
	local head_adjustment = if head > 0 then head + p.header_gap - TEXT_TOP else 0
	local height = if expanded then box + head_adjustment + chrome.actions_height + M.BORDER * 2 else ONE_LINE + M.BORDER * 2
	local natural_height = if expanded then natural_box + head_adjustment + chrome.actions_height + M.BORDER * 2 else height
	local left = if expanded then TEXT_OPEN_SIDE else line_left
	local right = if expanded then TEXT_OPEN_SIDE else line_right
	local inset = if expanded then chrome.inset else INSET_LINE
	return {
		width = math.max(0, p.width),
		mode = if expanded then "expanded" else "compact",
		expanded = expanded,
		next_text_expanded = next_text_expanded,
		natural_height = natural_height,
		height = height,
		header_height = head,
		tray_inset = chrome.tray_inset,
		line_height = line_height,
		compact_inset = INSET_LINE,
		compact_text = { left = line_left, right = line_right },
		text = {
			left = left,
			right = right,
			width = math.max(0, p.width - M.BORDER * 2 - left - right),
			top = if expanded then (if head > 0 then head + p.header_gap else TEXT_TOP) else (ONE_LINE - compact_line) / 2,
			height = if expanded then box - TEXT_TOP - TEXT_BOTTOM else compact_line,
		},
		controls = {
			leading = { left = inset, bottom = inset, height = if lead then CONTROL else 0 },
			trailing = { right = inset, bottom = inset - 2, height = 32 },
			voice = {
				left = if lead then inset + CONTROL + TEXT_SIDE else inset,
				right = inset + CONTROL * 2 + TEXT_SIDE * 2,
				bottom = inset,
			},
		},
	}
end

return M
