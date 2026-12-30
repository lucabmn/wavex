-- Needs you: what agents ask to change about the agents, every chat stopped on the person on any device (an agent's or not, answered here as it asks), the agents' chats whose agent said it needs them or that went wrong, then the ones that finished and haven't been looked at.

local ds = require("@ds")
local Status = require("@ds/status")
local toast = require("@ds/toast")
local roster = require("@account/roster")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local requests = require("@app/screens/agents/requests")
local servers = require("@app/screens/agents/servers")
local writes = require("@app/screens/agents/writes")
local answer = require("@app/screens/agents/answer")

local M = {}

local WIDE = 760

local function card_of(id: string, now: State<model.Card>, from: () -> string, face: () -> Node, on_open: (chat: string) -> ()): Node
	local putting = ui.state(`agent_ask_putting_{id}`, false)
	-- What the agent said it needs, in its own words.
	local function note(): string
		return model.note(now:get().chat) or ""
	end
	local function noted(): boolean
		return note() ~= ""
	end
	return ds.InboxCard.InboxCard {
		class = "agent-ask",
		title = function(): string
			return now:get().chat.title
		end,
		from = from,
		note = note,
		-- A chat whose agent said it needs the person waits for them, whatever else it says of itself; one that went wrong says that first.
		status = function(): string
			local status = now:get().chat.status or ""
			return if status ~= "failed" and noted() then "input" else status
		end,
		-- Said as the office says it on its cards.
		pill = function(kind: string): string
			return if kind == "input" then ui.t("agents.mood.needs"):get() else Status.KINDS[kind :: any].label
		end,
		face = face(),
		label = function(): string
			local card = now:get()
			return `{card.agent.name}: {card.chat.title}`
		end,
		on_open = function()
			on_open(id)
		end,
		-- Read and dealt with elsewhere: the line goes without a word in the chat.
		action = {
			label = ui.t("agents.inbox.put_away"),
			busy = putting,
			on_click = function()
				putting:set(true)
				roster.put_away(id):after(function()
					putting:set(false)
				end, function(err: any)
					putting:set(false)
					toast.show { title = ui.t("agents.inbox.put_away_failed"):get(), body = parts.why(err), tone = "danger" }
				end)
			end,
		},
	}
end

local function row(on_open: (chat: string) -> ())
	return function(_c: model.Card, _i: number, now: State<model.Card>): Node
		local id = now:peek().chat.id
		local function from(): string
			local card = now:get()
			return if card.main then `{card.agent.name} · {ui.t("agents.inbox.main"):get()}` else card.agent.name
		end
		local function face(size: number?): Node
			return parts.Face {
				size = size or 32,
				mood = false,
				agent = function(): roster.Agent?
					return now:get().agent
				end,
			}
		end
		-- Stopped on a question or an approval the host said: answered here, as the chat would ask it. Otherwise its card, put away from here once read.
		return ui.switch(function(): string
			return if now:get().chat.status == "input" and answer.answerable(id) then "ask" else "card"
		end, {
			ask = function(): Node
				return answer.Card { chat = id, from = from, face = face(20), on_open = on_open, max_w = WIDE }
			end,
			card = function(): Node
				return card_of(id, now, from, face, on_open)
			end,
		})
	end
end

function M.Inbox(props: { on_open: (chat: string) -> () }): Node
	return ui.presence(function(): string
		return if #model.inbox:get() == 0 and #model.asking:get() == 0 and #model.requests:get() == 0 and #model.writes:get() == 0 and #model.servers:get() == 0
			then "empty"
			else "list"
	end, function(kind: string): Node
		if kind == "empty" then
			return ds.EmptyState {
				icon = "inbox",
				title = ui.t("agents.inbox.empty.title"),
				body = ui.t("agents.inbox.empty.body"),
				size = "sm",
				fill = true,
			}
		end
		return ui.scroll {
			id = "agents-inbox",
			w_full = true,
			h_full = true,
			ui.column {
				w_full = true,
				gap = "$space.2",
				pb = "$space.6",
				writes.List { max_w = WIDE },
				requests.List { max_w = WIDE },
				servers.List { max_w = WIDE },
				-- Every other chat stopped on the person, on any device: answered here one thing after another.
				ui.each(model.asking :: any, function(_c: any, _i: number, now: State<any>): Node
					return answer.Card { chat = now:peek().id, on_open = props.on_open, max_w = WIDE }
				end, {
					key = function(c: any): string
						return c.id
					end,
					w_full = true,
					max_w = WIDE,
					gap = "$space.2",
				}),
				ui.each(model.inbox :: any, row(props.on_open), {
					key = function(card: model.Card): string
						return card.chat.id
					end,
					w_full = true,
					max_w = WIDE,
					gap = "$space.2",
				}),
			},
		}
	end, { w_full = true, grow = 1, min_h = 0 })
end

return M
