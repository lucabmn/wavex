-- What agents ask to change about this computer's MCP servers: one to add, remove, turn on or off. The same requests Settings → MCP lists, answered the same way, so one answered here is gone there too.

local ds = require("@ds")
local review = require("@app/screens/settings/request_review")
local toast = require("@ds/toast")
local mcp = require("@account/mcp")
local roster = require("@account/roster")
local route = require("@app/screens/shell/route")
local request = require("@app/screens/settings/mcp_request")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")

local M = {}

local function chat_of(r: mcp.Request): model.Chat?
	return request.chat_of(r)
end

-- The agent of the chat it asked in, as the phones name it too.
local function agent_of(r: mcp.Request): roster.Agent?
	return request.agent_of(r)
end

-- Who asked: the agent, or the chat when it is no agent's. Every name a request carries or brings in is shown with what would hide or turn it written out.
local function asker(r: mcp.Request): string
	local agent = agent_of(r)
	if agent then
		return request.shown(agent.name)
	end
	local chat = chat_of(r)
	if chat and chat.title ~= "" then
		return request.shown(chat.title)
	end
	return ui.t("settings.mcp.requests.an_agent"):get()
end

local function kind_of(r: mcp.Request): string
	if r.action == "remove" then
		return "remove"
	elseif r.action == "setEnabled" then
		return if r.enabled then "enable" else "disable"
	end
	return "add"
end

local function server(id: string?): mcp.Server?
	for _, s in mcp.now:peek().servers or {} do
		if s.id == id then
			return s
		end
	end
	return nil
end

local Card = ui.component(function(props: { now: State<mcp.Request> }): Node
	local now = props.now
	local r = now:peek()
	local decision = review.new("mcp", now)
	local busy = decision.busy
	local function answer(approve: boolean)
		if busy:peek() then
			return
		end
		local q = now:peek()
		decision.start(approve, function(view: any)
			if not approve then
				return
			end
			if type(view) ~= "table" or view.status == "failed" then
				toast.show {
					title = ui.t("settings.mcp.requests.couldnt", { name = request.shown(q.title) }):get(),
					body = if type(view) == "table" then view.error or "" else "",
					tone = "danger",
				}
				return
			end
			-- A server that signs in is added signed out: the sign-in is Settings → MCP's, so the person is taken there to finish it.
			local s = server(view.serverId)
			if s and s.authKind == "oauth" and s.enabled and s.status ~= "connected" then
				toast.show { title = ui.t("agents.mcp.sign_in", { name = request.shown(q.title) }):get() }
				route.settings("mcp")
			else
				toast.show { title = ui.t("settings.mcp.requests.done", { name = request.shown(q.title) }):get(), tone = "success" }
			end
		end)
	end
	return decision.wrap(ds.Surface {
		kind = "raised",
		class = "agent-mcp",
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
				-- The face of the agent that asked; a chat of no agent's asks with the mark Settings → MCP gives a request.
				ui.show(
					function(): boolean
						return agent_of(now:get()) ~= nil
					end,
					parts.Face {
						size = 32,
						mood = false,
						agent = function(): roster.Agent?
							return agent_of(now:get())
						end,
					},
					ds.ProviderCard.disc(ds.Icon { name = if r.command then "terminal" else "bot", size = 16 })
				),
				ui.column {
					grow = 1,
					min_w = 0,
					gap = "$space.1",
					ds.Text {
						function(): string
							local q = now:get()
							return ui.t(`agents.mcp.title.{kind_of(q)}`, { who = asker(q), name = request.shown(q.title) }):get()
						end,
						style = "body",
						wrap = true,
						literal = true,
					},
					if r.reason and r.reason ~= ""
						then ds.Text { request.shown(r.reason), style = "caption", tone = "secondary", wrap = true, literal = true }
						else nil,
				},
			},
			-- All it would do, before it is allowed: where, what, the whole command or address, and who asked.
			request.Facts { now = now },
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.2",
				-- Where the servers are kept, with all there is to know about them.
				ds.Button {
					ui.t("agents.mcp.in_settings") :: any,
					tone = "ghost",
					size = "sm",
					on_click = function()
						route.settings("mcp")
					end,
				},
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
					ui.t("settings.mcp.requests.allow") :: any,
					tone = "primary",
					size = "sm",
					busy = busy,
					on_click = function()
						answer(true)
					end,
				},
			},
		},
	})
end)

-- The requests that wait for the person, oldest first.
function M.List(props: { max_w: number? }): Node
	local function any(): boolean
		return #model.servers:get() > 0
	end
	return ui.show(any, ui.each(model.servers :: any, function(_r: mcp.Request, _i: number, now: State<mcp.Request>): Node
		return Card { now = now }
	end, {
		key = review.key(),
		id = "agent-mcp-requests",
		w_full = true,
		max_w = props.max_w,
		gap = "$space.2",
	}))
end

return M
