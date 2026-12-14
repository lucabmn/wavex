-- A decision belongs to one mounted card and one read from its local holder.
-- Show the whole response before offering the second, committing click.
local ds = require("@ds")
local auth = require("@account/auth")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local mcp = require("@account/mcp")
local text = require("@app/screens/settings/agent_text")
local request = require("@app/screens/settings/mcp_request")

local M = {}
local LABEL = "agents.requests.review."
local FACT = "settings.mcp.requests.facts."

local AGENT_TITLE: { [string]: string } = {
	create = "agents.requests.title.create",
	update = "agents.requests.title.update",
	archive = "agents.requests.title.archive",
	delete = "agents.requests.title.delete",
	allowIntegration = "agents.requests.title.allowIntegration",
	allowMcpServer = "agents.requests.title.allowMcpServer",
}

local function same(a: any, b: any): boolean
	if a == b then
		return true
	end
	if type(a) ~= "table" or type(b) ~= "table" then
		return false
	end
	for k, value in a do
		if not same(value, b[k]) then
			return false
		end
	end
	for k in b do
		if a[k] == nil then
			return false
		end
	end
	return true
end

-- Rebuild the static parts (including reasons and patch lines) on same-id
-- replacement. Do not copy the command or instructions into a node key.
function M.key(): (any) -> string
	local previous: { [string]: any } = {}
	local generation = 0
	return function(row: any): string
		local kept = previous[row.id]
		if not kept or not same(kept.row, row) then
			generation += 1
			kept = { row = row, key = tostring(generation) }
			previous[row.id] = kept
		end
		return kept.key
	end
end

-- The holder recomputes names and previous values. The actual change, its
-- author and its destination still have to match the pending item.
local function matches(kind: string, a: any, b: any): boolean
	if kind == "mcp" then
		return same(a, b)
	end
	for _, key in { "id", "status", "targetId", "byAgentId", "chatId", "reason", "reach", "at" } do
		if a[key] ~= b[key] then
			return false
		end
	end
	if b.kind == nil then
		return true -- a newer change can only be declined
	end
	if a.kind ~= b.kind then
		return false
	end
	if a.kind == "create" or a.kind == "update" then
		if #(a.lines or {}) ~= #(b.lines or {}) then
			return false
		end
		for i, line in a.lines or {} do
			local other = b.lines[i]
			if line.field ~= other.field or line.value ~= other.value then
				return false
			end
		end
	end
	return true
end

local function context(kind: string, row: any): any
	local now = sessions.now:get()
	local account = auth.account:get()
	local target = roster.agent(row.targetId)
	local chats: any = {}
	local function include(id: string?)
		if not id then
			return
		end
		local function find(rows: { any }): boolean
			for _, c in rows do
				if c.id == id then
					chats[id] = { id = id, title = c.title, device = c.device, agent_id = c.agent_id, parent = c.parent }
					return true
				end
			end
			return false
		end
		if find(now.chats) or find(now.archived or {}) then
			return
		end
		for _, children in now.children or {} do
			if find(children) then
				return
			end
		end
	end
	include(if target then target.mainChatId else nil)
	local nextId = row.chatId
	local asker = row.byAgentId
	for _ = 1, 16 do
		include(nextId)
		local chat = chats[nextId]
		if not chat then
			break
		end
		if chat.agent_id then
			asker = chat.agent_id
			break
		end
		nextId = chat.parent
	end
	local list = if kind == "mcp" then mcp.now:get().requests else roster.requests:get().requests
	local count = 0
	for _, item in list or {} do
		if item.id == row.id then
			count += 1
		end
	end
	local servers = if kind == "mcp" or row.kind == "allowMcpServer" then mcp.now:get() else nil
	return {
		ready = now.state == "ready" and count == 1 and row.status == "pending",
		here = now.here, computer = request.computer(), account = account, row = row, chats = chats,
		asker = roster.agent(asker), target = target, groups = roster.groups:get(),
		servers = if servers then servers.servers else nil, presets = if servers then servers.presets else nil,
	}
end

local function details(card: any, view: any): Node
	local nodes: { Node } = {}
	local function add(key: string, value: string?, mono: boolean?)
		if not value or value == "" then
			return
		end
		table.insert(nodes, ui.column {
			w_full = true, gap = "$space.1",
			ds.Text { ui.t(key), style = "label", tone = "tertiary", wrap = true },
			ds.Text { value, style = if mono then "mono" else "body", literal = true, wrap = true, selectable = true },
		})
	end
	local function note(key: string)
		table.insert(nodes, ds.Text { ui.t(key), style = "caption", tone = "danger", wrap = true })
	end
	local r = card.row
	local chat = view.chats[r.chatId]
	local who = if view.asker then text.shown(view.asker.name) elseif chat then text.shown(chat.title) else ui.t("agents.requests.a_chat"):get()
	local title: string
	if card.kind == "agent" then
		local reach = text.shown(r.reach)
		local own = r.kind == "update" and r.targetId ~= nil and r.targetId == r.byAgentId
		local key = if own then "agents.requests.title.self" else AGENT_TITLE[r.kind] or "agents.requests.title.unknown"
		title = ui.t(key, {
			who = who, name = text.shown(r.agentName), app = reach, server = reach,
		}):get()
	else
		local name = text.shown(r.title)
		if r.action == "add" then
			title = ui.t("settings.mcp.requests.add", { name = name }):get()
		elseif r.action == "remove" then
			title = ui.t("settings.mcp.requests.remove", { name = name }):get()
		elseif r.action == "setEnabled" and type(r.enabled) == "boolean" then
			title = ui.t(if r.enabled then "settings.mcp.requests.enable" else "settings.mcp.requests.disable", { name = name }):get()
		else
			title = ui.t("agents.requests.title.unknown", { who = who }):get()
		end
	end
	table.insert(nodes, ds.Text { title, literal = true, style = "heading", wrap = true })
	add(LABEL .. "request", text.shown(r.id))
	add(FACT .. "computer", text.shown(view.computer) .. " (" .. text.shown(view.here) .. ")")
	add(FACT .. "asked_by", if view.asker then who .. " (" .. text.shown(view.asker.id) .. ")" else who)
	if r.chatId then
		add(LABEL .. "chat", if chat then text.shown(chat.title) .. " (" .. text.shown(r.chatId) .. ")" else text.shown(r.chatId))
	end
	add(LABEL .. "reason", text.shown(r.reason))
	if card.kind == "agent" then
		add(LABEL .. "agent", text.shown(r.targetId))
		if card.target then
			add(LABEL .. "target", text.shown(card.target.name))
			add(LABEL .. "machine", text.shown(card.target.machine or card.target.home))
		end
		if r.kind == "archive" or r.kind == "delete" then
			local cloud = card.target and card.target.place == "cloud"
			note(if cloud then "agents.cloud." .. r.kind else "agents.requests." .. r.kind .. "_note")
		elseif r.kind == "allowIntegration" then
			add(LABEL .. "integration", text.shown(r.reach))
		end
		for _, line in r.lines or {} do
			local function value(v: string): string
				return if v == "" then ui.t("agents.requests.nothing"):get() elseif line.field == "instructions" then text.multiline(v) else text.shown(v)
			end
			local key = if line.field == "groupId" then LABEL .. "group" else "agents.requests.field." .. line.field
			add(key, value(line.value))
			if line.before ~= nil then
				table.insert(nodes, ds.Text { ui.t("agents.requests.was", { before = value(line.before) }), literal = true, wrap = true, style = "caption" })
			end
		end
	end
	local s, p = card.server, card.preset
	if card.kind == "mcp" or s then
		add(LABEL .. "server", text.shown(if s then s.id else r.server))
		add("agents.requests.field.name", text.shown(if s then s.name else r.name))
		local change = if card.kind == "mcp" then r else { action = "setEnabled", enabled = true, server = r.reach }
		for _, fact in request.facts(change, card) do
			if fact.key ~= "computer" then
				add(FACT .. fact.key, fact.value, fact.mono)
			end
		end
		if p then
			add(FACT .. "preset", text.shown(p.id))
		end
		local method = if s then s.authKind elseif p then p.authKind elseif r.url then r.authKind or "oauth" else r.authKind
		add(LABEL .. "auth", text.shown(method))
		if s then
			for _, scope in s.scopes or {} do
				add(LABEL .. "permission", text.shown(scope))
			end
		end
		if request.runs_here(change) or (s and s.transport == "stdio" and change.enabled) then
			note(FACT .. "local_note")
		end
	end
	return ui.column { w_full = true, gap = "$space.2", table.unpack(nodes) }
end

function M.new(kind: string, now: State<any>): any
	local busy = ui.use_state(false)
	local failed = ui.use_state(false)
	local cards = ui.use_state({} :: { any })
	local current: any = nil
	local function clear()
		if current and current.token then
			ui.invoke("roster.dismiss_review", current.token)
		end
		current = nil
		cards:set({})
		busy:set(false)
	end
	local function valid(attempt: any): boolean
		return current == attempt and same(attempt.view, context(kind, now:get()))
	end
	local function changed(attempt: any)
		if current == attempt then
			clear()
			failed:set(true)
		end
	end
	ui.on_cleanup(clear)
	ui.effect(function()
		busy:get()
		cards:get()
		if current and not valid(current) then
			changed(current)
		end
	end)
	local function start(approve: boolean, done: (any) -> ())
		if current then
			return
		end
		local row = now:peek()
		local view = context(kind, row)
		if not view.ready then
			failed:set(true)
			return
		end
		local attempt: any = { view = view, approve = approve, done = done }
		current = attempt
		busy:set(true)
		failed:set(false)
		ui.call("roster.review_request", {
			kind = kind, id = row.id, approve = approve, here = view.here, chats = view.chats, row = row,
		}):after(function(card: any)
			if not valid(attempt) or not card or not card.token or card.kind ~= kind or card.id ~= row.id or not matches(kind, row, card.row) then
				if card and card.token then
					ui.invoke("roster.dismiss_review", card.token)
				end
				changed(attempt)
				return
			end
			attempt.token = card.token
			cards:set({ card })
			busy:set(false)
		end, function()
			changed(attempt)
		end)
	end
	local function review(card: any): Node
		local attempt = current
		local approve = attempt.approve
		local blocked = approve and (not card.canApprove or request.withheld(card.row) or request.withheld(card.server) or request.withheld(card.preset))
		local function confirm()
			if busy:peek() or blocked or not valid(attempt) or attempt.token ~= card.token then
				changed(attempt)
				return
			end
			busy:set(true)
			local resolve = if kind == "mcp" then mcp.resolve_request else roster.answer_request
			resolve(card.id, approve, card.token):after(function(result: any)
				if current == attempt then
					clear()
					attempt.done(result)
				end
			end, function()
				changed(attempt)
			end)
		end
		return ui.column {
			w_full = true, gap = "$space.3", px = "$space.3", py = "$space.3",
			details(card, attempt.view),
			if blocked then ds.Text { ui.t(LABEL .. "blocked"), wrap = true, tone = "secondary" } else nil,
			ui.row {
				w_full = true, justify = "end", gap = "$space.2",
				ds.Button { ui.t("common.cancel"), tone = "secondary", size = "sm", disabled = busy, on_click = clear },
				if not blocked then ds.Button {
					ui.t(if approve then LABEL .. "approve" else LABEL .. "decline"),
					size = "sm", busy = busy, on_click = confirm,
				} else nil,
			},
		}
	end
	local function wrap(preview: Node): Node
		return ui.column {
			w_full = true,
			ui.show(failed, ds.Text { ui.t(LABEL .. "changed"), wrap = true, tone = "danger" }),
			ui.show(function(): boolean return #cards:get() == 0 end, preview),
			ui.each(cards :: any, review, { key = function(c: any): string return c.token end, w_full = true }),
		}
	end
	return { start = start, wrap = wrap, busy = busy }
end

return M
