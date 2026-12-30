--!strict
-- Moving a chat to another of the person's devices (account/move_chat, target/polish/VERTRAG-UMZUG.md).
-- `M.entries` puts "Move to…" in a chat's menus (the sidebar's, its tab's), `M.palette` in the command palette; both open `M.Dialog`: one look, one choice — where to, into which folder, what goes along and what stays, what happens on the way, and what stands in the way with the way out where there is one.
-- `M.Status` stands above the composer while the chat moves (with Cancel), and after a move that failed or was cancelled (with Try again); `M.Line` is the transcript's "Moved to Studio".
-- A device whose Wavex doesn't move chats shows nothing of this, and one it can't go to says why.

local ds = require("@ds")
local move_chat = require("@account/move_chat")
local material = require("@ds/material")
local git = require("@ds/git")
local control = require("@ds/control")

local M = {}

-- The dialog -----------------------------------------------------------------

export type Target = { chat: string, from: string?, title: string }

local open = ui.state("chat_move_open", false)
local target = ui.state("chat_move_target", nil :: Target?)
local to = ui.state("chat_move_to", "")
local plan = ui.state("chat_move_plan", nil :: move_chat.Plan?)
local planning = ui.state("chat_move_planning", false)
local plan_error = ui.state("chat_move_plan_error", "")
local folder = ui.state("chat_move_folder", "")
local starting = ui.state("chat_move_starting", false)
local start_error = ui.state("chat_move_start_error", "")
local skipped_open = ui.state("chat_move_skipped_open", false)
-- The reply under way stops first: only once the person ticked it (`confirm_turn_stop`). `stop_asked`: the engine refused a start because a reply began after the plan.
local stop_ok = ui.state("chat_move_stop_ok", false)
local stop_asked = ui.state("chat_move_stop_asked", false)
-- Each ask counts: an answer to one asked before is let go.
local asked = 0

local function chat_of(id: string): any?
	local ok, sessions = pcall(require, "@account/sessions")
	if not ok then
		return nil
	end
	local now = (sessions :: any).now:get()
	for _, c in (if now then now.chats or {} else {}) do
		if c.id == id then
			return c
		end
	end
	return nil
end

local function name(device: string?): string
	return move_chat.name_of(device) or ui.t("chat.move.another_device"):get()
end

local function reason(why: string?): string?
	if why == "offline" then
		return ui.t("chat.move.why_offline"):get()
	elseif why == "oldWavex" then
		return ui.t("chat.move.why_old"):get()
	end
	return nil
end

-- Asks the chat's device what moving there would do.
local function ask()
	local t = target:peek()
	local where = to:peek()
	asked += 1
	local mine = asked
	plan:set(nil)
	plan_error:set("")
	start_error:set("")
	skipped_open:set(false)
	stop_ok:set(false)
	stop_asked:set(false)
	if not t or where == "" then
		planning:set(false)
		return
	end
	planning:set(true)
	local answer = move_chat.plan(t.chat, where, t.from)
	local function failed(why: any)
		if mine ~= asked then
			return
		end
		planning:set(false)
		local said = if type(why) == "table" then why.message else why
		plan_error:set(if type(said) == "string" and said ~= "" then said else "failed")
	end
	if not answer then
		failed("unsupported")
		return
	end
	answer:after(function(p: any)
		if mine ~= asked then
			return
		end
		planning:set(false)
		plan:set(p)
		folder:set(if p and p.folder and type(p.folder.path) == "string" then p.folder.path else "")
	end, failed)
end

-- Opens the dialog for the chat, on `where` or the first device that can take it.
function M.open(chat: string, where: string?)
	local c = chat_of(chat)
	local from = if c then c.device else nil
	target:set({ chat = chat, from = from, title = if c then c.title else "" })
	local first = where
	if not first then
		for _, p in move_chat.places(from) do
			if not p.why then
				first = p.id
				break
			end
		end
	end
	to:set(first or "")
	open:set(true)
	ask()
end

-- What would go along: "3 commits and 7 changed files", or nothing.
function M.changes_words(p: move_chat.Plan): string?
	local c = p.changes
	local commits = math.floor(c.ahead or 0)
	local files = math.floor(c.files or 0)
	if commits > 0 and files > 0 then
		return ui.t("chat.move.commits_and_files", { commits = ui.t("chat.move.commits", { n = commits }):get(), files = ui.t("chat.move.files", { n = files }):get() }):get()
	elseif commits > 0 then
		return ui.t("chat.move.commits", { n = commits }):get()
	elseif files > 0 then
		return ui.t("chat.move.files", { n = files }):get()
	end
	return nil
end

-- The folder needs a path given: none found there, or the project is copied there.
local function asks_folder(p: move_chat.Plan): boolean
	return p.folder.state == "none" or p.folder.state == "clone"
end

local function blockers(p: move_chat.Plan?): { string }
	if not p then
		return {}
	end
	local out: { string } = {}
	local comparison = false
	for _, reason in p.reasons or {} do
		if reason.code == "comparison" then
			comparison = true
		end
	end
	for _, b in p.blockers do
		if comparison and b == "conflict" then
			continue
		end
		-- A folder typed in answers "no folder".
		if not (b == "noFolder" and string.match(folder:get(), "%S") ~= nil) then
			table.insert(out, b)
		end
	end
	return out
end

-- A line of what happens: its words, quiet, on the dialog's edge.
local function said(words: string | () -> string, id: string?): Node
	return ds.Text { words :: any, id = id, style = "body", tone = "secondary", wrap = true }
end

-- Whether the reply under way must be stopped first: the plan says a turn runs, or the engine said so at the start.
local function stops_turn(p: move_chat.Plan?): boolean
	if stop_asked:get() then
		return true
	end
	if not p then
		return false
	end
	if p.busy then
		return true
	end
	for _, w in p.warnings do
		if w == "turnStops" then
			return true
		end
	end
	return false
end

local REASON_CODES: { [string]: boolean } = {
	comparison = true,
	detachedHead = true,
	gitOperation = true,
	unmerged = true,
	submodule = true,
	noCommonCommit = true,
	tooLarge = true,
	unsupportedFile = true,
	sourceChanged = true,
	noSpace = true,
	cloneFailed = true,
	other = true,
}
-- Those the person sets right here or there, then looks again.
local LOOK_AGAIN: { [string]: boolean } = {
	detachedHead = true,
	gitOperation = true,
	unmerged = true,
	noCommonCommit = true,
	tooLarge = true,
	unsupportedFile = true,
	sourceChanged = true,
	noSpace = true,
}

-- One clear sentence of what stands in the way and what to do: a plan's `reasons`, or a failed move's.
function M.reason_words(r: { code: string, path: string? }, device: string?, repo: string?): string
	local code = if REASON_CODES[r.code] then r.code else "other"
	local key = if r.path and (code == "tooLarge" or code == "unsupportedFile") then `chat.move.reason.{code}_path` else `chat.move.reason.{code}`
	if code == "cloneFailed" and (repo == nil or repo == "") then
		key = "chat.move.reason.cloneFailed_plain"
	end
	return ui.t(key, { device = name(device), path = r.path or "", repo = repo or "" }):get()
end

-- A problem in a line: the mark, and what stands in the way and what to do. One "Check again" stands under them all.
local function problem_row(id: string, words: string, action: Node?): Node
	return ui.row {
		id = id,
		w_full = true,
		gap = "$space.2",
		items = "start",
		ui.div { shrink = 0, h = "$font.line.md", items = "center", color = "$wavex.tone.warning.ink", ds.Icon { name = "danger-triangle", size = 14 } },
		ui.column {
			grow = 1,
			min_w = 0,
			gap = "$space.1",
			items = "start",
			ds.Text { words, style = "body", wrap = true },
			action,
		},
	}
end

local function reason_row(r: { code: string, path: string? }, p: move_chat.Plan): Node
	return problem_row(`chat-move-reason-{r.code}`, M.reason_words(r, p.to, p.folder.repo))
end

-- Whether looking again may clear a blocker: the person sets it right there, then checks.
local CHECK_BLOCKERS: { [string]: boolean } = { offline = true, targetDirty = true, conflict = true }

-- What stands in the way, and, where Wavex has a way out other than looking again, that way.
local function blocker_row(b: string, p: move_chat.Plan): Node
	local there = name(p.to)
	local agent = p.agent.label or ui.t("chat.move.the_agent"):get()
	local words = ui.t(`chat.move.blocker.{b}`, { device = there, agent = agent }):get()
	local action: Node? = nil
	if b == "agentMissing" or b == "agentSignedOut" then
		action = ds.Button {
			ui.t(if b == "agentMissing" then "chat.move.set_up_there" else "chat.move.sign_in_there", { device = there }),
			size = "sm",
			tone = "secondary",
			on_click = function()
				open:set(false)
				pcall(function()
					require("@account/agents").target(p.to)
					require("@app/screens/shell/route").settings("providers")
				end)
			end,
		}
	end
	return problem_row(`chat-move-blocker-{b}`, words, action)
end

-- Whether any problem in the plan clears by looking again.
local function looks_again(p: move_chat.Plan?): boolean
	if not p then
		return false
	end
	for _, b in blockers(p) do
		if CHECK_BLOCKERS[b] then
			return true
		end
	end
	for _, r in p.reasons or {} do
		if LOOK_AGAIN[r.code] then
			return true
		end
	end
	return false
end

-- A fact of the move: what it is about on the left, quiet; what it is on the right.
local FACT_W = 88
local function fact(key: string, ...: Node?): Node
	return ui.row {
		w_full = true,
		gap = "$space.3",
		items = "start",
		ds.Text { ui.t(`chat.move.fact.{key}`), style = "body", tone = "tertiary", w = FACT_W, shrink = 0 },
		ui.column { grow = 1, min_w = 0, gap = "$space.1", items = "start", ... },
	}
end

local SKIPPED: { [string]: string } = {
	tooLarge = "chat.move.skipped_large",
	ignored = "chat.move.skipped_ignored",
	secret = "chat.move.skipped_secret",
}

local function plan_view(p: move_chat.Plan): Node
	local agent = p.agent.label or ui.t("chat.move.the_agent"):get()
	local facts: { Node } = {}
	-- Where it works there.
	if p.folder.state == "same" or p.folder.state == "found" then
		table.insert(facts, fact("works", said(ui.t("chat.move.folder_copy", { path = p.folder.path or "" }):get(), "chat-move-folder")))
	elseif p.folder.state == "clone" then
		table.insert(facts, fact("works", said(ui.t("chat.move.folder_clone", { repo = p.folder.repo or "" }):get(), "chat-move-folder")))
	end
	-- What goes along: the chat always, its work when there is some.
	local changes = M.changes_words(p)
	local branch = p.changes.branch
	table.insert(facts, fact(
		"takes",
		ui.row {
			w_full = true,
			gap = "$space.1",
			items = "start",
			flex_wrap = true,
			said(if changes
				then ui.t(if branch then "chat.move.takes_on" else "chat.move.takes", { what = changes }):get()
				else ui.t("chat.move.takes_nothing"):get(), "chat-move-changes"),
			-- The branch in one piece: on the line, or whole on the next.
			if changes and branch
				then ds.Text { ui.t("chat.move.branch_on", { branch = branch }):get(), id = "chat-move-branch", style = "body", tone = "secondary", shrink = 0 }
				else nil,
		}
	))
	-- What stays: the folder here as it is, and the files that don't go, folded.
	local skipped = p.changes.skipped
	table.insert(facts, fact(
		"stays",
		ui.row {
			w_full = true,
			gap = "$space.1",
			items = "start",
			flex_wrap = true,
			said(ui.t("chat.move.stays_folder"):get(), "chat-move-stays-folder"),
			-- The files that stay, as words on the line that unfold: no button's height to set the line apart.
			if #skipped > 0
				then ui.button {
					id = "chat-move-stays",
					label = ui.t("chat.move.stays", { n = #skipped }),
					expanded = skipped_open,
					items = "center",
					gap = "$space.1",
					px = "$space.1",
					py = 0,
					rounded = "$radius.sm",
					bg = "#00000000",
					color = "$text.primary",
					hover = { bg = "$hover" },
					active = { bg = "$pressed" },
					focus = control.ring,
					cursor = "pointer",
					selectable = false,
					on_click = function()
						skipped_open:set(not skipped_open:peek())
					end,
					ui.text { ui.t("chat.move.stays_files", { n = #skipped }), text_size = "$font.size.md", line_height = "$font.line.md" },
					git.chevron(function(): number
						return git.fold_angle(skipped_open:get())
					end, 12),
				}
				else nil,
		},
		if #skipped > 0
			then ui.show(function(): boolean
				return skipped_open:get()
			end, function(): Node
				local rows: { Node } = {}
				for _, sk in skipped do
					table.insert(rows, ui.row {
						w_full = true,
						gap = "$space.2",
						ui.text { sk.path, literal = true, grow = 1, min_w = 0, text_size = "$font.size.sm", line_height = "$font.line.sm", color = "$text.primary" },
						ui.text { ui.t(SKIPPED[sk.why] or SKIPPED.ignored), shrink = 0, text_size = "$font.size.sm", line_height = "$font.line.sm", color = "$text.tertiary" },
					})
				end
				return ui.column { id = "chat-move-skipped-list", w_full = true, gap = "$space.1", table.unpack(rows) }
			end)
			else nil
	))
	-- What the agent there does differently.
	local notes: { Node } = {}
	for _, w in p.warnings do
		if w ~= "changesLeft" and w ~= "turnStops" then
			table.insert(notes, said(ui.t(`chat.move.warning.{w}`, { agent = agent }):get(), `chat-move-warning-{w}`))
		end
	end
	if #notes > 0 then
		table.insert(facts, fact("agent", table.unpack(notes)))
	end
	return ui.column {
		w_full = true,
		gap = "$space.4",
		ui.column { id = "chat-move-facts", w_full = true, gap = "$space.2", table.unpack(facts) },
		ui.show(function(): boolean
			return asks_folder(p)
		end, function(): Node
			local there = name(p.to)
			return ds.TextField {
				id = "chat-move-folder-field",
				value = folder,
				label = ui.t("chat.move.folder_label", { device = there }),
				placeholder = ui.t(if p.folder.state == "clone" then "chat.move.folder_clone_placeholder" else "chat.move.folder_placeholder"),
				w_full = true,
			}
		end),
		-- What stands in the way, each in a line, and one look again for them all.
		ui.show(function(): boolean
			return #blockers(plan:get()) > 0 or #(p.reasons or {}) > 0
		end, function(): Node
			local rows: { Node } = {}
			for _, r in p.reasons or {} do
				table.insert(rows, reason_row(r, p))
			end
			return ui.column {
				id = "chat-move-problems",
				w_full = true,
				gap = "$space.2",
				items = "start",
				ui.show(function(): boolean
					return #blockers(plan:get()) > 0
				end, function(): Node
					return ui.column {
						id = "chat-move-blockers",
						w_full = true,
						gap = "$space.2",
						ui.each(ui.computed(function(): { string }
							return blockers(plan:get())
						end), function(b: string): Node
							return blocker_row(b, p)
						end, { key = function(b: string): string
							return b
						end }),
					}
				end),
				if #rows > 0 then ui.column { id = "chat-move-reasons", w_full = true, gap = "$space.2", table.unpack(rows) } else nil,
				ui.show(function(): boolean
					return looks_again(plan:get())
				end, function(): Node
					return ds.Button { ui.t("chat.move.check_again"), id = "chat-move-check-again", size = "sm", tone = "secondary", on_click = ask }
				end),
			}
		end),
		-- A reply under way stops first, once the person says so.
		ui.show(function(): boolean
			return stops_turn(p)
		end, function(): Node
			return ds.Checkbox {
				value = stop_ok,
				label = ui.t("chat.move.stop_turn"),
			}
		end),
	}
end

function M.Dialog(): Node
	return ds.Dialog {
		open = open,
		size = "md",
		hold = function(): boolean
			return starting:get()
		end,
		title = function(): string
			local t = target:get()
			return if t and t.title ~= "" then ui.t("chat.move.title_named", { title = t.title }):get() else ui.t("chat.move.title"):get()
		end,
		confirm = {
			label = function(): string
				if starting:get() then
					return ui.t("chat.move.starting"):get()
				end
				local where = to:get()
				return if where ~= "" then ui.t("chat.move.confirm", { device = name(where) }):get() else ui.t("chat.move.confirm_any"):get()
			end,
			keep_open = true,
			busy = function(): boolean
				return starting:get()
			end,
			disabled = function(): boolean
				local p = plan:get()
				if planning:get() or not p or #blockers(p) > 0 or #(p.reasons or {}) > 0 then
					return true
				end
				if stops_turn(p) and not stop_ok:get() then
					return true
				end
				return asks_folder(p) and string.match(folder:get(), "%S") == nil
			end,
			on_click = function()
				local t, p = target:peek(), plan:peek()
				if not t or not p or starting:peek() then
					return
				end
				starting:set(true)
				start_error:set("")
				local path = string.match(folder:peek(), "^%s*(.-)%s*$")
				local confirmed = stops_turn(p) and stop_ok:peek()
				local answer = move_chat.start(t.chat, p.to, t.from, if path ~= "" and path ~= p.folder.path or asks_folder(p) then path else nil, true, confirmed)
				local function failed(why: any)
					starting:set(false)
					local w = if type(why) == "table" then why.message else why
					w = if type(w) == "string" and w ~= "" then w else "failed"
					-- A reply began after the plan: ask to stop it, then move.
					if string.find(w, "turnStops", 1, true) then
						stop_asked:set(true)
						stop_ok:set(false)
					end
					start_error:set(w)
				end
				if not answer then
					failed("unsupported")
					return
				end
				answer:after(function()
					starting:set(false)
					open:set(false)
				end, failed)
			end,
		},
		ui.column {
			id = "chat-move-dialog",
			w_full = true,
			gap = "$space.4",
			ds.Select {
				value = to,
				label = ui.t("chat.move.to"),
				options = function(): { any }
					local t = target:get()
					local out: { any } = {}
					for _, place in move_chat.places(if t then t.from else nil) do
						table.insert(out, {
							value = place.id,
							label = place.name,
							icon = if place.cloud then "cloud" else "laptop",
							disabled = place.why ~= nil,
							description = reason(place.why),
						})
					end
					return out
				end,
				on_change = function()
					ask()
				end,
				w_full = true,
			},
			ui.presence(function(): string
				if planning:get() then
					return "planning"
				elseif plan_error:get() ~= "" then
					return "error"
				end
				local p = plan:get()
				return if p then `plan|{p.to}` else ""
			end, function(k: string): Node
				if k == "planning" then
					return ui.column {
						id = "chat-move-planning",
						w_full = true,
						gap = "$space.2",
						said(function(): string
							return ui.t("chat.move.planning", { device = name(to:get()) }):get()
						end),
						ds.ProgressBar { value = nil, size = "thin", w_full = true, label = ui.t("chat.move.planning_short") },
					}
				elseif k == "error" then
					return ui.column {
						id = "chat-move-plan-error",
						w_full = true,
						gap = "$space.2",
						items = "start",
						said(function(): string
							local t = target:get()
							return ui.t(if plan_error:get() == "offline" then "chat.move.couldnt_ask_offline" else "chat.move.couldnt_ask", { device = name(if t then t.from else nil) }):get()
						end),
						ds.Button { ui.t("chat.move.try_again"), size = "sm", tone = "secondary", on_click = ask },
					}
				end
				local p = plan:peek()
				return if p then plan_view(p) else ui.div {}
			end, { w_full = true }),
			ui.show(function(): boolean
				return start_error:get() ~= ""
			end, function(): Node
				return ds.Text {
					function(): string
						return ui.t(if string.find(start_error:get(), "turnStops", 1, true) then "chat.move.turn_began" else "chat.move.couldnt_start"):get()
					end,
					id = "chat-move-start-error",
					style = "caption",
					tone = "danger",
					wrap = true,
				}
			end),
		},
	}
end

-- Menus ------------------------------------------------------------------------

-- "Move to…" with the person's devices, each it can't go to with why; nothing where the chat's device doesn't move chats, or while it moves.
function M.entries(chat: string, from: string?): { any }
	if not move_chat.can_leave(from) or move_chat.moving(chat) then
		return {}
	end
	local places = move_chat.places(from)
	if #places == 0 then
		return {}
	end
	local devices: { any } = {}
	for _, p in places do
		table.insert(devices, {
			label = p.name,
			icon = if p.cloud then "cloud" else "laptop",
			disabled = reason(p.why),
			on_select = function()
				M.open(chat, p.id)
			end,
		})
	end
	return { { label = ui.t("chat.move.menu"):get(), icon = "arrow-right", submenu = devices } }
end

-- The command palette's: one row per device the chat can go to.
function M.palette(chat: string, from: string?): { any }
	if not move_chat.can_leave(from) or move_chat.moving(chat) then
		return {}
	end
	local out: { any } = {}
	for _, p in move_chat.places(from) do
		if not p.why then
			table.insert(out, {
				id = `a-move-{p.id}`,
				label = ui.t("chat.move.palette", { device = p.name }):get(),
				icon = "arrow-right",
				keywords = "move device computer cloud transfer hand over",
				run = function()
					M.open(chat, p.id)
				end,
			})
		end
	end
	return out
end

-- In the chat ------------------------------------------------------------------

export type StatusProps = { chat: () -> string?, device: (() -> string?)? }

-- A failed or cancelled move put away, by chat: when it started.
local put_away = ui.state("chat_move_put_away", {} :: { [string]: number })

local function bytes(n: number): string
	if n >= 1024 * 1024 * 1024 then
		return string.format("%.1f GB", n / (1024 * 1024 * 1024))
	elseif n >= 1024 * 1024 then
		return string.format("%.1f MB", n / (1024 * 1024))
	end
	return `{math.max(1, math.floor(n / 1024 + 0.5))} KB`
end

-- The words of a move under way, or of how it ended.
function M.words(m: move_chat.Move): string
	local there = name(m.to)
	if m.state == "sending" and (m.total or 0) > 0 then
		return ui.t("chat.move.sending", { device = there, sent = bytes(m.sent or 0), total = bytes(m.total) }):get()
	elseif m.state == "failed" or m.state == "cancelled" or m.state == "done" or m.state == "applying" or m.state == "preparing" then
		return ui.t(`chat.move.state.{m.state}`, { device = there }):get()
	end
	return ui.t("chat.move.state.preparing", { device = there }):get()
end

-- The move `M.Status` shows for the chat, if any: one under way, or one that failed and isn't put away. The composer asks, so nothing else stands beside it.
function M.shown(chat: string?): move_chat.Move?
	local m = move_chat.of(chat)
	if not m or m.state == "done" then
		return nil
	end
	if (m.state == "failed" or m.state == "cancelled") and put_away:get()[m.chat] == (m.started_at or 0) then
		return nil
	end
	return m
end

function M.Status(p: StatusProps): Node
	local release: (() -> ())? = nil
	ui.effect(function()
		local chat = p.chat()
		local device = if p.device then p.device() else nil
		if release then
			release()
			release = nil
		end
		if chat and chat ~= "" then
			release = move_chat.watch(chat, device)
		end
	end)
	ui.on_cleanup(function()
		if release then
			release()
			release = nil
		end
	end)
	local function shown(): move_chat.Move?
		return M.shown(p.chat())
	end
	return ui.presence(function(): string
		local m = shown()
		return if m then `{m.chat}|{m.state}|{m.to}` else ""
	end, function(k: string): Node
		local first = shown()
		if k == "" or not first then
			return ui.div {}
		end
		local m0 = first :: move_chat.Move
		local ended = m0.state == "failed" or m0.state == "cancelled"
		local function now(): move_chat.Move
			return move_chat.of(m0.chat) or m0
		end
		return ui.column {
			w_full = true,
			pb = "$space.2",
			ui.column {
				id = "chat-move-status",
				w_full = true,
				px = "$space.4",
				py = "$space.3",
				gap = "$space.2",
				rounded = "$wavex.composer.radius",
				border = 1,
				border_color = "$wavex.composer.edge",
				-- The composer's own surface, as it stands under it.
				bg = material.composer.bg,
				backdrop_blur = material.composer.blur,
				shadow = material.composer.shadow,
				role = "status",
				ui.row {
					w_full = true,
					gap = "$space.3",
					items = "center",
					ui.column {
						grow = 1,
						min_w = 0,
						gap = "$wavex.space.hair",
						ui.text {
							function(): string
								return M.words(now())
							end,
							id = "chat-move-words",
							literal = true,
							wrap = true,
							text_size = "$font.size.md",
							line_height = "$font.line.md",
							color = "$text.primary",
						},
						if ended
							then ui.text {
								function(): string
									local m = now()
									local d = m.detail
									-- What stood in the way, in a sentence of what to do, before the device's own words.
									local why: { string } = {}
									for _, r in m.reasons or {} do
										table.insert(why, M.reason_words(r, m.to))
									end
									if #why == 0 and type(m.error) == "string" and REASON_CODES[m.error] then
										table.insert(why, M.reason_words({ code = m.error }, m.to))
									end
									if #why > 0 then
										d = table.concat(why, " ")
									end
									local here = ui.t("chat.move.unchanged"):get()
									return if type(d) == "string" and d ~= "" then `{d} {here}` else here
								end,
								id = "chat-move-detail",
								literal = true,
								wrap = true,
								text_size = "$font.size.sm",
								line_height = "$font.line.sm",
								color = "$text.secondary",
							}
							else nil,
					},
					if ended
						then ui.row {
							gap = "$space.1",
							items = "center",
							shrink = 0,
							if m0.state == "failed"
								then ds.Button {
									ui.t("chat.move.try_again"),
									size = "sm",
									tone = "secondary",
									on_click = function()
										M.open(m0.chat, m0.to)
									end,
								}
								else nil,
							ds.IconButton {
								icon = "close",
								label = ui.t("chat.move.put_away"),
								size = "sm",
								tone = "quiet",
								on_click = function()
									put_away:set_key({ m0.chat }, m0.started_at or 0)
								end,
							},
						}
						else ds.Button {
							ui.t("chat.move.cancel"),
							size = "sm",
							tone = "ghost",
							shrink = 0,
							on_click = function()
								move_chat.cancel(m0.chat, if p.device then p.device() else nil)
							end,
						},
				},
				if not ended
					then ds.ProgressBar {
						value = function(): number?
							local m = now()
							if m.state == "sending" and (m.total or 0) > 0 then
								return math.clamp((m.sent or 0) / m.total, 0, 1)
							end
							return nil
						end,
						size = "thin",
						w_full = true,
						label = ui.t("chat.move.progress"),
					}
					else nil,
			},
		}
	end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 160 }, exit = { opacity = 0, duration = 120 } })
end

-- The transcript's line after a move: quiet, on the text's edge. `named`: the device's name as the engine noted it, for one no longer listed.
function M.Line(device: string?, named: string?): Node
	return ui.row {
		id = "chat-move-moved",
		w_full = true,
		gap = "$space.2",
		items = "center",
		color = "$text.tertiary",
		ds.Icon { name = "arrow-right", size = 14 },
		ui.text {
			function(): string
				return ui.t("chat.move.moved", { device = move_chat.name_of(device) or (if named and named ~= "" then named else name(device)) }):get()
			end,
			wrap = true,
			grow = 1,
			min_w = 0,
			text_size = "$font.size.sm",
			line_height = "$font.line.sm",
			color = "$text.tertiary",
		},
	}
end

-- Whether the composer is held: the chat moves. Its draft stays.
function M.holds(chat: string?): boolean
	return move_chat.moving(chat)
end

return M
