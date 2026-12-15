local Menu = require("@self/menu")
local Launcher = require("@self/mention_launcher")

local M = {}

local tokens = require("@self/mention_tokens")
local ComposerAtoms = require("@self/composer_atoms")
local Draft = require("@self/draft_text")
local locale = require("@self/locale")

export type Trigger = tokens.Trigger
export type Item = tokens.Item
export type Sources = tokens.Sources
export type Token = tokens.Token

M.token = tokens.token
M.pick = tokens.pick
M.filter = tokens.filter
M.short = tokens.short
M.highlight = tokens.highlight

export type Use = {
	field: any,
	value: State<string>,
	atoms: State<{ ComposerAtoms.AtomEntry }>?,
	sources: any,
	titles: { [string]: string }?,
	empty: { [string]: string }?,
	on_choose: ((item: Item, trigger: Trigger, token: string) -> ())?,
	-- Told the mention being typed at the caret (nil once there is none): what a search for it should look for.
	on_token: ((token: Token?) -> ())?,
	enabled: ((trigger: Trigger) -> boolean)?,
	in_view: (() -> boolean)?,
	-- How far the text's top stands below the card's.
	lift: (() -> number)?,
	key: (() -> any)?,
	sections: { [string]: { Launcher.Section } }?,
	-- A row's face where it has one (an agent's), drawn by the app.
	face: ((item: Item) -> Node?)?,
}

-- Rows a group shows before anything is typed, and once something is.
local EACH_IDLE, EACH_TYPED = 5, 12

-- Where `byte` (from 0) of the editor `el` shows, from its top left: found through where clicks land, as the editor tells nothing else of its layout.
local function point_of(el: any, byte: number, line_h: number): (number?, number?)
	local ex, ey, ew, eh = el.x, el.y, el.width, el.height
	if type(ex) ~= "number" or type(ey) ~= "number" or type(ew) ~= "number" or type(eh) ~= "number" or ew <= 0 then
		return nil, nil
	end
	local function at(x: number, y: number): number?
		local ok, o = pcall(ui.editor.offset_at, el, x, y)
		return if ok and type(o) == "number" then o else nil
	end
	local lines = math.max(1, math.floor(eh / line_h + 0.5))
	local lo, hi, line = 1, lines, 1
	while lo <= hi do
		local mid = (lo + hi) // 2
		local o = at(ex + 0.5, ey + (mid - 0.5) * line_h)
		if o == nil then
			return nil, nil
		end
		if o <= byte then
			line = mid
			lo = mid + 1
		else
			hi = mid - 1
		end
	end
	local y = ey + (line - 0.5) * line_h
	local l, r = ex, ex + ew
	for _ = 1, 14 do
		local m = (l + r) / 2
		local o = at(m, y)
		if o ~= nil and o >= byte then
			r = m
		else
			l = m
		end
	end
	return r - ex, (line - 1) * line_h
end

function M.use(opts: Use)
	local function sources(): any
		local given: any = opts.sources
		if type(given) == "userdata" then
			return given:get()
		end
		return given or {}
	end
	local caret = ui.use_state(0)
	local focused = ui.use_state(false)
	local dismissed = ui.use_state({} :: { [any]: number })
	local was_text: string? = nil
	local function key_now(): any
		return if opts.key then opts.key() else ""
	end
	local function away_from(): number
		return dismissed:get()[key_now()] or -1
	end
	local function dismiss(key: any, from: number?)
		local all = dismissed:peek()
		if from ~= nil then
			was_text = opts.value:peek()
		end
		if all[key] ~= from then
			local next = table.clone(all)
			next[key] = from
			dismissed:set(next)
		end
	end
	local active = ui.use_state(1)
	local token = ui.computed(function(): Token?
		local t = Draft.token(opts.value, caret:get())
		if t and opts.enabled and not opts.enabled(t.trigger) then
			return nil
		end
		if t and opts.atoms and ComposerAtoms.touches_atom(opts.value:peek(), ComposerAtoms.live(opts.atoms), t.from, t.to) then
			return nil
		end
		return t
	end)
	if opts.on_token then
		local tell = opts.on_token
		local said = ""
		ui.effect(function()
			local t = token:get()
			local now = if t then `{t.trigger}{t.from}:{t.query}` else ""
			if now ~= said then
				said = now
				tell(t)
			end
		end)
	end
	local function title(trigger: string): string
		local titles = opts.titles or {}
		return titles[trigger]
			or locale.s(if trigger == "@" then "ds.composer_mentions.files" elseif trigger == "/" then "ds.composer_mentions.commands" else "ds.composer_mentions.skills")
	end
	-- The groups the list of `t`'s trigger falls into, in order: its own, or one named for the trigger.
	local function sections_of(t: Token?): { Launcher.Section }
		local own = if t and opts.sections then opts.sections[t.trigger] else nil
		if own and #own > 0 then
			return own
		end
		return { { id = "", label = if t then title(t.trigger) else "" } }
	end
	local shown = ui.computed(function(): { Item }
		local t = token:get()
		if not t then
			return {}
		end
		local secs = sections_of(t)
		local all = sources()[t.trigger] or {}
		local by: { [string]: { Item } } = {}
		local known: { [string]: boolean } = {}
		for _, s in secs do
			known[s.id] = true
		end
		for _, item in all do
			local id = (item :: any).section or ""
			if not known[id] then
				id = secs[1].id
			end
			by[id] = by[id] or {}
			table.insert(by[id], item)
		end
		local each = if #secs > 1 then (if t.query == "" then EACH_IDLE else EACH_TYPED) else math.huge
		-- Each group's hits, best first; once something is typed the group with the best hit comes first, so the marked row is the one the words name best (ties keep the groups' own order).
		local groups: { { s: Launcher.Section, hits: { Item }, best: number, at: number } } = {}
		for at, s in secs do
			local hits = M.filter(by[s.id] or {}, t.query)
			local best = if t.query ~= "" and hits[1] then tokens.score(hits[1], t.query) or 0 else 0
			table.insert(groups, { s = s, hits = hits, best = best, at = at })
		end
		if t.query ~= "" then
			table.sort(groups, function(a, b): boolean
				if a.best ~= b.best then
					return a.best > b.best
				end
				return a.at < b.at
			end)
		end
		local out: { Item } = {}
		for _, g in groups do
			for n, item in g.hits do
				if n > each then
					break
				end
				local row = table.clone(item) :: any
				row.section = g.s.id
				table.insert(out, row)
			end
		end
		return out
	end)
	-- The groups still looking for theirs: the whole list where its source hasn't answered.
	local function loading(): { [string]: boolean }
		local t = token:get()
		if not t then
			return {}
		end
		local src = sources()
		if src[t.trigger] == nil then
			return { [sections_of(t)[1].id] = true }
		end
		local said = if type(src.loading) == "table" then src.loading[t.trigger] else nil
		return if type(said) == "table" then said else {}
	end
	local entries = ui.computed(function(): { Launcher.Entry }
		local t = token:get()
		return Launcher.arrange(shown:get(), sections_of(t), loading())
	end)
	local function empty(): string?
		local t = token:get()
		if not t or #entries:get() > 0 then
			return nil
		end
		local says = opts.empty or {}
		local what = says[t.trigger]
		if t.query ~= "" then
			-- Something was typed and nothing answers it: say so, rather than the list vanishing as if the trigger had not been seen.
			if what == nil and t.trigger == "@" and opts.sections and opts.sections["@"] then
				return locale.s("ds.composer_mentions.nothing_matches", { query = t.query })
			end
			local kind = what or locale.s(
				if t.trigger == "@" then "ds.composer_mentions.what.files"
				elseif t.trigger == "/" then "ds.composer_mentions.what.commands"
				else "ds.composer_mentions.what.skills"
			)
			return locale.s("ds.composer_mentions.none_matching", { what = kind })
		end
		if what == nil and t.trigger == "@" and opts.sections and opts.sections["@"] then
			return locale.s("ds.mention_launcher.empty.all")
		end
		what = what
			or locale.s(
				if t.trigger == "@" then "ds.composer_mentions.what.files"
				elseif t.trigger == "/" then "ds.composer_mentions.what.commands"
				else "ds.composer_mentions.what.skills"
			)
		return locale.s("ds.composer_mentions.none_available", { what = what })
	end
	local function live(): boolean
		if not focused:get() or ui.window.active:get() == false then
			return false
		end
		return not opts.in_view or opts.in_view()
	end
	local function live_now(): boolean
		if not focused:peek() or ui.window.active:peek() == false then
			return false
		end
		return not opts.in_view or opts.in_view()
	end
	local away = 0
	ui.effect(function()
		if ui.window.active:get() == false then
			away += 1
		end
	end)

	-- Where the menu stands: at the mention's first character, found once it is laid out, and kept there while its word is typed.
	local place = ui.use_state({ from = -1, x = 0, y = 0 })
	local function line_h(): number
		local v = ui.theme.get("wavex.composer.line")
		return if type(v) == "number" then v else 22
	end
	local function settle_place()
		local t = token:peek()
		local el = opts.field:peek()
		if not t or not el then
			return
		end
		local x, y = point_of(el, t.from, line_h())
		local was = place:peek()
		local nx, ny = x or 0, y or 0
		if was.from ~= t.from or math.abs(was.x - nx) >= 0.5 or math.abs(was.y - ny) >= 0.5 then
			place:set({ from = t.from, x = nx, y = ny })
		end
	end
	ui.effect(function()
		local t = token:get()
		if t then
			ui.after(0, settle_place)
		end
	end)

	local function open(): boolean
		local t = token:get()
		if t == nil or away_from() == t.from or not live() or place:get().from ~= t.from then
			return false
		end
		-- Open with nothing to show too: the list then says why (nothing available, nothing matching), and Escape puts it away.
		return true
	end
	local offset = ui.use_state(0)
	local function shape(list: { Launcher.Entry }): { string }
		local lines = {}
		for _, e in list do
			table.insert(lines, if e.heading then "heading" else "row")
		end
		return lines
	end
	local function reveal(i: number)
		local list = entries:peek()
		for n, e in list do
			if e.i == i then
				Menu.reveal(offset, shape(list), n, Launcher.ROWS, Launcher.ROW)
				return
			end
		end
	end
	-- File search and roster changes can reorder a list while a key is held.
	-- Keep the user's choice by identity until the query or the choice changes.
	local picked: any = nil
	local function mark(i: number)
		local row = shown:peek()[i] :: any
		picked = if row then { section = row.section, value = row.value, index = i } else nil
		active:set(i)
		reveal(i)
	end
	ui.effect(function()
		token:get()
		picked = nil
		active:set(1)
		offset:set(0)
	end)
	ui.effect(function()
		local list = shown:get()
		if not picked or active:peek() ~= picked.index then
			picked = nil
			return
		end
		for i, row in list do
			if (row :: any).section == picked.section and row.value == picked.value then
				picked.index = i
				active:set(i)
				reveal(i)
				return
			end
		end
		picked = nil
		active:set(1)
		offset:set(0)
	end)
	-- Its height: the tallest it was since the mention began, so that typing never makes it jump.
	local tallest, tallest_for = 0, ""
	local height = ui.computed(function(): number
		local t = token:get()
		local key = if t then `{t.trigger}{t.from}` else ""
		if key ~= tallest_for then
			tallest_for = key
			tallest = 0
		end
		local list = entries:get()
		local h = if #list > 0 then Menu.list_height(shape(list), Launcher.ROWS, Launcher.ROW) else Launcher.ROW
		tallest = math.max(tallest, h)
		return tallest
	end)
	local was_key = key_now()
	ui.effect(function()
		local t = token:get()
		Draft.track(opts.value)
		local key = key_now()
		local moved = key ~= was_key
		was_key = key
		local gone = dismissed:peek()[key]
		if gone == nil then
			was_text = nil
			return
		end
		local text = opts.value:get()
		local typed = t ~= nil
			and was_text ~= nil
			and #text == #was_text + 1
			and string.sub(text, 1, t.from) .. string.sub(text, t.from + 2) == was_text
		was_text = text
		if moved then
			return
		end
		if t == nil or t.from ~= gone or typed then
			dismiss(key, nil)
		end
	end)
	local refs = ui.use_state({} :: { [string]: string })
	ui.effect(function()
		Draft.track(opts.value)
		local kept = refs:peek()
		local stale: { string } = {}
		for tok in kept do
			if #opts.value:find(tok, { limit = 1 }) == 0 then
				table.insert(stale, tok)
			end
		end
		if #stale > 0 then
			local next = table.clone(kept)
			for _, tok in stale do
				next[tok] = nil
			end
			refs:set(next)
		end
	end)
	local function choose(item: Item)
		local t = token:peek()
		local el = opts.field:peek()
		if not t or not el then
			return
		end
		local now = opts.value:peek()
		local from, to, text, tok = M.pick(now, t.to, item, sources())
		if not from or not to or not text or not tok then
			return
		end
		if opts.atoms then
			local spec = ComposerAtoms.from_mention(item, t.trigger, tok)
			if spec then
				local after = ComposerAtoms.insert_at(el, opts.value, opts.atoms, from, to, spec, true)
				caret:set(after)
				if opts.on_choose then
					opts.on_choose(item, t.trigger, tok)
				end
				return
			end
		end
		local old = string.sub(now, from + 1, to)
		local next = table.clone(refs:peek())
		next[old] = nil
		if item.file and item.value ~= string.sub(tok, 2) then
			next[tok] = item.value
		end
		refs:set(next)
		el:set_selection_bytes(from, to)
		el:replace_selection(text)
		caret:set(from + #text)
		if opts.on_choose then
			opts.on_choose(item, t.trigger, tok)
		end
	end
	local function keys(e: any): boolean
		if not open() or e.cmd or e.ctrl or e.alt then
			return false
		end
		local list = shown:peek()
		if e.key == "ArrowDown" or e.key == "ArrowUp" then
			if #list == 0 then
				return false
			end
			local step = if e.key == "ArrowDown" then 1 else -1
			local i = (active:peek() - 1 + step) % #list + 1
			mark(i)
			return true
		elseif e.key == "PageDown" or e.key == "PageUp" then
			if #list == 0 then
				return false
			end
			-- A page at a time, stopping at either end rather than wrapping.
			local step = if e.key == "PageDown" then Launcher.ROWS else -Launcher.ROWS
			local i = math.clamp(active:peek() + step, 1, #list)
			mark(i)
			return true
		elseif (e.key == "Enter" and not e.shift) or (e.key == "Tab" and not e.shift) then
			local item = list[active:peek()]
			if item then
				choose(item)
				return true
			end
			return false
		elseif e.key == "Escape" then
			local t = token:peek()
			if t then
				dismiss(key_now(), t.from)
			end
			return true
		end
		return false
	end
	local function on_caret(_line: number, _column: number, _anchor: number, focus: number)
		caret:set(focus)
	end
	local function on_focus(now: boolean)
		if focused:peek() ~= now then
			focused:set(now)
		end
	end
	local function descendant(): string?
		return if open() and shown:get()[active:get()] then `mention-{active:get()}` else nil
	end
	-- The menu, as a popover's props: anchored at a mark of its own where the mention begins (place it in the box the editor fills, from its top left).
	local function popover(): { [any]: any }
		local mark = ui.div {
			id = "mention-anchor",
			absolute = true,
			left = function(): number
				return math.max(0, place:get().x - Launcher.INSET)
			end,
			-- On the first line it stands at the card's top, so the menu clears the card rather than covering its edge.
			top = function(): number
				local y = place:get().y
				if y < line_h() * 0.5 and opts.lift then
					return -opts.lift()
				end
				return y
			end,
			w = 1,
			h = line_h,
			pointer_events = "none",
			aria_hidden = true,
		}
		return Menu.panel {
			id = "mention-popover",
			open = open,
			on_close = function()
				local t = token:peek()
				if not t then
					return
				end
				local from, aways, key = t.from, away, key_now()
				ui.after(0, function()
					local now = token:peek()
					if now and now.from == from and away == aways and key_now() == key and live_now() then
						dismiss(key, from)
					end
				end)
			end,
			-- At its mark, which holds no editor: the caret's ways (no focus taken, keys left to the field, clicks elsewhere passing through) at a place that doesn't move as the word is typed.
			at_caret = true,
			autofocus = false,
			w = function(): number
				return Launcher.width()
			end,
			placement = { side = "top", align = "start", offset = 6 },
			anchor = mark,
			Launcher.Panel {
				token = token,
				entries = entries,
				active = active,
				offset = offset,
				height = function(): number
					return height:get()
				end,
				empty = empty,
				choose = choose,
				face = opts.face,
			},
		}
	end
	return {
		token = token,
		shown = shown,
		active = active,
		open = open,
		keys = keys,
		on_caret = on_caret,
		on_focus = on_focus,
		descendant = descendant,
		choose = choose,
		popover = popover,
		refs = refs,
	}
end

return M
