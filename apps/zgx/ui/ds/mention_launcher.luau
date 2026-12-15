-- The list a mention's trigger opens in the composer (`@`, `/`, `$`): one quiet list, its groups under small headings, a row of one fixed height for each thing (its sign or face, its name with what the query took in it, a grey word on where it is), keyboard hints below the results.
local Kbd = require("@self/kbd")
local Icon = require("@self/icon")
local FileIcon = require("@self/file_icons")
local Menu = require("@self/menu")
local Skeleton = require("@self/skeleton")
local tokens = require("@self/mention_tokens")
local locale = require("@self/locale")

local M = {}

-- Rows shown at most before it scrolls, the height of each, and how far its rows' signs stand in from its edge.
M.ROWS, M.ROW, M.INSET = 8, 32, 12
local WIDTH, LEAST = 380, 240
-- Characters a row's grey word keeps before its middle gives way.
local DETAIL = 34

function M.width(): number
	local margin = (ui.theme.get("space.4") :: number?) or 16
	local window = (ui :: any).window
	local state = if type(window) == "table" or type(window) == "userdata" then window.size else nil
	local ok, v = pcall(function(): any
		return if state ~= nil then state:get() else nil
	end)
	local w = if ok and type(v) == "table" and type(v.width) == "number" then v.width else 0
	if w <= 1 then
		return WIDTH
	end
	return math.max(LEAST, math.min(WIDTH, w - 2 * margin))
end

export type Section = { id: string, label: any }
-- A line of the list: a group's heading, a row for item `i` of those shown, or a group still looking.
export type Entry = { heading: string?, label: any?, first: boolean?, item: any?, i: number?, loading: string? }

-- The lines for `items` (in their groups' order), with a heading over each group where there is more than one, and a looking row for a group that has none yet.
function M.arrange(items: { any }, sections: { Section }, loading: { [string]: boolean }): { Entry }
	local out: { Entry } = {}
	local titled = #sections > 1
	local by: { [string]: { Entry } } = {}
	local rank: { [string]: number } = {}
	local seen = 0
	for i, item in items do
		local id = item.section or ""
		if by[id] == nil then
			seen += 1
			rank[id] = seen
		end
		by[id] = by[id] or {}
		table.insert(by[id], { item = item, i = i })
	end
	-- The groups in the order their rows come; one without rows keeps its place after the group before it.
	local keyed: { { s: Section, key: number, at: number } } = {}
	local prev = 0
	for at, s in sections do
		local key = rank[s.id] or (prev + 0.001)
		prev = key
		table.insert(keyed, { s = s, key = key, at = at })
	end
	table.sort(keyed, function(a, b): boolean
		if a.key ~= b.key then
			return a.key < b.key
		end
		return a.at < b.at
	end)
	for _, k in keyed do
		local s = k.s
		local rows = by[s.id]
		local looking = loading[s.id] == true and rows == nil
		if rows or looking then
			if titled then
				local label: any = s.label
				local words = if type(label) == "string" then label elseif label ~= nil then tostring(label:get()) else ""
				table.insert(out, { heading = s.id, label = words, first = #out == 0 })
			end
			if rows then
				for _, e in rows do
					table.insert(out, e)
				end
			else
				table.insert(out, { loading = s.id })
			end
		end
	end
	return out
end

-- The text nodes of `label` from byte `from` to `to`, what `spans` took in it set in a heavier weight.
local function pieces(label: string, from: number, to: number, spans: { tokens.Span }): { Node }
	local out: { Node } = {}
	-- Where something was typed, what it took stands out by weight and the rest steps back a shade.
	local searched = #spans > 0
	local function add(a: number, b: number, bold: boolean)
		if a > b then
			return
		end
		table.insert(out, ui.span {
			string.sub(label, a, b),
			literal = true,
			weight = if bold then "$font.weight.semibold" :: any else nil,
			color = if searched and not bold then "$text.secondary" :: any else nil,
		})
	end
	local at = from
	for _, s in spans do
		local a, b = math.max(s[1], from), math.min(s[2], to)
		-- Whole characters only.
		while b < to and (string.byte(label, b + 1) or 0) >= 0x80 and (string.byte(label, b + 1) or 0) < 0xC0 do
			b += 1
		end
		if a <= b and a >= at then
			add(at, a - 1, false)
			add(a, b, true)
			at = b + 1
		end
	end
	add(at, to, false)
	return out
end

local function extension(label: string): number?
	local at = string.match(label, "^.+()%.[%w_%-]+$")
	if at and #label - at < 12 then
		return at
	end
	return nil
end

-- A row's name, what `query` took in it heavier; a file's extension kept whole as its name gives way.
local function name(label: string, query: string, keep_ext: boolean): Node
	local _, spans = tokens.match(label, query)
	local function rich(from: number, to: number, cut: boolean): Node
		local r: { [any]: any } = { text_size = "$font.size.md", color = "$text.primary" }
		if cut then
			r.shrink = 1
			r.min_w = 0
			r.truncate = true
		else
			r.shrink = 0
		end
		for _, n in pieces(label, from, to, spans) do
			table.insert(r, n)
		end
		return ui.rich(r)
	end
	local at = if keep_ext then extension(label) else nil
	if not at then
		return rich(1, #label, true)
	end
	return ui.row {
		shrink = 1,
		min_w = 0,
		items = "baseline",
		rich(1, at - 1, true),
		rich(at, #label, false),
	}
end

-- What kind of thing a row is, at a glance: its face where `face` draws one (an agent's, by the app's own picture of it), a file's own icon, a sign for the rest.
local function lead(item: any, face: ((item: any) -> Node?)?): Node
	local inner: Node? = if face then face(item) else nil
	if inner == nil then
		inner = if item.file or item.dir or item.file_icon
			then FileIcon { name = item.file_icon or item.label, dir = item.dir, size = 16 }
			else ui.div { color = "$text.secondary", Icon { name = item.icon or "paperclip", size = 16 } }
	end
	return ui.div { w = 20, h = 20, shrink = 0, items = "center", justify = "center", inner }
end

export type Props = {
	token: any,
	entries: any,
	active: State<number>,
	offset: State<number>?,
	height: () -> number,
	empty: () -> string?,
	choose: (item: any) -> (),
	-- A row's face, 20 points across, where it has one (nil: its sign).
	face: ((item: any) -> Node?)?,
}

function M.Panel(props: Props): Node
	local function query(): string
		local t = props.token:get()
		return if t then t.query else ""
	end
	local function row(item: any, i: number): Node
		local function lit(): boolean
			return props.active:get() == i
		end
		local words: { [any]: any } = { grow = 1, min_w = 0, gap = "$space.2", items = "baseline" }
		table.insert(words, ui.row { shrink = 1, min_w = 0, name(item.label, query(), item.file == true or item.dir == true or item.file_icon ~= nil) })
		if item.detail and item.detail ~= "" then
			table.insert(words, ui.text {
				tokens.middle(item.detail, DETAIL),
				literal = true,
				shrink = 100,
				min_w = 0,
				truncate = true,
				text_size = "$font.size.sm",
				color = "$text.tertiary",
			})
		end
		return ui.button {
			id = `mention-{i}`,
			role = "option",
			selected = lit,
			label = item.label,
			h = M.ROW,
			w_full = true,
			shrink = 0,
			px = "$space.2",
			gap = "$space.2",
			items = "center",
			rounded = Menu.row_radius(),
			bg = function(): string
				return if lit() then "$hover" else "#00000000"
			end,
			hover = {},
			active = { bg = "$pressed" },
			focus = { outline = 0, border = 0 },
			focus_on_press = false,
			cursor = "pointer",
			on_hover = function(inside: boolean)
				if inside then
					props.active:set(i)
				end
			end,
			on_click = function()
				props.choose(item)
			end,
			lead(item, props.face),
			ui.row(words),
			if item.side
				then ui.text {
					item.side,
					literal = true,
					shrink = 0,
					tabular = true,
					text_size = "$font.size.xs",
					color = "$text.tertiary",
				}
				else nil,
		}
	end
	local function looking(id: string): Node
		return ui.row {
			id = "mention-loading",
			h = M.ROW,
			w_full = true,
			shrink = 0,
			px = "$space.2",
			gap = "$space.2",
			items = "center",
			label = locale.t("ds.mention_launcher.loading"),
			Skeleton.Bar { w = 16, h = 16, rounded = "$radius.sm" },
			Skeleton.Bar { w = 140, h = 8 },
		}
	end
	local lines = ui.each(props.entries, function(entry: Entry): Node
		if entry.heading then
			return Menu.Heading { entry.label or "", first = entry.first }
		elseif entry.loading then
			return looking(entry.loading)
		end
		return row(entry.item, entry.i :: number)
	end, {
		key = function(entry: Entry): string
			if entry.heading then
				return `h:{entry.heading}`
			elseif entry.loading then
				return `l:{entry.loading}`
			end
			return `r:{entry.i}:{entry.item.section or ""}:{entry.item.value}`
		end,
		gap = "$wavex.list.gap",
	})
	return ui.column {
		id = "mention-launcher",
		focus_on_press = false,
		w_full = true,
		gap = 0,
		Menu.List {
			id = "mention-list",
			before = {
				ui.show(function(): boolean
					return props.empty() ~= nil
				end, ui.row {
					id = "mention-empty",
					h = M.ROW,
					w_full = true,
					px = "$space.2",
					items = "center",
					ui.text {
						function(): string
							return props.empty() or ""
						end,
						literal = true,
						truncate = true,
						text_size = "$font.size.sm",
						color = "$text.tertiary",
					},
				}),
			},
			lines = lines,
			h = function(): number
				return if props.empty() ~= nil then 0 else props.height()
			end,
			offset = props.offset,
			role = "listbox",
			label = locale.t("ds.mention_launcher.results_label"),
		},
		ui.row {
			id = "mention-keys", w_full = true, h = 32, px = "$space.2", shrink = 0,
			items = "center", gap = "$space.1", pointer_events = "none",
			ui.show(function() return props.empty() == nil and props.entries:get()[1] ~= nil end, function()
				return ui.row {
					items = "center", gap = "$space.1",
					Kbd { keys = "enter" },
					ui.text { locale.t("ds.mention_launcher.insert"), color = "$text.secondary", text_size = "$font.size.xs" },
					ui.show(function() return M.width() >= 320 end, function()
						return ui.row {
							pl = "$space.3", gap = "$space.1", items = "center",
							Kbd { keys = "up" }, Kbd { keys = "down" },
							ui.text { locale.t("ds.command_palette.navigate"), color = "$text.tertiary", text_size = "$font.size.xs" },
						}
					end),
				}
			end),
			ui.div { grow = 1 },
			Kbd { text = "esc" },
			ui.text { locale.t("ds.command_palette.close"), color = "$text.tertiary", text_size = "$font.size.xs" },
		},
	}
end

return M
