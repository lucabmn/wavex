-- Needs you, beside the office: everything still open on the person, short, with the way to it, counted as the tab counts it. What finished without a word waits on the Needs you page alone. Each card opens to all it says and what can be done about it: a chat is opened, and what its agent said it needs the person for is put away; a request is approved or declined through the same review as on the Needs you page, which shows all it would change and asks once more before it answers; a write is reviewed there.

local ds = require("@ds")
local locale = require("@ds/locale")
local toast = require("@ds/toast")
local control = require("@ds/control")
local Seat = require("@ds/agent_seat")
local Office = require("@ds/office")
local Status = require("@ds/status")
local mcp = require("@account/mcp")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local agent_text = require("@app/screens/settings/agent_text")
local request = require("@app/screens/settings/mcp_request")
local review = require("@app/screens/settings/request_review")
local private = require("@app/screens/agents/private_cloud")
local AskAnswer = require("@app/screens/agents/answer")

-- The office's own measures and inks, after dontbemichael's studio and GESTALTUNG: kept as they are, off the spacing scale on purpose.
local function R(v: any): any
	return ui.raw(v, "the office's own measure, after its reference")
end

local M = {}

-- Whether the column shows beside the office, as the person left it.
M.open = ui.persist("agents_needs_open", true)

-- The column's width, and the least room the office keeps beside it before the column folds away.
M.W = 320
M.ROOM = 600

export type Item = {
	key: string,
	kind: "request" | "write" | "server" | "chat",
	agent: roster.Agent?,
	-- Who asked, in words, where it is no agent of the roster.
	who: string?,
	title: string,
	note: string?,
	at: number?,
	status: string?,
	chat: string?,
	-- The request itself, for a request to change the agents or the MCP servers: answered in its card through the same review as on the Needs you page.
	row: any?,
}

local KNOWN: { [string]: boolean } = { create = true, update = true, archive = true, allowIntegration = true, allowMcpServer = true, delete = true }

local function chat_title(id: string?): string?
	for _, c in sessions.now:get().chats do
		if c.id == id and c.title ~= "" then
			return c.title
		end
	end
	return nil
end

-- A request to change the agents, in the words the Needs you page heads it with.
local function request_title(r: roster.AgentRequest, who: string): string
	local kind = if KNOWN[r.kind] then r.kind else "unknown"
	if kind == "update" and r.targetId ~= nil and r.targetId == r.byAgentId then
		kind = "self"
	end
	local reach = r.reach or ""
	for _, l in r.lines or {} do
		if l.field == "allowedIntegrations" or l.field == "allowedServers" then
			reach = l.value
		end
	end
	reach = agent_text.shown(reach)
	return ui.t(`agents.requests.title.{kind}`, { who = agent_text.shown(who), name = agent_text.shown(r.agentName), app = reach, server = reach }):get()
end

local function server_kind(r: mcp.Request): string
	if r.action == "remove" then
		return "remove"
	elseif r.action == "setEnabled" then
		return if r.enabled then "enable" else "disable"
	end
	return "add"
end

-- Everything waiting, in the Needs you page's order: what agents want to do elsewhere, what they ask to change about the agents and about this computer's MCP servers, then their chats that are stopped on the person, said they need them, or went wrong.
M.items = ui.computed(function(): { Item }
	local out: { Item } = {}
	local a_chat = ui.t("agents.requests.a_chat"):get()
	for _, r in model.writes:get() do
		local agent = roster.agent(r.byAgentId)
		local who = if agent then agent.name else chat_title(r.chatId) or a_chat
		table.insert(out, {
			key = `w:{r.id}`,
			kind = "write",
			agent = agent,
			who = who,
			title = ui.t("agents.writes.title", { who = agent_text.shown(who), what = agent_text.shown(r.title), app = agent_text.shown(r.appName) }):get(),
			note = if r.reason and r.reason ~= "" then agent_text.shown(r.reason) else nil,
			at = r.at,
		})
	end
	for _, r in model.requests:get() do
		local agent = roster.agent(r.byAgentId)
		local who = if agent then agent.name else chat_title(r.chatId) or a_chat
		table.insert(out, {
			key = `r:{r.id}`,
			kind = "request",
			agent = agent,
			who = who,
			title = request_title(r, who),
			-- Said shorter where one narrow line holds it (the sidebar), so the name isn't what's cut.
			brief = if r.kind == "create" then ui.t("agents.requests.asks_to_add", { who = agent_text.shown(who), name = agent_text.shown(r.agentName) }):get() else nil,
			note = if r.reason and r.reason ~= "" then agent_text.shown(r.reason) else nil,
			at = r.at,
			row = r,
		})
	end
	for _, r in model.servers:get() do
		local agent = request.agent_of(r)
		local chat = request.chat_of(r)
		local who = if agent then request.shown(agent.name)
			elseif chat and chat.title ~= "" then request.shown(chat.title)
			else ui.t("settings.mcp.requests.an_agent"):get()
		table.insert(out, {
			key = `m:{r.id}`,
			kind = "server",
			agent = agent,
			who = who,
			title = ui.t(`agents.mcp.title.{server_kind(r)}`, { who = who, name = request.shown(r.title) }):get(),
			note = if r.reason and r.reason ~= "" then request.shown(r.reason) else nil,
			row = r,
		})
	end
	-- Every other chat stopped on the person, on any device: answered in its card as an agent's is.
	for _, c in model.asking:get() do
		table.insert(out, {
			key = `c:{c.id}`,
			kind = "chat",
			who = if c.project and c.project ~= "" then string.match(c.project, "([^/\\]+)[/\\]*$") else model.device_name(c.device),
			title = c.title,
			at = c.updated,
			status = "input",
			chat = c.id,
		})
	end
	for _, card in model.inbox:get() do
		local c = card.chat
		local status = c.status or ""
		-- As model.needing counts it.
		if model.asks(c) or status == "failed" then
			local note = model.note(c)
			table.insert(out, {
				key = `c:{c.id}`,
				kind = "chat",
				agent = card.agent,
				title = c.title,
				note = if note then agent_text.shown(note) else nil,
				at = c.updated,
				status = if status ~= "failed" and note then "input" else status,
				chat = c.id,
			})
		end
	end
	return out
end)

type Tally = { key: string, name: string, hue: string?, n: number }

-- How much waits in each group, as chips over the list.
local tally = ui.computed(function(): { Tally }
	local by: { [string]: number } = {}
	local order: { string } = {}
	for _, item in M.items:get() do
		local key = if item.agent and item.agent.groupId and model.group(item.agent.groupId) then item.agent.groupId :: string else ""
		if by[key] == nil then
			by[key] = 0
			table.insert(order, key)
		end
		by[key] += 1
	end
	local out: { Tally } = {}
	for _, g in model.groups:get() do
		if by[g.id] then
			table.insert(out, { key = g.id, name = g.name, hue = g.hue, n = by[g.id] })
		end
	end
	if by[""] then
		table.insert(out, { key = "", name = ui.t("ds.office.ungrouped"):get(), n = by[""] })
	end
	return out
end)

local function ago(at: number?): string
	if not at or at <= 0 then
		return ""
	end
	return locale.ago_short(os.time() - at)
end

-- Which card is open: the first one until the person opens or closes one, then the one they opened, or none ("-").
local opened = ui.state("agents_needs_opened", "")

local expanded_item = ui.state("overview_review_item", "")

local function is_open(key: string, peek: boolean?): boolean
	local o = if peek then opened:peek() else opened:get()
	if o == "" then
		local list = if peek then M.items:peek() else M.items:get()
		return list[1] ~= nil and list[1].key == key
	end
	return o == key
end

-- What a request can be answered with in its card: declining always, approving where the Needs you page would offer it too. Either way the review that follows shows all it would change and asks once more.
local function approvable(i: Item): boolean
	local r = i.row
	if not r then
		return false
	end
	if i.kind == "server" then
		return true
	end
	if not KNOWN[r.kind :: string] then
		return false
	end
	local target = roster.agent(r.targetId)
	local cloud = target ~= nil and target.place == "cloud"
	return not (cloud and (r.kind == "allowIntegration" or r.kind == "delete" or private.locked(r.targetId or "")))
end

-- A chat's state as a pill with its word, not a dot alone.
local function chat_pill(now: State<Item>): Node
	local function kind(): Status.Kind
		local s = now:get().status or ""
		return if s == "failed" or s == "done" then s :: Status.Kind else "input"
	end
	return Seat.Pill {
		kind = kind,
		text = function(): string
			return Status.KINDS[kind()].label
		end,
	}
end

type CardProps = { inline: boolean?, now: State<Item>, on_review: () -> (), on_open: (chat: string) -> () }

local Card = ui.component(function(props: CardProps): Node
	local now = props.now
	local first = now:peek()
	local putting = ui.state(`agents_needs_putting_{first.key}`, false)
	local row = ui.computed(function(): any
		return now:get().row
	end)
	-- A request is answered through the review the Needs you page answers it through: Approve or Decline first shows all it would change, and only the second click answers it.
	local decision = if first.row then review.new(if first.kind == "server" then "mcp" else "agent", row) else nil
	local function title(): string
		return now:get().title
	end
	local function open(): boolean
		if props.inline then return expanded_item:get() == now:get().key end
		return is_open(now:get().key)
	end
	local function toggle()
		local key = now:peek().key
		if props.inline then
			expanded_item:set(if expanded_item:peek() == key then "" else key)
			return
		end
		opened:set(if is_open(key, true) then "-" else key)
	end
	local function kind(): string
		return now:get().kind
	end
	-- Only what the agent said it needs the person for is put away, as on the Needs you page: a chat stopped on a question is answered in it, and one that went wrong is opened.
	local function noted(): boolean
		local i = now:get()
		return i.kind == "chat" and (i.note or "") ~= ""
	end
	local function answer(approve: boolean)
		if not decision or decision.busy:peek() then
			return
		end
		decision.start(approve, function(answered: any)
			if answered and answered.status == "failed" then
				toast.show { title = ui.t("agents.requests.failed"):get(), body = answered.error or "", tone = "danger" }
			end
		end)
	end
	local function busy(): boolean
		return decision ~= nil and decision.busy:get()
	end
	-- What the person can do about it, in the card itself.
	local actions = ui.show(open, ui.row {
		class = "agents-needs-actions",
		w_full = true,
		justify = "end",
		gap = "$space.2",
		pt = "$space.1",
		ui.show(function(): boolean
			return kind() == "write"
		end, ds.Button {
			ui.t("agents.office.review") :: any,
			tone = "primary",
			size = "sm",
			on_click = props.on_review,
		}),
		ui.show(function(): boolean
			return kind() == "request" or kind() == "server"
		end, ds.Button {
			ui.t("agents.requests.decline") :: any,
			tone = "secondary",
			size = "sm",
			disabled = busy,
			on_click = function()
				answer(false)
			end,
		}),
		ui.show(function(): boolean
			return (kind() == "request" or kind() == "server") and approvable(now:get())
		end, ds.Button {
			ui.t("agents.requests.approve") :: any,
			tone = "primary",
			size = "sm",
			busy = busy,
			on_click = function()
				answer(true)
			end,
		}),
		ui.show(
			noted,
			ds.Button {
				ui.t("agents.inbox.put_away") :: any,
				tone = "ghost",
				size = "sm",
				busy = putting,
				on_click = function()
					local id = now:peek().chat
					if not id or putting:peek() then
						return
					end
					putting:set(true)
					roster.put_away(id):after(function()
						putting:set(false)
					end, function(err: any)
						putting:set(false)
						toast.show { title = ui.t("agents.inbox.put_away_failed"):get(), body = parts.why(err), tone = "danger" }
					end)
				end,
			}
		),
		ui.show(function(): boolean
			return kind() == "chat"
		end, ds.Button {
			ui.t("agents.detail.open_chat") :: any,
			tone = "secondary",
			size = "sm",
			on_click = function()
				local id = now:peek().chat
				if id then
					props.on_open(id)
				end
			end,
		}),
	})
	-- A chat stopped on a question or an approval, open: what it asks, answered here.
	local asking = ui.show(function(): boolean
		local i = now:get()
		return open() and i.kind == "chat" and i.status == "input" and i.chat ~= nil
	end, function(): Node
		return AskAnswer.Answer { chat = now:peek().chat :: string }
	end)
	-- The overview folds a request into the work list. Both presentations
	-- share the same review, confirmation and dismissal actions.
	if props.inline then
		local item = ui.column {
			class = "agents-needs-item", w_full = true, role = "group", label = title,
			rounded = "$radius.lg", bg = function() return if open() then "$hover" else "#00000000" end,
			parts.Activity {
				id = "review-item-" .. first.key,
				title = title, expanded = open, on_open = toggle,
				status = function()
					if kind() ~= "chat" then return "approval" end
					return if now:get().status == "failed" then "failed" else "input"
				end,
				time = function() return ago(now:get().at) end,
				who = function()
					local i = now:get()
					return if i.agent then i.agent.name else i.who or ""
				end,
				agent = function() return now:get().agent end,
			},
			ui.show(open, ui.column {
				w_full = true, pl = "$space.6", pr = "$space.3", pb = "$space.3", gap = "$space.2",
				ui.show(function() return (now:get().note or "") ~= "" end, function()
					return ds.Text {
						function() return now:get().note or "" end, w_full = true, style = "body",
						tone = "secondary", wrap = true, literal = true, lines = 8, truncate = true,
					}
				end),
				asking,
				actions,
			}),
		}
		return if decision then decision.wrap(item) else item
	end
	local card = ui.column {
		class = "agents-needs-item",
		w_full = true,
		rounded = "$radius.xl",
		bg = "$surface.raised",
		border = 1,
		border_color = "$border.subtle",
		role = "group",
		label = title,
		-- The head opens and closes the card.
		ui.button {
			class = "agents-needs-head",
			label = title,
			expanded = open,
			selectable = false,
			w_full = true,
			items = "start",
			gap = "$space.2",
			px = "$space.3",
			pt = "$space.3",
			pb = "$space.2",
			rounded = "$radius.xl",
			bg = "#00000000",
			hover = { bg = "$hover" },
			active = { bg = "$pressed" },
			focus = control.ring,
			cursor = "pointer",
			on_click = toggle,
			ds.Text {
				title,
				style = "body",
				weight = "$font.weight.semibold",
				wrap = true,
				lines = 2,
				truncate = true,
				literal = true,
				grow = 1,
				min_w = 0,
			},
			ui.div {
				shrink = 0,
				mt = R(2),
				rotate = function(): number
					return if open() then 180 else 0
				end,
				aria_hidden = true,
				ds.Icon { name = "alt-arrow-down", size = 14, color = "$text.tertiary" },
			},
		},
		ui.column {
			w_full = true,
			gap = "$space.2",
			px = "$space.3",
			pb = "$space.3",
			-- Who asks, and since when.
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.2",
				ui.row {
					items = "center",
					gap = "$space.1",
					pl = R(3),
					pr = "$space.2",
					h = 22,
					rounded = "$radius.full",
					bg = "$surface.sunken",
					shrink = 1,
					min_w = 0,
					parts.Face {
						size = 16,
						mood = false,
						agent = function(): roster.Agent?
							return now:get().agent
						end,
					},
					ds.Text {
						function(): string
							local i = now:get()
							return if i.agent then i.agent.name else i.who or ""
						end,
						style = "label",
						tone = "secondary",
						truncate = true,
						literal = true,
					},
				},
				ds.Text {
					function(): string
						return ago(now:get().at)
					end,
					style = "label",
					tone = "tertiary",
					tabular = true,
					shrink = 0,
				},
				ui.div { grow = 1 },
				ui.show(function(): boolean
					-- A question needs no word more here; a chat that went wrong says so.
					return kind() == "chat" and now:get().status == "failed"
				end, chat_pill(now)),
			},
			-- What it asks, in its own words: a glance closed, all of it open.
			ui.show(function(): boolean
				return (now:get().note or "") ~= ""
			end, ui.switch(function(): string
				return if open() then "open" else "shut"
			end, {
				open = function(): Node
					return ds.Text {
						function(): string
							return now:get().note or ""
						end,
						style = "body",
						tone = "secondary",
						wrap = true,
						lines = 8,
						truncate = true,
						literal = true,
						w_full = true,
					}
				end,
				shut = function(): Node
					return ds.Text {
						function(): string
							return now:get().note or ""
						end,
						style = "body",
						tone = "secondary",
						wrap = true,
						lines = 2,
						truncate = true,
						literal = true,
						w_full = true,
					}
				end,
			})),
			asking,
			actions,
		},
	}
	return if decision then decision.wrap(card) else card
end)

local function item_row(on_review: () -> (), on_open: (chat: string) -> ())
	return function(_i: Item, _n: number, now: State<Item>): Node
		return Card { now = now, on_review = on_review, on_open = on_open }
	end
end

function M.Inline(on_review: () -> (), on_open: (id: string) -> ()): Node
	return ui.each(M.items :: any, function(_item: Item, _index: number, now: State<Item>)
		return Card { inline = true, now = now, on_review = on_review, on_open = on_open }
	end, { key = function(item: Item) return item.key end, w_full = true })
end

local function header(fold: () -> ()): Node
	return ui.row {
		w_full = true,
		items = "center",
		gap = "$space.2",
		ds.Text { ui.t("agents.tabs.inbox"), style = "heading", weight = "$font.weight.semibold" },
		ui.show(function(): boolean
			return model.needing:get() > 0
		end, ds.Count {
			n = function(): number
				return model.needing:get()
			end,
			-- A count in a head is grey: the cards below say what waits.
			tone = "neutral",
		}),
		ui.div { grow = 1 },
		ds.IconButton {
			icon = "split-columns",
			-- The xs step, 24 square: as the folded strip's own.
			size = "md",
			tone = "quiet",
			label = ui.t("agents.office.needs_hide"),
			on_click = fold,
		},
	}
end

local function chips(): Node
	return ui.row {
		w_full = true,
		gap = "$space.1",
		flex_wrap = true,
		-- A quiet frame of a thin rule, on the page's own ground.
		p = R(5),
		rounded = "$radius.lg",
		border = 1,
		border_color = "$border.subtle",
		ui.each(tally :: any, function(_t: Tally, _i: number, now: State<Tally>): Node
			return ui.row {
				class = "agents-needs-chip",
				items = "center",
				gap = R(6),
				h = 24,
				px = "$space.2",
				rounded = "$radius.full",
				bg = "$surface.raised",
				border = 1,
				border_color = "$border.subtle",
				ui.div {
					w = 6,
					h = 6,
					rounded = "$radius.full",
					bg = function(): string
						local hue = now:get().hue
						return if hue then `$palette.{hue}.500` else "$text.tertiary"
					end,
				},
				ds.Text {
					function(): string
						return now:get().name
					end,
					style = "label",
					tone = "secondary",
					truncate = true,
					literal = true,
				},
				ds.Text {
					function(): string
						local n = now:get().n
						return if n > 99 then "99+" else tostring(n)
					end,
					style = "label",
					tone = "tertiary",
					tabular = true,
				},
			}
		end, {
			key = function(t: Tally): string
				return t.key
			end,
		}),
	}
end

-- The column itself: its head, the groups that wait, and the list.
local function column(props: { on_review: () -> (), on_open: (chat: string) -> (), fold: () -> (), overlay: boolean }): Node
	return ui.column {
		id = "agents-needs",
		w = M.W,
		h_full = true,
		min_h = 0,
		shrink = 0,
		gap = "$space.3",
		-- Beside the stage it sits on the stage's ground: its head as far down from the top as the stage's bar is up from the foot, and the cards as far from either side.
		p = if props.overlay then "$space.3" else "$space.4",
		rounded = if props.overlay then "$radius.xl" else nil,
		bg = if props.overlay then "$surface.overlay" else nil,
		border = if props.overlay then 1 else nil,
		border_color = if props.overlay then "$border" else nil,
		shadow = if props.overlay then "$shadow.lg" else nil,
		role = "group",
		label = ui.t("agents.tabs.inbox"),
		header(props.fold),
		ui.show(function(): boolean
			return #tally:get() > 0
		end, chips()),
		ui.presence(function(): string
			return if #M.items:get() == 0 then "empty" else "list"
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
				id = "agents-needs-list",
				w_full = true,
				h_full = true,
				ui.each(M.items :: any, item_row(props.on_review, props.on_open), {
					key = function(i: Item): string
						return i.key
					end,
					w_full = true,
					gap = "$space.2",
					pb = "$space.2",
				}),
			}
		end, { w_full = true, grow = 1, min_h = 0 }),
	}
end

-- Folded: a narrow strip with the way back and how much waits.
local function folded(unfold: () -> ()): Node
	return ui.column {
		id = "agents-needs-folded",
		shrink = 0,
		items = "center",
		gap = "$space.2",
		pt = "$space.4",
		px = "$space.2",
		ds.IconButton {
			icon = "inbox",
			size = "md",
			tone = "quiet",
			label = ui.t("agents.office.needs_show"),
			on_click = unfold,
		},
		ui.show(function(): boolean
			return model.needing:get() > 0
		end, ds.Count {
			n = function(): number
				return model.needing:get()
			end,
			tone = "danger",
			solid = true,
		}),
	}
end

type BesideProps = { office: Node, on_review: () -> (), on_open: (chat: string) -> () }

local function narrow_at(w: number): boolean
	return w > 0 and w < M.ROOM + M.W
end

-- The office with Needs you beside it: the column folds into a strip when the person folds it, or when the window is too small to hold both.
local Beside = ui.component(function(props: BesideProps): Node
	local width = ui.use_state(0)
	local office_w = ui.use_state(0)
	-- Opened over the office in a window too small to hold it beside: for as long as this office shows, until it is closed, or the window grows or shrinks past where it fits.
	local over = ui.use_state(false)
	local function narrow(): boolean
		return narrow_at(width:get())
	end
	local function shown(): string
		if narrow() then
			return if over:get() then "over" else "folded"
		end
		return if M.open:get() then "open" else "folded"
	end
	local function fold()
		if narrow() then
			over:set(false)
		else
			M.open:set(false)
		end
	end
	local function unfold()
		if narrow() then
			over:set(true)
		else
			M.open:set(true)
		end
	end
	local function review()
		over:set(false)
		props.on_review()
	end
	-- One page: the stage and the column on the same ground, in one rounded field.
	return ui.row {
		w_full = true,
		h_full = true,
		min_h = 0,
		relative = true,
		rounded = "$radius.xl",
		overflow = "hidden",
		bg = function(): string
			return R(Office.ground())
		end,
		on_resize = function(to: Size)
			if narrow_at(to.w) ~= narrow_at(width:peek()) then
				over:set(false)
			end
			width:set(to.w)
		end,
		-- The floor under both, its light where the office has it.
		Office.Room {
			center = function(): number
				return office_w:get() / 2
			end,
		},
		ui.column {
			grow = 1,
			min_w = 0,
			h_full = true,
			on_resize = function(to: Size)
				office_w:set(to.w)
			end,
			props.office,
		},
		ui.switch(shown, {
			open = function(): Node
				return column { on_review = review, on_open = props.on_open, fold = fold, overlay = false }
			end,
			folded = function(): Node
				return folded(unfold)
			end,
			over = function(): Node
				return ui.row {
					absolute = true,
					top = 0,
					right = 0,
					bottom = 0,
					column { on_review = review, on_open = props.on_open, fold = fold, overlay = true },
				}
			end,
		}),
	}
end)

function M.Beside(props: BesideProps): Node
	return Beside(props)
end

return M
