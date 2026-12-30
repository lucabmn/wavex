--!strict
-- A pull request read in chapters: each a heading, two sentences and the
-- changes that belong to it, with tests and generated files folded at the
-- end. `chapters` works them out from the files' folders and the commits'
-- headlines, without an agent.
--
-- A guide an agent wrote (`Written`, VERTRAG-GUIDE.md) reads like a
-- colleague's description instead: what the change does, then chapters in
-- reading order, each a title, a few plain sentences and its files with a
-- note and the lines to look at. `Bar` is the one line above either that
-- says which it is and offers to write, stop or write again.

local FadeText = require("@self/fade_text")
local Badge = require("@self/badge")
local Button = require("@self/button")
local Checkbox = require("@self/checkbox")
local SplitButton = require("@self/split_button")
local Kbd = require("@self/kbd")
local progress = require("@self/progress")
local Inline = require("@self/inline_block")
local look = require("@self/look")
local git = require("@self/git")

local M = {}

export type Say = (key: string, args: { [string]: any }?) -> string

export type File = { path: string, status: string?, add: number?, del: number? }
export type Commit = { headline: string, short: string? }

export type Chapter = {
	key: string,
	title: string,
	-- One or two sentences.
	summary: string,
	-- The files it covers, in reading order. An agent's guide may name a
	-- part of a file with `lines` ({ from, to } on the new side).
	files: { { path: string, lines: { from: number, to: number }? } },
	-- "code", "docs", "tests" or "generated"; tests and generated start folded.
	kind: string,
}

local GENERATED_NAMES: { [string]: boolean } = {
	["cargo.lock"] = true,
	["package-lock.json"] = true,
	["yarn.lock"] = true,
	["pnpm-lock.yaml"] = true,
	["bun.lockb"] = true,
	["go.sum"] = true,
	["poetry.lock"] = true,
	["gemfile.lock"] = true,
	["composer.lock"] = true,
	["flake.lock"] = true,
}

-- What a path is: "tests", "generated", "docs" or "code".
function M.kind(path: string): string
	local lower = string.lower(path)
	local name = string.match(lower, "([^/]+)$") or lower
	if GENERATED_NAMES[name] or string.match(name, "%.lock$") or string.match(name, "%.snap$") or string.match(name, "%.min%.[jc]ss?$")
		or string.find(lower, "generated", 1, true) or string.match(lower, "^dist/") or string.find(lower, "/dist/", 1, true)
		or string.match(lower, "^vendor/") or string.find(lower, "/vendor/", 1, true) or string.match(name, "%.pb%.go$") or string.match(name, "_pb2%.py$") then
		return "generated"
	end
	if string.match(lower, "^tests?/") or string.find(lower, "/tests?/", 1, true) or string.find(lower, "/__tests__/", 1, true)
		or string.match(name, "^test_") or string.match(name, "_test%.") or string.match(name, "%.test%.") or string.match(name, "%.spec%.") or string.match(name, "_spec%.") then
		return "tests"
	end
	if string.match(name, "%.md$") or string.match(name, "%.mdx$") or string.match(name, "%.rst$") or string.match(lower, "^docs?/") then
		return "docs"
	end
	return "code"
end

-- Where a code file belongs: its first two folders (or one, or "").
local function area(path: string): string
	local dir = string.match(path, "^(.*)/[^/]+$") or ""
	local a, b = string.match(dir, "^([^/]+)/([^/]+)")
	if a then
		return `{a}/{b}`
	end
	return dir
end

local function words(s: string): string
	local w = string.gsub(s, "[_%-%.]+", " ")
	return string.upper(string.sub(w, 1, 1)) .. string.sub(w, 2)
end

local function count(files: { File }, status: string): number
	local n = 0
	for _, f in files do
		n += if (f.status or "modified") == status then 1 else 0
	end
	return n
end

-- The chapters of a pull request from its files and commits.
function M.chapters(files: { File }, commits: { Commit }, say: Say): { Chapter }
	local groups: { [string]: { File } } = {}
	local order: { string } = {}
	local by_kind: { [string]: { File } } = { docs = {}, tests = {}, generated = {} }
	for _, f in files do
		local k = M.kind(f.path)
		if k == "code" then
			local a = area(f.path)
			if not groups[a] then
				groups[a] = {}
				table.insert(order, a)
			end
			table.insert(groups[a], f)
		else
			table.insert(by_kind[k], f)
		end
	end
	-- A commit whose headline names an area's folder comes first, in commit order; then the biggest.
	local function lines_of(a: string): number
		local n = 0
		for _, f in groups[a] do
			n += (f.add or 0) + (f.del or 0)
		end
		return n
	end
	local function named(a: string): (number?, Commit?)
		local leaf = string.lower(string.match(a, "([^/]+)$") or a)
		local stem = string.gsub(leaf, "s$", "")
		if #stem < 3 then
			return nil, nil
		end
		for i, c in commits do
			if string.find(string.lower(c.headline), stem, 1, true) then
				return i, c
			end
		end
		return nil, nil
	end
	local rank: { [string]: number } = {}
	for _, a in order do
		rank[a] = (named(a)) or math.huge
	end
	table.sort(order, function(x: string, y: string): boolean
		if rank[x] ~= rank[y] then
			return rank[x] < rank[y]
		end
		return lines_of(x) > lines_of(y)
	end)
	local titles: { [string]: number } = {}
	local out: { Chapter } = {}
	local function chapter(key: string, title: string, list: { File }, kind: string, said: string?)
		local add, del = 0, 0
		local paths: { { path: string } } = {}
		for _, f in list do
			add += f.add or 0
			del += f.del or 0
			table.insert(paths, { path = f.path })
		end
		local first = say("files_said", {
			n = #list,
			new = count(list, "added"),
			gone = count(list, "deleted"),
			changed = #list - count(list, "added") - count(list, "deleted"),
			add = add,
			del = del,
		})
		local summary = if said then `{first} {said}` else first
		table.insert(out, { key = key, title = title, summary = summary, files = paths, kind = kind })
	end
	for _, a in order do
		local leaf = string.match(a, "([^/]+)$")
		local title = if a == "" then say("root_title") else words(leaf or a)
		titles[title] = (titles[title] or 0) + 1
		if titles[title] > 1 then
			title = `{title} ({a})`
		end
		local _, c = named(a)
		local said = if c then say("commit_said", { headline = c.headline }) else say("where_said", { dir = if a == "" then "/" else a })
		chapter(`area:{a}`, title, groups[a], "code", said)
	end
	if #by_kind.docs > 0 then
		chapter("docs", say("docs_title"), by_kind.docs, "docs", say("docs_said"))
	end
	if #by_kind.tests > 0 then
		chapter("tests", say("tests_title"), by_kind.tests, "tests", say("tests_said"))
	end
	if #by_kind.generated > 0 then
		chapter("generated", say("generated_title"), by_kind.generated, "generated", say("generated_said"))
	end
	return out
end

export type Props = {
	id: string?,
	chapters: { Chapter },
	say: Say,
	-- Where the guide came from, said once above it ("From folders and commits");
	-- nil when a `Bar` above says it.
	source: string?,
	-- The changes of a chapter's file, drawn by the caller.
	diff: (path: string, lines: { from: number, to: number }?) -> Node,
	-- Chapters a person opened or folded, by key.
	open: State<{ [string]: boolean }>,
	narrow: boolean?,
	-- The file the keys moved to, brought into view in the page `reveal` scrolls.
	cursor: State<string?>?,
	reveal: Inline.Reveal?,
	-- Whether the keys moved the cursor (asked once a move): keyboard focus then goes with it.
	keyed: (() -> boolean)?,
}

local Head = ui.component(function(props: { c: Chapter, n: number, total: number, folded: boolean, open: State<{ [string]: boolean }>, say: Say }): Node
	local c = props.c
	local function is_open(): boolean
		local mine = props.open:get()[c.key]
		if mine ~= nil then
			return mine
		end
		return not props.folded
	end
	local title = ui.column {
		grow = 1,
		min_w = 0,
		gap = "$space.1",
		ui.row {
			w_full = true,
			gap = "$space.2",
			items = "center",
			ui.text { props.say("chapter_n", { n = props.n, total = props.total }), tabular = true, text_size = "$font.size.sm", color = "$text.tertiary", shrink = 0 },
			FadeText { c.title, literal = true, grow = 1, text_size = "$font.size.lg", weight = "$font.weight.semibold", color = "$text.primary" },
		},
		ui.text { c.summary, literal = true, wrap = true, text_size = "$font.size.md", color = "$text.secondary" },
	}
	return ui.button {
		class = "pr-guide-head",
		w_full = true,
		gap = "$space.3",
		items = "start",
		py = "$space.2",
		px = "$space.2",
		mx = ui.raw(-8, "the hover fill reaches past the text's edge"),
		rounded = "$radius.md",
		bg = "#00000000",
		hover = { bg = "$hover" },
		active = { bg = "#00000000" },
		cursor = "pointer",
		label = function(): string
			return props.say(if is_open() then "fold" else "unfold", { title = c.title })
		end,
		expanded = is_open,
		on_click = function()
			local now = table.clone(props.open:peek())
			now[c.key] = not is_open()
			props.open:set(now)
		end,
		title,
		ui.div {
			pt = "$space.1",
			git.chevron(function(): number
				return if is_open() then 0 else -90
			end, 16, 160),
		},
	}
end)

-- Whether a worked-out chapter starts folded.
local function folds(c: Chapter): boolean
	return c.kind == "tests" or c.kind == "generated"
end

-- Brings the cursor's file into view in the page, once it is laid out. After a key,
-- keyboard focus goes to the file too (its first control): what had it before, a
-- button clicked in the header, would otherwise light up with the next key.
local function follow(cursor: State<string?>?, reveal: Inline.Reveal?, refs: { [string]: any }, keyed: (() -> boolean)?, homes: { [string]: any }?)
	if not (cursor and reveal) then
		return
	end
	ui.effect(function()
		local path = cursor:get()
		if not path then
			return
		end
		ui.after(0, function()
			local focus = keyed ~= nil and keyed()
			local r = refs[path]
			if r and r.height and r.height > 0 then
				Inline.reveal(r, reveal :: Inline.Reveal)
				local el = if focus then r:peek() else nil
				if el and el:focus({ scroll = false }) then
					return
				end
			end
			-- Nothing to focus in the file yet (its changes still loading, its chapter folded): its chapter's heading.
			local home = if focus and homes then homes[path] else nil
			local at = if home then home:peek() else nil
			if at then
				at:focus({ scroll = false })
			end
		end)
	end)
end

local Section = ui.component(function(props: { c: Chapter, n: number, total: number, open: State<{ [string]: boolean }>, say: Say, diff: (path: string, lines: any) -> Node, refs: { [string]: any }, homes: { [string]: any } }): Node
	local c = props.c
	local folded = folds(c)
	local function is_open(): boolean
		local mine = props.open:get()[c.key]
		if mine ~= nil then
			return mine
		end
		return not folded
	end
	local home = ui.ref()
	for _, f in c.files do
		props.homes[f.path] = home
	end
	return ui.column {
		class = "pr-guide-chapter",
		id = `guide-{c.key}`,
		ref = home,
		w_full = true,
		gap = "$space.3",
		role = "group",
		label = c.title,
		Head { c = c, n = props.n, total = props.total, folded = folded, open = props.open, say = props.say },
		ui.presence(function(): string?
			return if is_open() then "open" else nil
		end, function(): Node
			local diffs: { Node } = {}
			for _, f in c.files do
				local ref = ui.ref()
				props.refs[f.path] = ref
				table.insert(diffs, ui.div { ref = ref, w_full = true, props.diff(f.path, f.lines) })
			end
			return ui.column { w_full = true, gap = "$space.3", table.unpack(diffs) }
		end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 } }),
	}
end)

M.Guide = ui.component(function(props: Props): Node
	local items: { Node } = {}
	if props.source then
		table.insert(items, ui.row {
			w_full = true,
			gap = "$space.2",
			items = "center",
			ui.text { props.source, grow = 1, min_w = 0, wrap = true, text_size = "$font.size.sm", color = "$text.tertiary" },
			Badge.Badge { props.say("chapters", { n = #props.chapters }), size = "sm" },
		})
	end
	local refs: { [string]: any } = {}
	local homes: { [string]: any } = {}
	for i, c in props.chapters do
		table.insert(items, Section { c = c, n = i, total = #props.chapters, open = props.open, say = props.say, diff = props.diff, refs = refs, homes = homes })
	end
	follow(props.cursor, props.reveal, refs, props.keyed, homes)
	return ui.column { id = props.id, class = "pr-guide", w_full = true, gap = "$space.6", table.unpack(items) }
end)

-- The files of worked-out chapters in reading order, each with its chapter's key: what the keys step through.
function M.order(chapters: { Chapter }): { { path: string, chapter: string } }
	local out: { { path: string, chapter: string } } = {}
	for _, c in chapters do
		for _, f in c.files do
			table.insert(out, { path = f.path, chapter = c.key })
		end
	end
	return out
end

-- Where the keys move from `at`: the next or previous file (`by` 1 or -1), or with
-- `chapter` the first file of the next or previous chapter. nil where there's none.
function M.step(order: { { path: string, chapter: string } }, at: string?, by: number, chapter: boolean?): string?
	if #order == 0 then
		return nil
	end
	local here = 0
	for i, o in order do
		if o.path == at then
			here = i
		end
	end
	if here == 0 then
		return if by > 0 then order[1].path else nil
	end
	if not chapter then
		local o = order[here + by]
		return if o then o.path else nil
	end
	-- A chapter's first file: back from inside a chapter goes to its own start first.
	local current = order[here].chapter
	if by < 0 then
		local start = here
		while start > 1 and order[start - 1].chapter == current do
			start -= 1
		end
		if start < here then
			return order[start].path
		end
		local prev = order[start - 1]
		if not prev then
			return nil
		end
		local first = start - 1
		while first > 1 and order[first - 1].chapter == prev.chapter do
			first -= 1
		end
		return order[first].path
	end
	for i = here + 1, #order do
		if order[i].chapter ~= current then
			return order[i].path
		end
	end
	return nil
end

-- Opens the worked-out chapter holding `path`, if it is folded, so the keys can show it.
function M.open_for(chapters: { Chapter }, open: State<{ [string]: boolean }>, path: string)
	for _, c in chapters do
		for _, f in c.files do
			if f.path == path then
				local now = open:peek()
				local is_open = if now[c.key] ~= nil then now[c.key] else not folds(c)
				if not is_open then
					local next_open = table.clone(now)
					next_open[c.key] = true
					open:set(next_open)
				end
				return
			end
		end
	end
end

-- A guide an agent wrote (camelCase on the wire, snake_case here).
export type WrittenLine = { start: number, ["end"]: number, side: string }
export type WrittenFile = { path: string, note: string?, lines: { WrittenLine }? }
export type WrittenChapter = { title: string, body: string?, files: { WrittenFile }, risk: string? }
export type Written = {
	state: string, -- "running" | "done" | "failed" | "cancelled"
	head_sha: string?,
	harness: string?,
	model: string?,
	started_at: number?,
	finished_at: number?,
	error: string?,
	summary: string?,
	chapters: { WrittenChapter }?,
	checks: { string }?,
	-- The last one done, while the latest isn't.
	previous: Written?,
}

-- The guide to read: the latest when it is done, else the last one done.
function M.readable(g: Written?): Written?
	if not g then
		return nil
	end
	if g.state == "done" and g.chapters and #g.chapters > 0 then
		return g
	end
	local p = g.previous
	return if p and p.state == "done" and p.chapters and #p.chapters > 0 then p else nil
end

-- What the line above the guide says: "offer" (none yet, or stopped), "running", "failed",
-- "stale" (the guide read was written for an older head) or "done".
function M.status(g: Written?, head: string?): string
	if not g then
		return "offer"
	elseif g.state == "running" then
		return "running"
	elseif g.state == "failed" then
		return "failed"
	end
	local w = M.readable(g)
	if not w then
		return "offer"
	end
	if head and head ~= "" and w.head_sha and w.head_sha ~= "" and w.head_sha ~= head then
		return "stale"
	end
	return "done"
end

-- A written guide's chapters in the shape the keys step through.
function M.written_order(w: Written): { { path: string, chapter: string } }
	local out: { { path: string, chapter: string } } = {}
	for i, c in w.chapters or {} do
		for _, f in c.files do
			table.insert(out, { path = f.path, chapter = `w{i}` })
		end
	end
	return out
end

-- Plain text where only `code` is marked: the spans of one paragraph.
function M.spans(text: string): { { text: string, code: boolean } }
	local out: { { text: string, code: boolean } } = {}
	local at = 1
	while at <= #text do
		local open = string.find(text, "`", at, true)
		local close = if open then string.find(text, "`", open + 1, true) else nil
		if not (open and close) then
			table.insert(out, { text = string.sub(text, at), code = false })
			break
		end
		if open > at then
			table.insert(out, { text = string.sub(text, at, open - 1), code = false })
		end
		if close > open + 1 then
			table.insert(out, { text = string.sub(text, open + 1, close - 1), code = true })
		end
		at = close + 1
	end
	return out
end

local function plain(text: string, style: { [string]: any }): Node
	local paragraphs: { Node } = {}
	for _, para in string.split(text, "\n") do
		if not string.match(para, "%S") then
			continue
		end
		local props: { [any]: any } = { wrap = true }
		for k, v in style do
			props[k] = v
		end
		for _, s in M.spans(para) do
			if s.code then
				table.insert(props, ui.span {
					s.text,
					font = look.code_family(),
					bg = "$wavex.prose.code_wash",
					padding = { 4, 1 },
					radius = ui.raw(4.5, "Wavex's inline code corner"),
					-- A step below the words around it, as code reads larger than prose at one size.
					text_size = if style.text_size == "$font.size.sm" then "$font.size.xs" else ui.theme.get("wavex.prose.code.inline"),
				})
			else
				table.insert(props, ui.span { s.text })
			end
		end
		table.insert(paragraphs, ui.rich(props))
	end
	return ui.column { w_full = true, min_w = 0, gap = "$space.2", table.unpack(paragraphs) }
end
M.plain = plain

-- One choice in the agent menu, or (heading) words over the choices that follow.
export type Harness = { value: string, label: string, description: string?, heading: boolean?, name: string? }

export type BarProps = {
	id: string?,
	say: Say,
	-- M.status of the guide and the head it was written for.
	status: () -> string,
	-- What the line says when no agent wrote what is shown (the worked-out source).
	source: string,
	chapters: () -> number,
	-- "Written 3 minutes ago by Claude" and the like, for "done" and "stale".
	written: () -> string,
	-- "started 2 minutes ago" while running.
	started: () -> string,
	error: () -> string,
	-- nil when there is no project folder here, and can_write false until the device said it writes
	-- guides: no button then.
	on_write: (() -> ())?,
	can_write: (() -> boolean)?,
	on_stop: (() -> ())?,
	starting: () -> boolean,
	-- The agent that writes it, remembered; nil hides the choice.
	harness: State<string>?,
	-- A function when the list comes in later (the agents' models): the menu follows it.
	harnesses: ({ Harness } | () -> { Harness })?,
	-- Beside the words where there's room: the keys' hint.
	trail: Node?,
}

-- The one line above a guide: where it came from, and the button that writes, stops or writes again.
M.Bar = ui.component(function(props: BarProps): Node
	local say = props.say
	local function text(): string
		local s = props.status()
		if s == "running" then
			return say("running", { when = props.started() })
		elseif s == "failed" then
			return say("failed", { why = props.error() })
		elseif s == "stale" then
			return say("stale")
		elseif s == "done" then
			return props.written()
		end
		return props.source
	end
	local function choices(): { Harness }
		local h = props.harnesses
		return if type(h) == "function" then h() elseif h then h else {}
	end
	local function harness_menu(): { any }
		local items: { any } = {}
		if not (props.harness and props.harnesses) then
			return items
		end
		for _, h in choices() do
			if h.heading then
				table.insert(items, { label = h.label, heading = true })
				continue
			end
			table.insert(items, {
				label = h.label,
				name = h.name,
				description = h.description,
				checked = function(): boolean
					return (props.harness :: State<string>):get() == h.value
				end,
				on_click = function()
					(props.harness :: State<string>):set(h.value)
				end,
			})
		end
		return items
	end
	local action = ui.presence(function(): string
		if not props.on_write or (props.can_write and not props.can_write()) then
			return ""
		end
		local s = props.status()
		return if s == "running" then "stop" else `{s}|{#choices()}`
	end, function(key: string): Node
		if key == "" then
			return ui.div {}
		end
		key = string.match(key, "^[^|]*") or key
		if key == "stop" then
			return Button {
				say("stop"),
				id = "pr-guide-stop",
				tone = "secondary",
				size = "sm",
				disabled = props.on_stop == nil,
				on_click = function()
					if props.on_stop then
						props.on_stop()
					end
				end,
			}
		end
		local word = if key == "failed" then "try_again" elseif key == "offer" then "write" else "write_again"
		local label = function(): string
			return say(if props.starting() then "starting" else word)
		end
		local tone = if key == "offer" or key == "stale" or key == "failed" then "secondary" else "ghost"
		local write = function()
			if props.on_write and not props.starting() then
				props.on_write()
			end
		end
		if props.harness and props.harnesses then
			return SplitButton {
				label,
				tone = tone :: any,
				size = "sm",
				disabled = props.starting,
				on_click = write,
				items = harness_menu(),
				menu_label = say("choose_agent"),
			}
		end
		return Button { label, id = "pr-guide-write", tone = tone :: any, size = "sm", busy = props.starting, disabled = props.starting, on_click = write }
	end, { shrink = 0, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
	return ui.row {
		id = props.id or "pr-guide-bar",
		class = "pr-guide-bar",
		w_full = true,
		min_h = 28,
		gap = "$space.2",
		items = "center",
		ui.show(function(): boolean
			return props.status() == "running"
		end, progress.ProgressRing { size = 14, tone = "neutral", label = say("running_label") }),
		ui.text {
			text,
			id = "pr-guide-said",
			grow = 1,
			min_w = 0,
			wrap = true,
			text_size = "$font.size.sm",
			color = function(): string
				return if props.status() == "failed" then "$wavex.tone.danger.ink" else "$text.tertiary"
			end,
		},
		props.trail,
		Badge.Badge {
			function(): string
				return say("chapters", { n = props.chapters() })
			end,
			size = "sm",
		},
		action,
	}
end)

export type WrittenProps = {
	id: string?,
	guide: Written,
	say: Say,
	narrow: boolean?,
	-- Whether a file is reviewed, the same as in Files, and marking it so.
	seen: (path: string) -> boolean,
	on_seen: (path: string, on: boolean) -> (),
	-- Shows a file in Files, at `line` when given.
	on_jump: (path: string, line: WrittenLine?) -> (),
	cursor: State<string?>?,
	reveal: Inline.Reveal?,
	keyed: (() -> boolean)?,
}

local function range_text(say: Say, l: WrittenLine): string
	local range = if l.start == l["end"] then say("line", { n = l.start }) else say("lines", { from = l.start, to = l["end"] })
	return if l.side == "old" then say("old_side", { range = range }) else range
end

local WrittenFileRow = ui.component(function(props: { f: WrittenFile, say: Say, seen: (path: string) -> boolean, on_seen: (path: string, on: boolean) -> (), on_jump: (path: string, line: WrittenLine?) -> (), cursor: State<string?>?, ref: any }): Node
	local f, say = props.f, props.say
	local jumps: { Node } = {}
	for i, l in f.lines or {} do
		if i > 3 then
			break
		end
		local words = range_text(say, l)
		table.insert(jumps, Button {
			words,
			tone = "ghost",
			size = "xs",
			label = say("jump_label", { range = words, path = f.path }),
			on_click = function()
				props.on_jump(f.path, l)
			end,
		})
	end
	if #jumps == 0 then
		table.insert(jumps, Button {
			say("open_file"),
			tone = "ghost",
			size = "xs",
			label = say("open_label", { path = f.path }),
			on_click = function()
				props.on_jump(f.path, nil)
			end,
		})
	end
	return ui.row {
		ref = props.ref,
		class = "pr-guide-file",
		self = "stretch",
		gap = "$space.2",
		items = "start",
		py = "$space.1",
		px = "$space.2",
		mx = ui.raw(-8, "the cursor's fill reaches past the text's edge"),
		rounded = "$radius.md",
		bg = function(): string
			return if props.cursor and props.cursor:get() == f.path then "$hover" else "#00000000"
		end,
		label = f.path,
		ui.row {
			shrink = 0,
			h = 20,
			items = "center",
			justify = "center",
			Checkbox {
				value = function(): boolean
					return props.seen(f.path)
				end,
				name = say("seen_file", { path = f.path }),
				bare = true,
				on_change = function(on: boolean)
					props.on_seen(f.path, on)
				end,
			},
		},
		ui.column {
			grow = 1,
			min_w = 0,
			gap = "$wavex.space.hair",
			ui.row {
				w_full = true,
				min_h = 20,
				gap = "$space.2",
				items = "center",
				flex_wrap = true,
				ui.text { f.path, literal = true, font = look.code_family(), text_size = "$font.size.sm", color = "$text.primary", min_w = 0, wrap = true },
				ui.row { gap = "$space.1", items = "center", flex_wrap = true, table.unpack(jumps) },
			},
			if f.note and string.match(f.note, "%S")
				then plain(f.note, { text_size = "$font.size.sm", color = "$text.secondary" })
				else nil,
		},
	}
end)

-- A guide an agent wrote: what the change does, its chapters in reading order, and what to try.
M.Written = ui.component(function(props: WrittenProps): Node
	local w, say = props.guide, props.say
	local refs: { [string]: any } = {}
	local items: { Node } = {}
	if w.summary and string.match(w.summary, "%S") then
		table.insert(items, ui.div { id = "pr-guide-summary", w_full = true, plain(w.summary, { text_size = "$font.size.lg", color = "$text.primary" }) })
	end
	local chapters = w.chapters or {}
	for i, c in chapters do
		local other = not string.match(c.title or "", "%S")
		local title = if other then say("other_title") else c.title
		local head: { Node } = {
			ui.text { say("chapter_n", { n = i, total = #chapters }), tabular = true, text_size = "$font.size.sm", color = "$text.tertiary", shrink = 0 },
			ui.text { title, literal = true, grow = 1, min_w = 0, wrap = true, text_size = "$font.size.lg", weight = "$font.weight.semibold", color = "$text.primary" },
		}
		if c.risk == "medium" or c.risk == "high" then
			table.insert(head, Badge.Badge { say(`risk.{c.risk}`), tone = if c.risk == "high" then "danger" else "warning", size = "sm" })
		end
		local files: { Node } = {}
		for _, f in c.files do
			local ref = ui.ref()
			refs[f.path] = ref
			table.insert(files, WrittenFileRow { f = f, say = say, seen = props.seen, on_seen = props.on_seen, on_jump = props.on_jump, cursor = props.cursor, ref = ref })
		end
		table.insert(items, ui.column {
			class = "pr-guide-chapter",
			id = `guide-w{i}`,
			w_full = true,
			gap = "$space.3",
			role = "group",
			label = title,
			ui.row { w_full = true, gap = "$space.2", items = "center", min_h = 28, table.unpack(head) },
			if c.body and string.match(c.body, "%S") then plain(c.body, { text_size = "$font.size.md", color = "$text.secondary" }) else nil,
			ui.column { w_full = true, gap = "$space.1", table.unpack(files) },
		})
	end
	local checks = w.checks or {}
	if #checks > 0 then
		local rows: { Node } = {}
		for _, check in checks do
			table.insert(rows, ui.row {
				w_full = true,
				gap = "$space.2",
				items = "start",
				ui.text { "–", text_size = "$font.size.md", color = "$text.tertiary", shrink = 0, aria_hidden = true },
				ui.div { grow = 1, min_w = 0, plain(check, { text_size = "$font.size.md", color = "$text.secondary" }) },
			})
		end
		table.insert(items, ui.column {
			id = "pr-guide-checks",
			w_full = true,
			gap = "$space.3",
			role = "group",
			label = say("checks_title"),
			ui.text { say("checks_title"), text_size = "$font.size.lg", weight = "$font.weight.semibold", color = "$text.primary" },
			ui.column { w_full = true, gap = "$space.2", table.unpack(rows) },
		})
	end
	follow(props.cursor, props.reveal, refs, props.keyed)
	return ui.column { id = props.id, class = "pr-guide pr-guide-written", w_full = true, gap = "$space.6", table.unpack(items) }
end)

-- The keys' hint under the bar, where there's room: J and K for files, N and P for chapters.
function M.keys(say: Say): Node
	return ui.row {
		id = "pr-guide-keys",
		gap = "$space.1",
		items = "center",
		aria_hidden = true,
		Kbd { keys = "J", look = "plain", size = "sm", tone = "quiet" },
		Kbd { keys = "K", look = "plain", size = "sm", tone = "quiet" },
		ui.text { say("keys_files"), text_size = "$font.size.xs", color = "$text.tertiary" },
		ui.div { w = "$space.2" },
		Kbd { keys = "N", look = "plain", size = "sm", tone = "quiet" },
		Kbd { keys = "P", look = "plain", size = "sm", tone = "quiet" },
		ui.text { say("keys_chapters"), text_size = "$font.size.xs", color = "$text.tertiary" },
	}
end

return M
