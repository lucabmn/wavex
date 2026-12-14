-- What agents ask to change about agents: a new one, one told something else, one let use one more integration or MCP server, one put away or deleted. Nothing happens until the person approves it here. All an agent wrote is shown with what would hide or turn it written out (`@app/screens/settings/agent_text`).

local ds = require("@ds")
local review = require("@app/screens/settings/request_review")
local toast = require("@ds/toast")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local private = require("@app/screens/agents/private_cloud")
local agent_text = require("@app/screens/settings/agent_text")

local M = {}

-- How many lines of a long value a card shows before it is opened, and once it is.
local CLOSED_LINES = 4
local OPEN_LINES = 2000

-- The kinds of request this version can describe. An engine newer than it may ask for others: those are named as
-- unknown and can only be declined, since no one should allow what the page can't say.
local KNOWN: { [string]: boolean } = {
	create = true,
	update = true,
	archive = true,
	allowIntegration = true,
	allowMcpServer = true,
	delete = true,
}

-- What a request for one more integration or MCP server names: the line the engine wrote for it (its name where the engine knows it), else its id.
local function reach_of(r: roster.AgentRequest): string
	for _, l in r.lines or {} do
		if l.field == "allowedIntegrations" or l.field == "allowedServers" then
			return l.value
		end
	end
	return r.reach or ""
end

-- Who asked: the agent, or the chat when it is no agent's.
local function asker(r: roster.AgentRequest): string
	local agent = roster.agent(r.byAgentId)
	if agent then
		return agent.name
	end
	for _, c in sessions.now:get().chats do
		if c.id == r.chatId and c.title ~= "" then
			return c.title
		end
	end
	return ui.t("agents.requests.a_chat"):get()
end

-- What a field would hold, in words: a group by its name. Instructions keep their lines; anything else an agent wrote is one line, with what would hide or turn it written out.
local function worded(field: string, value: string): string
	if value == "" then
		return ui.t("agents.requests.nothing"):get()
	elseif field == "groupId" then
		local group = model.group(value)
		return agent_text.shown(if group then group.name else value)
	elseif field == "instructions" then
		return agent_text.multiline(value)
	end
	return agent_text.shown(value)
end

local function line(l: roster.AgentRequestLine, open: State<boolean>): Node
	return ui.column {
		w_full = true,
		gap = "$space.1",
		ds.Text { ui.t(`agents.requests.field.{l.field}`) :: any, style = "label", tone = "tertiary" },
		ds.Text {
			worded(l.field, l.value),
			style = "body",
			wrap = true,
			truncate = true,
			literal = true,
			selectable = true,
			lines = function(): number
				return if open:get() then OPEN_LINES else CLOSED_LINES
			end,
		},
		if l.before ~= nil and l.before ~= ""
			then ds.Text {
				function(): string
					return ui.t("agents.requests.was", { before = worded(l.field, l.before :: string) }):get()
				end,
				style = "caption",
				tone = "tertiary",
				wrap = true,
				truncate = true,
				literal = true,
				lines = function(): number
					return if open:get() then OPEN_LINES else 2
				end,
			}
			else nil,
	}
end

local Card = ui.component(function(props: { now: State<roster.AgentRequest> }): Node
	local now = props.now
	local r = now:peek()
	local known = KNOWN[r.kind :: string] == true
	local decision = review.new("agent", now)
	local busy = decision.busy
	local open = ui.use_state(false)
	local long = false
	for _, l in if known then r.lines or {} else {} do
		if #l.value > 240 or string.find(l.value, "\n", 1, true) then
			long = true
		end
	end
	local function cloud_target(): boolean
		local a = roster.agent(now:get().targetId)
		return a ~= nil and a.place == "cloud"
	end
	local function integration(): boolean
		return r.kind == "allowIntegration" and cloud_target()
	end
	local function unavailable(): boolean
		return integration() or (cloud_target() and private.locked(now:get().targetId or ""))
	end
	local function answer(approve: boolean)
		if busy:peek() or (approve and unavailable()) then
			return
		end
		decision.start(approve, function(answered: roster.AgentRequest?)
			if answered and answered.status == "failed" then
				toast.show { title = ui.t("agents.requests.failed"):get(), body = answered.error or "", tone = "danger" }
			end
		end)
	end
	local rows: { Node } = {}
	for _, l in if known then r.lines or {} else {} do
		table.insert(rows, line(l, open))
	end
	return decision.wrap(ds.Surface {
		kind = "raised",
		class = "agent-request",
		w_full = true,
		px = "$space.3",
		py = "$space.3",
		ui.column {
			w_full = true,
			gap = "$space.3",
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.3",
				parts.Face {
					size = 32,
					mood = false,
					agent = function(): roster.Agent?
						return roster.agent(now:get().byAgentId)
					end,
				},
				ui.column {
					grow = 1,
					min_w = 0,
					gap = "$space.1",
					ds.Text {
						function(): string
							local q = now:get()
							local own = q.kind == "update" and q.targetId ~= nil and q.targetId == q.byAgentId
							local kind = if not KNOWN[q.kind :: string] then "unknown" elseif own then "self" else q.kind
							local reach = agent_text.shown(reach_of(q))
							return ui.t(`agents.requests.title.{kind}`, { who = agent_text.shown(asker(q)), name = agent_text.shown(q.agentName), app = reach, server = reach }):get()
						end,
						style = "body",
						wrap = true,
						literal = true,
					},
					if r.reason and r.reason ~= ""
						then ds.Text { agent_text.shown(r.reason), style = "caption", tone = "secondary", wrap = true, literal = true }
						else nil,
				},
			},
			if not known
				then ds.Text { ui.t("agents.requests.unknown_note") :: any, style = "caption", tone = "tertiary", wrap = true }
				elseif r.kind == "archive" or r.kind == "delete" then ds.Text {
					function(): string
						if cloud_target() then
							return ui.t(if r.kind == "archive" then "agents.cloud.archive" else "agents.cloud.delete"):get()
						end
						return ui.t(if r.kind == "archive" then "agents.requests.archive_note" else "agents.requests.delete_note"):get()
					end,
					class = if r.kind == "delete" then "agent-request-delete-note" else nil,
					style = "caption",
					tone = "tertiary",
					wrap = true,
				}
				else ui.column { w_full = true, gap = "$space.3", table.unpack(rows) },
			ui.show(integration, ds.Text { ui.t("agents.cloud.no_apps"), style = "caption", tone = "secondary", wrap = true }),
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.2",
				if long
					then ds.Button {
						function(): string
							return ui.t(if open:get() then "agents.requests.show_less" else "agents.requests.show_all"):get()
						end,
						tone = "ghost",
						size = "sm",
						on_click = function()
							open:set(not open:peek())
						end,
					}
					else nil,
				ui.div { grow = 1 },
				ds.Button {
					ui.t("agents.requests.decline") :: any,
					-- What can't be undone is not the answer a glance lands on.
					tone = if r.kind == "delete" then "primary" else "secondary",
					size = "sm",
					disabled = busy,
					on_click = function()
						answer(false)
					end,
				},
				if known
					then ui.show(function(): boolean
						return not integration() and not (r.kind == "delete" and cloud_target())
					end, ds.Button {
						ui.t("agents.requests.approve") :: any,
						disabled = unavailable,
						tone = if r.kind == "delete" then "secondary" else "primary",
						size = "sm",
						busy = busy,
						on_click = function()
							answer(true)
						end,
					})
					else nil,
			},
		},
	})
end)

-- The requests that wait for the person, oldest first: what was asked first is answered first.
function M.List(props: { max_w: number? }): Node
	local function any(): boolean
		return #model.requests:get() > 0
	end
	return ui.show(any, ui.each(model.requests :: any, function(_r: roster.AgentRequest, _i: number, now: State<roster.AgentRequest>): Node
		return Card { now = now }
	end, {
		key = review.key(),
		id = "agent-requests",
		w_full = true,
		max_w = props.max_w,
		gap = "$space.2",
	}))
end

return M
