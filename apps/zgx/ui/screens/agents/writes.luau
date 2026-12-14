-- What agents ask to change in the person's accounts in other services: a mail to send, a file to edit. Nothing runs until the person approves it here, and then exactly what is shown.

local ds = require("@ds")
local toast = require("@ds/toast")
local integrations = require("@account/integrations")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local agent_text = require("@app/screens/settings/agent_text")

local M = {}

-- Only the collapsed preview is shortened.
local CLOSED_LINES = 4

-- Who asked: the agent, or the chat when it is no agent's.
local function asker(r: integrations.Request): string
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

local function line(l: integrations.Line, open: State<boolean>, long: boolean): Node
	local value = agent_text.multiline(l.value)
	return ui.column {
		w_full = true,
		gap = "$space.1",
		ds.Text { agent_text.shown(l.field), style = "label", tone = "tertiary", literal = true },
		ds.Text {
			if value == "" then ui.t("agents.requests.nothing") else value,
			style = "body",
			wrap = true,
			truncate = true,
			literal = true,
			selectable = true,
			lines = function(): number
				return if long and not open:get() then CLOSED_LINES else math.max(CLOSED_LINES, #value + 1)
			end,
		},
	}
end

local function card(_r: integrations.Request, _i: number, now: State<integrations.Request>): Node
	local r = now:peek()
	local busy = ui.state(`agent_write_busy_{r.id}`, false)
	local open = ui.state(`agent_write_open_{r.id}`, false)
	local long = false
	local rows: { Node } = {}
	for _, l in r.lines or {} do
		local preview = #l.value > 240 or string.find(l.value, "\n", 1, true) ~= nil
		long = long or preview
		table.insert(rows, line(l, open, preview))
	end
	local function answer(approve: boolean)
		if busy:peek() then
			return
		end
		busy:set(true)
		integrations.answer(r.id, approve):after(function(answered: integrations.Request?)
			busy:set(false)
			if answered and answered.status == "failed" then
				toast.show { title = ui.t("agents.writes.failed"):get(), body = answered.error or "", tone = "danger" }
			end
		end, function(err: any)
			busy:set(false)
			toast.show { title = ui.t("agents.requests.answer_failed"):get(), body = parts.why(err), tone = "danger" }
		end)
	end
	return ds.Surface {
		kind = "raised",
		class = "agent-write",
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
							return ui.t("agents.writes.title", { who = agent_text.shown(asker(q)), what = agent_text.shown(q.title), app = agent_text.shown(q.appName) }):get()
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
			if #rows > 0
				then ui.column { w_full = true, gap = "$space.3", table.unpack(rows) }
				else ds.Text { ui.t("agents.writes.no_arguments") :: any, style = "caption", tone = "tertiary", wrap = true },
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
					tone = "secondary",
					size = "sm",
					disabled = busy,
					on_click = function()
						answer(false)
					end,
				},
				ds.Button {
					ui.t("agents.writes.approve") :: any,
					tone = "primary",
					size = "sm",
					busy = busy,
					on_click = function()
						answer(true)
					end,
				},
			},
		},
	}
end

-- The runs that wait for the person, oldest first.
function M.List(props: { max_w: number? }): Node
	local function any(): boolean
		return #model.writes:get() > 0
	end
	return ui.show(any, ui.each(model.writes :: any, card, {
		key = function(r: integrations.Request): string
			return r.id
		end,
		id = "agent-writes",
		w_full = true,
		max_w = props.max_w,
		gap = "$space.2",
	}))
end

return M
