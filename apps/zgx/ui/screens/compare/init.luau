--!strict
-- A comparison of one task on several models (account/compare): its entries side by side (stacked where the page is narrow), each with how it stands, what it changed, how long it took, its cost where known, its last words and the way into its chat;
-- under them the changes of one entry at a time (ds/git_changes, as a chat's own); a reviewer's verdict on request; and "Continue with this one", which keeps or archives the others and deletes nothing.

local ds = require("@ds")
local git = require("@ds/git")
local Changes = require("@ds/git_changes")
local compare = require("@account/compare")

local M = {}

-- The agents and models the reviewer can be: the chat's catalog, for the fixtures to stand in for.
function M.catalog(): { harnesses: { ds.Harness }, models: { ds.Model } }
	local ok, store = pcall(require, "@app/screens/chat/store")
	if ok then
		local c = (store :: any).catalog:get()
		if c then
			return { harnesses = c.harnesses or {}, models = c.models or {} }
		end
	end
	return { harnesses = {}, models = {} }
end

-- Into an entry's chat; and on with one once picked.
function M.open_chat(chat: string)
	pcall(function()
		require("@app/screens/shell/route").open_session(chat)
	end)
end

-- Cards stand side by side while each has this much room.
local CARD_MIN = 260

local KIND: { [string]: string } = { starting = "connecting", working = "working", needsYou = "input", done = "done", failed = "failed" }

local function harness_of(id: string?): ds.Harness?
	for _, h in M.catalog().harnesses do
		if h.id == id then
			return h
		end
	end
	return nil
end

-- What a model is called: the catalog's name, else its id.
function M.model_name(harness: string?, model: string?): string
	if not model then
		return ui.t("chat.compare.entry.a_model"):get()
	end
	for _, m in M.catalog().models do
		if m.harness == harness and (m.value == model or m.value == `{harness}/{model}`) then
			return m.label
		end
	end
	return model
end

local function entry_of(c: compare.Comparison, chat: string?): compare.Entry?
	for _, e in c.entries do
		if e.chat == chat then
			return e
		end
	end
	return nil
end

local function busy(c: compare.Comparison): boolean
	for _, e in c.entries do
		if e.state == "starting" or e.state == "working" then
			return true
		end
	end
	return false
end

function M.minutes_words(n: number): string
	if n < 1 then
		return ui.t("chat.compare.entry.under_minute"):get()
	end
	return ui.t("chat.compare.entry.minutes", { n = math.floor(n + 0.5) }):get()
end

function M.cost_words(usd: number?): string?
	if type(usd) ~= "number" then
		return nil
	end
	return string.format("$%.2f", usd)
end

-- A unified diff by file: its lines parsed for ds/git, with its status and counts.
export type FileDiff = { file: Changes.File, lines: { git.Line } }
function M.parse_diff(text: string): { FileDiff }
	local out: { FileDiff } = {}
	local current: { lines: { string }, path: string, status: string }? = nil
	local function close()
		if current then
			local raw = current.lines
			if raw[#raw] == "" then
				table.remove(raw)
			end
			local lines = git.parse(raw, 4000)
			local add, del = 0, 0
			for _, l in lines do
				add += if l.kind == "+" then 1 else 0
				del += if l.kind == "-" then 1 else 0
			end
			table.insert(out, { file = Changes.file(current.path, current.status, add, del), lines = lines })
		end
	end
	for line in string.gmatch(text .. "\n", "([^\n]*)\n") do
		local named = string.match(line, "^diff %-%-git a/.- b/(.+)$")
		if named then
			close()
			current = { lines = {}, path = named, status = "modified" }
		elseif current then
			local c = current :: any
			if #c.lines == 0 and string.sub(line, 1, 2) ~= "@@" then
				if string.match(line, "^new file mode") then
					c.status = "added"
				elseif string.match(line, "^deleted file mode") then
					c.status = "deleted"
				elseif string.match(line, "^rename from") then
					c.status = "renamed"
				end
			else
				table.insert(c.lines, line)
			end
		end
	end
	close()
	return out
end

-- What `compare.diff` answers (the engine's CheckoutDiff): the patch, and each file with its state and counts.
export type Diff = {
	patch: string,
	files: { { path: string, old_path: string?, status: string, added: number, removed: number, binary: boolean } },
	added: number,
	removed: number,
	truncated: boolean,
}

-- The files of a diff in the engine's order, with their own state and counts, and the patch's lines where it has them (none for a binary file, or past where a cut patch ends).
function M.diff_files(d: Diff?): { FileDiff }
	if type(d) ~= "table" then
		return {}
	end
	local parsed = M.parse_diff(if type(d.patch) == "string" then d.patch else "")
	local by: { [string]: FileDiff } = {}
	for _, f in parsed do
		by[f.file.path] = f
	end
	local out: { FileDiff } = {}
	local listed: { [string]: boolean } = {}
	for _, f in (if type(d.files) == "table" then d.files else {}) do
		listed[f.path] = true
		local lines = if by[f.path] then by[f.path].lines else {}
		table.insert(out, { file = Changes.file(f.path, f.status, f.added or 0, f.removed or 0), lines = lines })
	end
	for _, f in parsed do
		if not listed[f.file.path] then
			table.insert(out, f)
		end
	end
	return out
end

-- The changes stand as tall as their rows up to this, then scroll within.
local DIFF_MAX = 560

-- How tall the changes stand with nothing scrolled: their rows as ds/git_changes lays them out inline (a row per folder where there are several, one per file, an open file's lines), and the card's edge.
function M.diff_height(files: { Changes.File }, lines: (Changes.File) -> { git.Line }?, open: { [string]: boolean }, folded: { [string]: boolean }, split: boolean): number
	local order: { string } = {}
	local by_dir: { [string]: { Changes.File } } = {}
	for _, f in files do
		if not by_dir[f.dir] then
			by_dir[f.dir] = {}
			table.insert(order, f.dir)
		end
		table.insert(by_dir[f.dir], f)
	end
	local grouped = #order > 1
	local h = 0
	local first, last = "", ""
	for _, dir in order do
		if grouped then
			h += Changes.GROUP
			first = if first == "" then "group" else first
			last = "group"
		end
		if grouped and folded[dir] then
			continue
		end
		for _, f in by_dir[dir] do
			h += Changes.FILE
			first = if first == "" then "file" else first
			last = "file"
			if open[f.path] then
				local ls = lines(f) or {}
				if split then
					for _, p in git.pairs(ls) do
						h += if p.hunk then Changes.HUNK else Changes.LINE
						last = "line"
					end
				else
					for _, l in ls do
						h += if l.kind == "hunk" then Changes.HUNK else Changes.LINE
						last = "line"
					end
				end
			end
		end
	end
	local gap = (ui.theme.get("wavex.list.gap") :: number?) or 2
	h += (if first == "file" then gap else 0) + (if last == "file" then gap else 0)
	return h + 2 * git.EDGE
end

local function card_frame(props: { [any]: any }): Node
	local node: { [any]: any } = {
		rounded = git.RADIUS,
		bg = "$wavex.settings.card",
		border = git.EDGE,
		border_color = "$wavex.settings.edge",
	}
	for k, v in props do
		node[k] = v
	end
	return ui.column(node)
end

export type PageProps = { id: string }

function M.Page(props: PageProps): Node
	local id = props.id
	local width = ui.use_state(0)
	local shown_chat = ui.use_state(nil :: string?)
	local diffs = ui.use_state({} :: { [string]: { FileDiff } })
	local diff_failed = ui.use_state({} :: { [string]: boolean })
	-- Whose patch the engine cut short.
	local diff_cut = ui.use_state({} :: { [string]: boolean })
	local opened = ui.use_state({} :: { [string]: boolean })
	local folded = ui.use_state({} :: { [string]: boolean })
	local reviewer = ui.use_state("")
	local asking = ui.use_state(false)
	local judge_failed = ui.use_state(false)
	local pick_open = ui.use_state(false)
	local pick_chat = ui.use_state("")
	local others = ui.use_state("keep")
	local picking = ui.use_state(false)
	local pick_failed = ui.use_state(false)

	local function now(): compare.Comparison?
		return compare.of(id)
	end
	local function device(): string?
		local c = compare.of(id)
		return if c then c.device else nil
	end

	local release: (() -> ())? = nil
	ui.effect(function()
		local d = device()
		if release then
			release()
		end
		release = compare.watch(id, d)
	end)
	ui.on_cleanup(function()
		if release then
			release()
			release = nil
		end
	end)

	-- The changes of one entry: asked once, again on request.
	local function load_diff(chat: string)
		local failed = table.clone(diff_failed:peek())
		failed[chat] = nil
		diff_failed:set(failed)
		local answer = compare.diff(id, chat, device())
		local function fail()
			diff_failed:set_key({ chat }, true)
		end
		if not answer then
			fail()
			return
		end
		answer:after(function(r: any)
			local parsed = M.diff_files(r)
			diff_cut:set_key({ chat }, type(r) == "table" and r.truncated == true)
			diffs:set_key({ chat }, parsed)
			local open: { [string]: boolean } = {}
			if parsed[1] then
				open[parsed[1].file.path] = true
			end
			opened:set(open)
		end, fail)
	end
	local function show_changes(chat: string)
		shown_chat:set(chat)
		folded:set({})
		if diffs:peek()[chat] == nil then
			load_diff(chat)
		else
			local parsed = diffs:peek()[chat]
			opened:set(if parsed[1] then { [parsed[1].file.path] = true } else {})
		end
	end
	-- The first entry's changes show from the start.
	ui.effect(function()
		local c = now()
		if not c or shown_chat:peek() ~= nil or #c.entries == 0 then
			return
		end
		show_changes(c.entries[1].chat)
	end)

	local function wide(): boolean
		local c = now()
		local n = if c then #c.entries else 2
		return width:get() >= n * CARD_MIN
	end

	-- One entry.
	local function card(e0: compare.Entry, side: boolean): Node
		local chat = e0.chat
		local function e(): compare.Entry
			local c = now()
			return (if c then entry_of(c, chat) else nil) or e0
		end
		local function verdict(): compare.Verdict?
			local c = now()
			return if c and c.verdict and c.verdict.state == "done" then c.verdict else nil
		end
		local function reason(): compare.Reason?
			local v = verdict()
			for _, r in (if v then v.reasons else {}) do
				if r.chat == chat then
					return r
				end
			end
			return nil
		end
		local function picked(): string?
			local c = now()
			return if c then c.picked else nil
		end
		return card_frame {
			id = `compare-entry-{chat}`,
			w_full = true,
			-- Side by side the cards share the row; stacked each keeps its own height.
			grow = if side then 1 else nil,
			basis = if side then 0 else nil,
			min_w = 0,
			p = "$space.4",
			gap = "$space.3",
			opacity = function(): number
				local p = picked()
				return if p and p ~= chat then 0.6 else 1
			end,
			-- Who, how it stands, and under it what it changed, how long, what it cost.
			ui.column {
				w_full = true,
				gap = "$space.1",
				ui.row {
					w_full = true,
					gap = "$space.2",
					items = "center",
					ui.show(function(): boolean
						return harness_of(e().harness) ~= nil
					end, function(): Node
						local h = harness_of(e().harness) :: ds.Harness
						return ds.Mark { name = h.mark, size = 16 }
					end),
					ui.text {
						function(): string
							return M.model_name(e().harness, e().model)
						end,
						id = `compare-entry-{chat}-name`,
						literal = true,
						truncate = true,
						grow = 1,
						min_w = 0,
						text_size = "$font.size.md",
						weight = "$font.weight.semibold",
						color = "$text.primary",
					},
					ui.presence(function(): string
						local p = picked()
						local v = verdict()
						if p == chat then
							return "picked"
						elseif v and v.best == chat then
							return "best"
						end
						return e().state
					end, function(k: string): Node
						if k == "picked" then
							return ds.Badge { ui.t("chat.compare.entry.picked"), tone = "success", size = "sm" }
						elseif k == "best" then
							return ds.Badge { ui.t("chat.compare.entry.recommended"), tone = "accent", size = "sm" }
						end
						-- Finished as asked is the usual: said only where it isn't.
						if k == "done" then
							return ui.div {}
						end
						return ds.StatusTag { kind = (KIND[k] or "working") :: any }
					end, { shrink = 0 }),
				},
				ui.row {
					id = `compare-entry-{chat}-facts`,
					w_full = true,
					items = "center",
					flex_wrap = true,
					-- Nothing changed yet: no "+0 -0", no "0 files", and the words keep the card's edge.
					ui.presence(function(): string?
						local x = e()
						return if x.files > 0 or x.added > 0 or x.removed > 0 then `{x.added}/{x.removed}` else nil
					end, function(): Node
						local x = e()
						return ui.row { pr = "$space.2", ds.DiffStat { added = x.added, removed = x.removed } }
					end, { shrink = 0 }),
					ui.text {
						function(): string
							local x = e()
							local parts = {}
							if x.files > 0 then
								table.insert(parts, ui.t("chat.compare.entry.files", { n = x.files }):get())
							end
							table.insert(parts, M.minutes_words(x.minutes))
							local cost = M.cost_words(x.usd)
							if cost then
								table.insert(parts, cost)
							end
							return table.concat(parts, " · ")
						end,
						literal = true,
						text_size = "$font.size.sm",
						line_height = "$font.line.sm",
						color = "$text.secondary",
					},
				},
			},
			-- Its last words, or why it stopped.
			ui.text {
				function(): string
					local x = e()
					if x.state == "failed" then
						return if x.error and x.error ~= "" then ui.t("chat.compare.entry.failed_because", { why = x.error }):get() else ui.t("chat.compare.entry.failed"):get()
					end
					if x.summary and x.summary ~= "" then
						return x.summary
					end
					return ui.t(if x.state == "done" then "chat.compare.entry.no_summary" else "chat.compare.entry.at_work"):get()
				end,
				id = `compare-entry-{chat}-summary`,
				literal = true,
				wrap = true,
				text_size = "$font.size.md",
				line_height = "$font.line.md",
				color = function(): string
					local x = e()
					return if x.state == "failed" then "$danger" elseif x.summary and x.summary ~= "" then "$text.primary" else "$text.tertiary"
				end,
			},
			-- What the reviewer made of it.
			ui.show(function(): boolean
				return reason() ~= nil
			end, function(): Node
				return ui.column {
					id = `compare-entry-{chat}-reason`,
					w_full = true,
					gap = "$space.1",
					ui.show(function(): boolean
						local r = reason()
						return r ~= nil and r.good ~= nil and r.good ~= ""
					end, function(): Node
						return ds.Text { function(): string
							local r = reason()
							return ui.t("chat.compare.entry.good", { words = if r then r.good or "" else "" }):get()
						end, style = "caption", tone = "secondary", wrap = true, literal = true }
					end),
					ui.show(function(): boolean
						local r = reason()
						return r ~= nil and r.bad ~= nil and r.bad ~= ""
					end, function(): Node
						return ds.Text { function(): string
							local r = reason()
							return ui.t("chat.compare.entry.bad", { words = if r then r.bad or "" else "" }):get()
						end, style = "caption", tone = "secondary", wrap = true, literal = true }
					end),
				}
			end),
			ui.div { grow = 1 },
			-- Its ways on, in one line: into its chat, and on with it. Its changes are picked under the cards.
			ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				flex_wrap = true,
				ds.Button {
					ui.t("chat.compare.entry.open"),
					id = `compare-entry-{chat}-open`,
					size = "sm",
					tone = "ghost",
					flush = "start",
					on_click = function()
						M.open_chat(chat)
					end,
				},
				ui.div { grow = 1 },
				ui.show(function(): boolean
					local c = now()
					return c ~= nil and c.state ~= "picked" and e().state ~= "failed"
				end, function(): Node
					return ds.Button {
						ui.t("chat.compare.entry.pick"),
						id = `compare-entry-{chat}-pick`,
						size = "sm",
						tone = "secondary",
						on_click = function()
							pick_chat:set(chat)
							others:set("keep")
							pick_failed:set(false)
							pick_open:set(true)
						end,
					}
				end),
			},
		}
	end

	-- The reviewer: ask, at work, its recommendation, or why there is none.
	local function reviewer_options(): { any }
		local out: { any } = {}
		local cat = M.catalog()
		local names: { [string]: string } = {}
		for _, h in cat.harnesses do
			names[h.id] = h.label
		end
		for _, m in cat.models do
			table.insert(out, { value = `{m.harness}\n{m.value}`, label = m.label, group = names[m.harness], mark = (harness_of(m.harness) or {} :: any).mark })
		end
		return out
	end
	local function ask_verdict()
		local pick = reviewer:peek()
		local harness, model = string.match(pick, "^([^\n]+)\n(.+)$")
		if not harness or not model or asking:peek() then
			return
		end
		local prefix = `{harness}/`
		local bare = if string.sub(model, 1, #prefix) == prefix then string.sub(model, #prefix + 1) else model
		asking:set(true)
		judge_failed:set(false)
		local answer = compare.judge(id, harness, bare, device())
		local function failed()
			asking:set(false)
			judge_failed:set(true)
		end
		if not answer then
			failed()
			return
		end
		answer:after(function()
			asking:set(false)
		end, failed)
	end
	-- The reviewer in one line, no card: who reviews, the ask, and how it stands. What a reviewer does is in the ask's tooltip and read out with it.
	local function verdict_section(): Node
		return ui.column { id = "compare-verdict", w_full = true, ui.presence(function(): string
			local c = now()
			local v = if c then c.verdict else nil
			if asking:get() or (v and v.state == "running") then
				return "running"
			elseif judge_failed:get() or (v and v.state == "failed") then
				return "failed"
			elseif v and v.state == "done" then
				return "done"
			elseif c and busy(c) then
				return "wait"
			end
			return "ask"
		end, function(k: string): Node
			local c = now() :: compare.Comparison
			local v = c.verdict
			if k == "running" then
				return ui.column {
					id = "compare-verdict-running",
					w_full = true,
					gap = "$space.2",
					ds.Text { function(): string
						local by = if v then M.model_name(v.harness, v.model) else ui.t("chat.compare.verdict.reviewer"):get()
						return ui.t("chat.compare.verdict.running", { model = by }):get()
					end, style = "body", tone = "secondary", literal = true, wrap = true },
					ds.ProgressBar { value = nil, size = "thin", w = 240, label = ui.t("chat.compare.verdict.progress") },
				}
			end
			local said: Node? = nil
			if k == "done" and v then
				local best = entry_of(c, v.best)
				local by = M.model_name(v.harness, v.model)
				said = ds.Text {
					if best
						then ui.t("chat.compare.verdict.done", { model = by, best = M.model_name(best.harness, best.model) }):get()
						else ui.t("chat.compare.verdict.done_none", { model = by }):get(),
					id = "compare-verdict-words",
					style = "body",
					weight = "$font.weight.medium",
					literal = true,
					wrap = true,
					min_w = 0,
				}
			elseif k == "failed" then
				said = ds.Text {
					if v and v.error and v.error ~= "" then ui.t("chat.compare.verdict.failed_because", { why = v.error }):get() else ui.t("chat.compare.verdict.failed"):get(),
					id = "compare-verdict-words",
					style = "body",
					tone = "danger",
					literal = true,
					wrap = true,
					min_w = 0,
				}
			elseif k == "wait" then
				said = ds.Text { ui.t("chat.compare.verdict.wait"), id = "compare-verdict-words", style = "body", tone = "tertiary", wrap = true, min_w = 0 }
			end
			local about = ui.t("chat.compare.verdict.about"):get()
			return ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				flex_wrap = true,
				ds.Select {
					value = reviewer,
					options = reviewer_options,
					name = ui.t("chat.compare.verdict.reviewer_name"),
					placeholder = ui.t("chat.compare.verdict.reviewer"),
					size = "sm",
					w = 240,
				},
				ds.Button {
					ui.t(if k == "ask" or k == "wait" then "chat.compare.verdict.ask" else "chat.compare.verdict.again"),
					id = "compare-verdict-ask",
					size = "sm",
					tone = "secondary",
					tooltip = about,
					description = about,
					disabled = function(): boolean
						local c2 = now()
						return reviewer:get() == "" or (c2 ~= nil and busy(c2))
					end,
					on_click = ask_verdict,
				},
				said,
			}
		end, { w_full = true }) }
	end

	-- The changes of the entry chosen.
	local function changes_section(): Node
		return ui.column {
			id = "compare-changes",
			w_full = true,
			gap = "$space.3",
			ui.row {
				w_full = true,
				gap = "$space.3",
				items = "center",
				flex_wrap = true,
				ds.Text { ui.t("chat.compare.diff.title"), style = "body", weight = "$font.weight.semibold", role = "heading", grow = 1 },
				ui.presence(function(): string
					local c = now()
					return if c then tostring(#c.entries) else "0"
				end, function(): Node
					local c = now()
					local options: { any } = {}
					for _, x in (if c then c.entries else {}) do
						table.insert(options, { value = x.chat, label = M.model_name(x.harness, x.model), id = `compare-diff-of-{x.chat}` })
					end
					local value = {
						get = function(_): string?
							return shown_chat:get()
						end,
						peek = function(_): string?
							return shown_chat:peek()
						end,
						set = function(_, v: string)
							show_changes(v)
						end,
					}
					return ds.Segmented { id = "compare-diff-which", value = value :: any, options = options, label = ui.t("chat.compare.diff.which") }
				end, { shrink = 0 }),
			},
			ui.presence(function(): string
				local chat = shown_chat:get()
				if not chat then
					return ""
				elseif diff_failed:get()[chat] then
					return `failed|{chat}`
				end
				local d = diffs:get()[chat]
				if d == nil then
					return `loading|{chat}`
				elseif #d == 0 then
					return `none|{chat}`
				end
				return if diff_cut:get()[chat] then `cut|{chat}` else `files|{chat}`
			end, function(k: string): Node
				local kind, chat = string.match(k, "^([^|]+)|(.+)$")
				if kind == "loading" then
					return ui.column {
						id = "compare-diff-loading",
						w_full = true,
						gap = "$space.2",
						ds.Text { ui.t("chat.compare.diff.loading"), style = "body", tone = "secondary" },
						ds.ProgressBar { value = nil, size = "thin", w_full = true, label = ui.t("chat.compare.diff.loading") },
					}
				elseif kind == "failed" then
					return ui.row {
						id = "compare-diff-failed",
						w_full = true,
						gap = "$space.3",
						items = "center",
						ds.Text { ui.t("chat.compare.diff.failed"), style = "body", tone = "danger", grow = 1, wrap = true },
						ds.Button {
							ui.t("chat.compare.diff.retry"),
							size = "sm",
							tone = "secondary",
							on_click = function()
								load_diff(chat :: string)
							end,
						},
					}
				elseif kind == "none" then
					return ds.Text { ui.t("chat.compare.diff.none"), id = "compare-diff-none", style = "body", tone = "secondary" }
				elseif kind == "files" or kind == "cut" then
					local list = diffs:peek()[chat :: string] or {}
					local by: { [string]: { git.Line } } = {}
					local files: { Changes.File } = {}
					for _, f in list do
						by[f.file.path] = f.lines
						table.insert(files, f.file)
					end
					local function lines(f: Changes.File): { git.Line }?
						return by[f.path]
					end
					-- Each file folds out in place (the inline layout), side by side or not; old and new line numbers where there's room.
					local card = card_frame {
						id = "compare-diff",
						w_full = true,
						h = function(): any
							local tall = M.diff_height(files, lines, opened:get(), folded:get(), git.prefs.split:get())
							return ui.raw(math.min(tall, DIFF_MAX), "as tall as the changes, up to a cap past which they scroll within")
						end,
						overflow = "hidden",
						Changes.list {
							id = "compare-diff-list",
							files = files,
							narrow = true,
							columns = if wide() then 2 else 1,
							open = opened,
							folded = folded,
							lines = lines,
						},
					}
					if kind ~= "cut" then
						return card
					end
					return ui.column {
						w_full = true,
						gap = "$space.2",
						ds.Text { ui.t("chat.compare.diff.truncated"), id = "compare-diff-cut", style = "body", tone = "secondary", wrap = true },
						card,
					}
				end
				return ui.div {}
			end, { w_full = true }),
		}
	end

	local pick_dialog = ds.Dialog {
		open = pick_open,
		size = "sm",
		hold = function(): boolean
			return picking:get()
		end,
		title = function(): string
			local c = now()
			local e = if c then entry_of(c, pick_chat:get()) else nil
			return ui.t("chat.compare.pick_one.title", { model = if e then M.model_name(e.harness, e.model) else "" }):get()
		end,
		confirm = {
			label = ui.t("chat.compare.pick_one.confirm"),
			keep_open = true,
			busy = function(): boolean
				return picking:get()
			end,
			on_click = function()
				local chat = pick_chat:peek()
				if chat == "" or picking:peek() then
					return
				end
				picking:set(true)
				pick_failed:set(false)
				local answer = compare.pick(id, chat, if others:peek() == "archive" then "archive" else "keep", device())
				local function failed()
					picking:set(false)
					pick_failed:set(true)
				end
				if not answer then
					failed()
					return
				end
				answer:after(function()
					picking:set(false)
					pick_open:set(false)
					M.open_chat(chat)
				end, failed)
			end,
		},
		ui.column {
			id = "compare-pick-dialog",
			w_full = true,
			gap = "$space.3",
			ds.RadioGroup {
				value = others,
				label = ui.t("chat.compare.pick_one.others"),
				options = {
					{ value = "keep", label = ui.t("chat.compare.pick_one.keep") },
					{ value = "archive", label = ui.t("chat.compare.pick_one.archive") },
				},
			},
			ds.Text { ui.t("chat.compare.pick_one.note"), id = "compare-pick-note", style = "caption", tone = "secondary", wrap = true },
			ui.show(function(): boolean
				return pick_failed:get()
			end, function(): Node
				return ds.Text { ui.t("chat.compare.pick_one.failed"), id = "compare-pick-failed", style = "caption", tone = "danger", wrap = true }
			end),
		},
	}

	local function body(): Node
		return ui.presence(function(): string
			local c = now()
			if not c then
				return "missing"
			end
			local keys: { string } = {}
			for _, e in c.entries do
				table.insert(keys, e.chat)
			end
			return `{if wide() then "row" else "stack"}|{table.concat(keys, ",")}`
		end, function(k: string): Node
			local c = now()
			if k == "missing" or not c then
				return ds.EmptyState {
					icon = "split-columns",
					title = ui.t("chat.compare.page.missing"),
					body = ui.t("chat.compare.page.missing_body"),
				}
			end
			local row = string.sub(k, 1, 4) == "row|"
			local cards: { Node } = {}
			for _, e in c.entries do
				table.insert(cards, card(e, row))
			end
			return ui.column {
				w_full = true,
				gap = "$space.6",
				-- The entries, and under them the reviewer who weighs them.
				ui.column {
					w_full = true,
					gap = "$space.4",
					-- The cards' heights match while side by side.
					if row
						then ui.row { id = "compare-entries", w_full = true, gap = "$space.3", items = "stretch", table.unpack(cards) }
						else ui.column { id = "compare-entries", w_full = true, gap = "$space.3", table.unpack(cards) },
					verdict_section(),
				},
				changes_section(),
			}
		end, { w_full = true })
	end

	return ui.column {
		id = "compare-page",
		w_full = true,
		h_full = true,
		min_h = 0,
		pick_dialog,
		ui.scroll {
			id = "compare-scroll",
			w_full = true,
			grow = 1,
			min_h = 0,
			ui.column {
				w_full = true,
				items = "center",
				px = "$space.6",
				pt = "$space.6",
				pb = "$space.6",
				ui.column {
					id = "compare-column",
					w_full = true,
					max_w = 1200,
					gap = "$space.5",
					on_resize = function(size: any)
						if size.w >= 1 and math.abs(width:peek() - size.w) >= 1 then
							width:set(size.w)
						end
					end,
					-- What was asked, of how many.
					ui.column {
						w_full = true,
						gap = "$space.1",
						ds.Text {
							function(): string
								local c = now()
								return if c and c.title and c.title ~= "" then c.title elseif c and c.prompt then c.prompt else ui.t("chat.compare.page.title"):get()
							end,
							id = "compare-title",
							style = "heading",
							text_size = "$font.size.xl",
							line_height = "$font.line.xl",
							weight = "$font.weight.semibold",
							role = "heading",
							literal = true,
							truncate = true,
						},
						ds.Text {
							function(): string
								local c = now()
								return ui.t("chat.compare.page.models", { n = if c then #c.entries else 0 }):get()
							end,
							id = "compare-caption",
							style = "caption",
							tone = "tertiary",
							literal = true,
						},
					},
					body(),
				},
			},
		},
	}
end

return M
