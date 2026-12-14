-- One of the person's agents mentioned in a message: `[Maya](wavex-agent:<id>)` in the words, a chip in the field and in the conversation, and, under the words as they go out, a few lines that tell the agent receiving them whom the person means and how to give that agent work (the Wavex `assign_task` tool, the way agents hand each other tasks). Those lines are for the agent: the person's own conversation leaves them out (`strip`) and shows the chip.

-- ds/agent_card only for a chip's figure, loaded then: the words alone (`strip`, `plain`) need nothing of the drawing, and screens/chat/export loads them on its own.
local card: any = nil
local function AgentCard(): any
	if card == nil then
		card = require("@self/agent_card")
	end
	return card
end

local M = {}

M.SCHEME = "wavex-agent:"
M.HEADER = "Wavex agents the person mentions (each another of their agents; to give one work, call the Wavex assign_task tool with its id as `agent`):"

export type Agent = { id: string, name: string, role: string?, device: string?, image: string?, emoji: string?, hue: string? }

function M.valid(id: string): boolean
	return #id > 0 and #id <= 128 and string.match(id, "^[%w_%-]+$") ~= nil
end

local function label_of(name: string): string
	local one = string.match((string.gsub(name, "%s+", " ")), "^%s*(.-)%s*$") or ""
	return (string.gsub(one, "[\\%[%]`]", function(c: string): string
		return "\\" .. c
	end))
end

-- The words a chip of agent `id` goes out as.
function M.link(name: string, id: string): string?
	if not M.valid(id) or name == "" then
		return nil
	end
	return `[{label_of(name)}]({M.SCHEME}{id})`
end

-- The agent a link names, or nil.
function M.id_of(target: string?): string?
	if type(target) ~= "string" then
		return nil
	end
	local id = string.match(target, "^wavex%-agent:([%w_%-]+)$")
	return id
end

-- The ids of the agents `text` mentions, each once, in the order they come.
function M.ids(text: string): { string }
	local out: { string } = {}
	local seen: { [string]: boolean } = {}
	for id in string.gmatch(text, "%]%(wavex%-agent:([%w_%-]+)%)") do
		if not seen[id] then
			seen[id] = true
			table.insert(out, id)
		end
	end
	return out
end

-- `text` with the lines for the agent receiving it under it, one for each agent it mentions that `known` knows (nil: not one of the person's agents, left as it is).
function M.refer(text: string, known: (id: string) -> Agent?): string
	local lines: { string } = {}
	for _, id in M.ids(text) do
		local a = known(id)
		if a then
			local said = { `id {id}` }
			if a.role and a.role ~= "" then
				table.insert(said, `role {a.role}`)
			end
			if a.device and a.device ~= "" then
				table.insert(said, `on {a.device}`)
			end
			table.insert(lines, `- {M.link(a.name, id) or a.name}: {table.concat(said, ", ")}`)
		end
	end
	if #lines == 0 then
		return text
	end
	return `{text}\n\n{M.HEADER}\n{table.concat(lines, "\n")}`
end

-- `text` without the lines `refer` put under it: what the person wrote, as they see it.
function M.strip(text: string): string
	if not string.find(text, M.HEADER, 1, true) then
		return text
	end
	local marker = `\n\n{M.HEADER}\n`
	local at: number? = nil
	local from = 1
	while true do
		local s = string.find(text, marker, from, true)
		if not s then
			break
		end
		at = s
		from = s + 1
	end
	if not at then
		return text
	end
	local head = string.sub(text, 1, at - 1)
	local rest = string.sub(text, at + #marker)
	-- Its lines, then whatever came after them.
	local after = ""
	local pos = 1
	while pos <= #rest do
		local nl = string.find(rest, "\n", pos, true)
		local line = string.sub(rest, pos, (nl or (#rest + 1)) - 1)
		if string.sub(line, 1, 2) ~= "- " then
			after = string.sub(rest, pos)
			break
		end
		if not nl then
			break
		end
		pos = nl + 1
	end
	if after == "" then
		return head
	end
	return head .. "\n" .. after
end

-- What the person wrote, as words to type again (Reuse): without the lines for the agent, each chip's link as `@Name`.
function M.plain(text: string): string
	local said = M.strip(text)
	return (string.gsub(said, "%[([^%]]*)%]%(wavex%-agent:[%w_%-]+%)", function(label: string): string
		return "@" .. (string.gsub(label, "\\(.)", "%1"))
	end))
end

-- Who the app says an agent is, and how it opens one: set by the app (screens/chat/agent_refs), for ds's chips.
M.app = {} :: { known: ((id: string) -> Agent?)?, open: ((id: string) -> boolean)? }

function M.known(id: string): Agent?
	local k = M.app.known
	return if k then k(id) else nil
end

function M.open(id: string): boolean
	local o = M.app.open
	return if o then o(id) else false
end

-- The agent's figure (ds/agent_card's own drawing) as SVG markup, `s` across: for a chip's icon in a line of text, where no element can stand.
local function n(v: number): string
	return string.format("%.2f", v)
end

local function figure_svg(seed: string, hue: string?, is_dark: boolean, shape: number?): string?
	local s = 20
	local defs: { string } = {}
	local body: { string } = {}
	local open_groups = 0
	local uid = 0
	local function next_id(kind: string): string
		uid += 1
		return `{kind}{uid}`
	end
	local function paint(p: any): string
		if type(p) == "table" and p.__gradient then
			local g = p.__gradient
			local id = next_id("g")
			table.insert(defs, `<linearGradient id="{id}" gradientUnits="userSpaceOnUse" x1="{n(g[1])}" y1="{n(g[2])}" x2="{n(g[3])}" y2="{n(g[4])}"><stop offset="0" stop-color="{g[5][1]}"/><stop offset="1" stop-color="{g[5][#g[5]]}"/></linearGradient>`)
			return `url(#{id})`
		end
		return tostring(p)
	end
	local function colour(attr: string, p: any): string
		local v = paint(p)
		local rgb, a = string.match(v, "^(#%x%x%x%x%x%x)(%x%x)$")
		if rgb and a then
			return `{attr}="{rgb}" {attr}-opacity="{n((tonumber(a, 16) :: number) / 255)}"`
		end
		return `{attr}="{v}"`
	end
	local function path(): any
		local d: { string } = {}
		local p: any = { __d = d }
		function p.move(self: any, x: number, y: number): any
			table.insert(d, `M{n(x)} {n(y)}`)
			return self
		end
		function p.line(self: any, x: number, y: number): any
			table.insert(d, `L{n(x)} {n(y)}`)
			return self
		end
		function p.cubic(self: any, a: number, b: number, c: number, e: number, f: number, g: number): any
			table.insert(d, `C{n(a)} {n(b)} {n(c)} {n(e)} {n(f)} {n(g)}`)
			return self
		end
		function p.quad(self: any, a: number, b: number, c: number, e: number): any
			table.insert(d, `Q{n(a)} {n(b)} {n(c)} {n(e)}`)
			return self
		end
		function p.close(self: any): any
			table.insert(d, "Z")
			return self
		end
		function p.ellipse(self: any, x: number, y: number, w: number, h: number): any
			local rx, ry = w / 2, h / 2
			table.insert(d, `M{n(x)} {n(y + ry)}A{n(rx)} {n(ry)} 0 1 0 {n(x + w)} {n(y + ry)}A{n(rx)} {n(ry)} 0 1 0 {n(x)} {n(y + ry)}Z`)
			return self
		end
		function p.rect(self: any, x: number, y: number, w: number, h: number, r: number?): any
			local q = math.min(r or 0, w / 2, h / 2)
			if q <= 0 then
				table.insert(d, `M{n(x)} {n(y)}H{n(x + w)}V{n(y + h)}H{n(x)}Z`)
			else
				table.insert(d, `M{n(x + q)} {n(y)}H{n(x + w - q)}A{n(q)} {n(q)} 0 0 1 {n(x + w)} {n(y + q)}V{n(y + h - q)}A{n(q)} {n(q)} 0 0 1 {n(x + w - q)} {n(y + h)}H{n(x + q)}A{n(q)} {n(q)} 0 0 1 {n(x)} {n(y + h - q)}V{n(y + q)}A{n(q)} {n(q)} 0 0 1 {n(x + q)} {n(y)}Z`)
			end
			return self
		end
		return p
	end
	local function d_of(p: any): string
		return table.concat(p.__d, "")
	end
	local function cap(opts: any): string
		return if type(opts) == "table" and opts.cap then ` stroke-linecap="{opts.cap}"` else ""
	end
	local c: any = {}
	function c.clip(_self: any, p: any)
		local id = next_id("c")
		table.insert(defs, `<clipPath id="{id}"><path d="{d_of(p)}"/></clipPath>`)
		table.insert(body, `<g clip-path="url(#{id})">`)
		open_groups += 1
	end
	function c.restore(_self: any)
		for _ = 1, open_groups do
			table.insert(body, "</g>")
		end
		open_groups = 0
	end
	function c.rect(_self: any, x: number, y: number, w: number, h: number, p: any, r: number?)
		local rr = if r then ` rx="{n(r)}"` else ""
		table.insert(body, `<rect x="{n(x)}" y="{n(y)}" width="{n(w)}" height="{n(h)}"{rr} {colour("fill", p)}/>`)
	end
	function c.fill(_self: any, p: any, pt: any)
		table.insert(body, `<path d="{d_of(p)}" {colour("fill", pt)}/>`)
	end
	function c.circle(_self: any, x: number, y: number, r: number, p: any)
		table.insert(body, `<circle cx="{n(x)}" cy="{n(y)}" r="{n(r)}" {colour("fill", p)}/>`)
	end
	function c.line(_self: any, x1: number, y1: number, x2: number, y2: number, p: any, w: number, opts: any)
		table.insert(body, `<line x1="{n(x1)}" y1="{n(y1)}" x2="{n(x2)}" y2="{n(y2)}" {colour("stroke", p)} stroke-width="{n(w)}"{cap(opts)}/>`)
	end
	function c.stroke(_self: any, p: any, pt: any, w: number, opts: any)
		table.insert(body, `<path d="{d_of(p)}" fill="none" {colour("stroke", pt)} stroke-width="{n(w)}"{cap(opts)}/>`)
	end
	-- The figure is drawn with `ui.path` and `ui.linear`: for the length of one drawing, in a world of its own where they write markup (the drawing's own world given back after, whatever happens).
	local draw = AgentCard().draw_figure
	local fenv = (getfenv :: any)
	local senv = (setfenv :: any)
	if type(fenv) ~= "function" or type(senv) ~= "function" then
		return nil
	end
	local own = fenv(draw)
	local fake_ui = setmetatable({
		path = path,
		linear = function(x1: number, y1: number, x2: number, y2: number, stops: { string }): any
			return { __gradient = { x1, y1, x2, y2, stops } }
		end,
	}, { __index = ui })
	local world = setmetatable({ ui = fake_ui }, { __index = own })
	local ok = pcall(function()
		senv(draw, world)
		draw(c, s, seed, hue, nil, is_dark, shape)
	end)
	pcall(senv, draw, own)
	if not ok then
		return nil
	end
	c.restore(c)
	return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {s} {s}"><defs>{table.concat(defs, "")}</defs>{table.concat(body, "")}</svg>`
end

local drawn: { [string]: string | false } = {}

-- A chip's icon for agent `a`: its own picture, else its figure; nil for one shown by its emoji (in its words) or not drawn.
function M.icon(a: Agent, is_dark: boolean): { [string]: any }?
	if a.image and a.image ~= "" then
		return { src = a.image, size = 14, gap = 4 }
	end
	if a.emoji and a.emoji ~= "" then
		return nil
	end
	local shape = AgentCard().figures:peek()[a.id]
	local key = `{a.id}|{a.hue or ""}|{if is_dark then 1 else 0}|{shape or ""}`
	local svg = drawn[key]
	if svg == nil then
		svg = figure_svg(a.id, a.hue, is_dark, shape) or false
		drawn[key] = svg
	end
	if not svg then
		return nil
	end
	return { code = svg, size = 14, gap = 4 }
end

return M
