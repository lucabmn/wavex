-- The dock's content: a dark, softly rounded strip of the person's agents against the screen's edge, the chief first, each a round face with how it is doing, the count of what needs the person above them and a call button under them. A click on a seat opens that agent's chat beside the strip (dock/chat); a click on it again closes it, on another seat swaps it. While no chat is open, the pointer on a seat shows a card with its name and what it is doing. It tells its window (src/dock.rs) which parts of it are there to see and press; the rest of the window is air the pointer goes through.

local ds = require("@ds")
local motion = require("@ds/motion")
local roster = require("@account/roster")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local dock = require("@app/dock/model")
local chat = require("@app/dock/chat")

local M = {}

ui.theme.tokens {
	dock = {
		strip = { radius = 24 },
		panel = { radius = 24 },
		field = { radius = 20 },
		bubble = { radius = 18, mine = "{wavex.secondary.hover}", theirs = "{wavex.secondary.bg}" },
	},
}

-- The window isn't there in a test or a preview's first window: nothing is told then.
local function tell(name: string, arg: any)
	pcall(ui.invoke, name, arg)
end

-- What the pointer is on: an agent's id, "needs" for the count, "call" for the call button, or nothing.
local over = ui.state("dock_over", "")
local pressed = ui.state("dock_pressed", "")
local dragging = ui.state("dock_dragging", false)
-- How far the list of seats is scrolled, and how far it was as the open panel's seat was clicked.
local scrolled = ui.state("dock_scrolled", 0)
local opened_at = ui.state("dock_opened_at", 0)
-- Why the last call couldn't be started, for a moment: the strip has no room for a notice, so its card says it.
local call_said = ui.state("dock_call_said", "")

local function needs(): boolean
	return dock.needing() > 0
end

-- The open panel's place among the seats.
local function open_index(): number?
	local id = dock.opened:get()
	if id == "" then
		return nil
	end
	for i, a in dock.agents:get() do
		if a.id == id then
			return i
		end
	end
	return nil
end

local laid = ui.computed(function(): dock.Layout
	local at = open_index()
	local open: dock.Open? = if at then { index = at, scrolled = opened_at:get() } else nil
	return dock.layout(#dock.agents:get(), needs(), dock.window:get(), dock.can_call(), open)
end)

local function panel_open(): boolean
	return laid:get().panel ~= nil
end

local function on_call(): boolean
	return over:get() == "call" and not dragging:get() and dock.can_call()
end

-- The row the pointer is on: 0 for the count, an agent's place from 1, nothing otherwise.
local function over_index(): number?
	local id = over:get()
	if id == "" or dragging:get() then
		return nil
	elseif id == "needs" then
		return if needs() then 0 else nil
	end
	for i, a in dock.agents:get() do
		if a.id == id then
			return i
		end
	end
	return nil
end

-- The card shows while the pointer is on a row and no chat is open beside the strip, where the window has room for it.
local function card_shown(): boolean
	return (over_index() ~= nil or on_call()) and dock.window:get().shaped and not panel_open()
end

local function card_y(): number
	if on_call() then
		return dock.call_card_y(laid:get())
	end
	return dock.card_y(laid:get(), over_index() or 1, scrolled:get())
end

ui.effect(function()
	local l = laid:get()
	local card: dock.Rect? = if card_shown() then { x = l.card_x, y = card_y(), w = dock.CARD_W, h = dock.CARD_H } else nil
	tell("dock.layout", { count = #dock.agents:get(), w = l.w, h = l.h, solid = dock.solid(l, card), anchor = l.strip })
end)

-- The tray's menu is the host's to draw, in the words of the language shown here.
ui.effect(function()
	tell("dock.words", {
		open = ui.t("dock.tray.open"):get(),
		off = ui.t("dock.tray.off"):get(),
		quit = ui.t("dock.tray.quit"):get(),
		tip = ui.t("dock.tray.tip"):get(),
	})
end)

function M.close()
	ui.batch(function()
		dock.opened:set("")
		dock.pinned:set(false)
	end)
end

-- Opens an agent's chat beside the strip, or closes it when it is the one open.
function M.toggle(id: string)
	if dock.opened:peek() == id then
		M.close()
		return
	end
	ui.batch(function()
		opened_at:set(scrolled:peek())
		dock.opened:set(id)
	end)
end

-- The panel takes the keyboard while it is open, to be written in, and gives it back as it closes. An agent that leaves the strip takes its panel with it.
local was_open = false
ui.effect(function()
	local open = dock.opened:get() ~= ""
	if open ~= was_open then
		was_open = open
		tell("dock.focus", open)
	end
end)
ui.effect(function()
	if dock.opened:get() ~= "" and open_index() == nil and #dock.agents:get() > 0 then
		ui.after(0, function()
			if open_index() == nil then
				M.close()
			end
		end)
	end
end)
-- The person went to another window: the panel closes unless it is kept open.
local was_active = false
ui.effect(function()
	local active = dock.active:get()
	if active then
		was_active = true
	elseif was_active then
		was_active = false
		if dock.opened:peek() ~= "" and not dock.pinned:peek() then
			M.close()
		end
	end
end)

local function hover(id: string)
	return function(inside: boolean)
		if inside then
			over:set(id)
		elseif over:peek() == id then
			over:set("")
		end
	end
end

local function cell(props: { [any]: any }): Node
	props.w = dock.STRIP
	props.h = dock.ROW
	props.shrink = 0
	props.items = "center"
	props.justify = "center"
	return ui.row(props)
end

-- How much a seat grows: opened, pressed, under the pointer, at rest.
local function seat_scale(id: string): () -> number
	return function(): number
		if pressed:get() == id then
			return 0.92
		elseif dock.opened:get() == id then
			return 1.12
		elseif over:get() == id and not dragging:get() then
			return 1.06
		end
		return 1
	end
end

local function grown(id: string): any
	return motion.spring(ui.computed(seat_scale(id)), { stiffness = 420, damping = 26 })
end

local function press(id: string): { [string]: any }
	return {
		on_press = function()
			pressed:set(id)
		end,
		on_release = function()
			if pressed:peek() == id then
				pressed:set("")
			end
		end,
	}
end

-- The handle the dock is moved by: along its edge, or across to the other one.
local function grip(): Node
	return ui.row {
		id = "dock-grip",
		w = dock.STRIP,
		h = dock.GRIP,
		shrink = 0,
		items = "end",
		justify = "center",
		color = "$text.tertiary",
		cursor = "grab",
		label = ui.t("dock.move"),
		role = "img",
		-- Where the window can't be moved by its content there is nothing to hold, only the room it keeps.
		invisible = function(): boolean
			return not dock.window:get().shaped
		end,
		on_press = function()
			dragging:set(true)
			tell("dock.drag", "start")
		end,
		on_pointer_move = function()
			if dragging:peek() then
				tell("dock.drag", "move")
			end
		end,
		on_release = function()
			if dragging:peek() then
				dragging:set(false)
				tell("dock.drag", "end")
			end
		end,
		ds.Icon { name = "grip-horizontal", size = 14 },
	}
end

-- A round button of the strip's: the count, the call.
local function round(props: { [any]: any }): Node
	props.interactive = true
	props.w = dock.SEAT
	props.h = dock.SEAT
	props.items = "center"
	props.justify = "center"
	props.rounded = "$radius.full"
	props.cursor = "pointer"
	props.hover = { bg = "$hover" }
	props.active = { bg = "$pressed" }
	return parts.pressable(props)
end

local function needing(): Node
	return ui.show(
		needs,
		cell {
			on_hover = hover("needs"),
			round {
				id = "dock-needs",
				class = "dock-needs",
				relative = true,
				color = "$text.secondary",
				label = function(): string
					return ui.t("dock.needs.label", { n = dock.needing() }):get()
				end,
				on_click = function()
					tell("dock.open", { needs = true })
				end,
				ds.Icon { name = "inbox", size = 20 },
				ui.div {
					absolute = true,
					right = 0,
					top = 2,
					ds.Count { n = dock.needing, solid = true },
				},
			},
		}
	)
end

local function seat(_a: roster.Agent, _i: number, now: State<roster.Agent>): Node
	local id = now:peek().id
	local function open(): boolean
		return dock.opened:get() == id
	end
	local p = press(id)
	return cell {
		on_hover = hover(id),
		parts.pressable {
			class = "dock-agent",
			interactive = true,
			w = dock.SEAT,
			h = dock.SEAT,
			items = "center",
			justify = "center",
			rounded = "$radius.full",
			cursor = "pointer",
			-- Open: a grey fill around the face and a firmer edge, as anything chosen shows.
			bg = function(): string
				return if open() then "$selection.item" else "#00000000"
			end,
			border = 1,
			border_color = function(): string
				return if open() then "$border.strong" else "#00000000"
			end,
			scale = grown(id),
			on_press = p.on_press,
			on_release = p.on_release,
			label = function(): string
				local a = now:get()
				return `{a.name}, {dock.mood(a)}`
			end,
			opacity = function(): number
				return if model.standing_of(id).offline then 0.55 else 1
			end,
			on_click = function()
				pressed:set("")
				local a = now:peek()
				if dock.chats_here(a) then
					M.toggle(id)
				else
					tell("dock.open", { agent = id })
				end
			end,
			parts.Face {
				size = dock.FACE,
				agent = function(): roster.Agent?
					return now:get()
				end,
			},
		},
	}
end

-- The call button: it calls whoever the dock reaches, and while there is a call it says so and ends it. Like every row it is pressed without the window taking the keyboard.
local function failed_call(err: any)
	local why = parts.why(err)
	call_said:set(why)
	ui.after(6000, function()
		if call_said:peek() == why then
			call_said:set("")
		end
	end)
end

local function calling(): Node
	local function who(): string
		local a = if dock.calling() then dock.called() else dock.callee()
		return if a then a.name else ""
	end
	return ui.show(
		dock.can_call,
		cell {
			on_hover = hover("call"),
			round {
				id = "dock-call",
				class = "dock-call",
				color = function(): string
					return if dock.calling() then "$danger" else "$text.secondary"
				end,
				label = function(): string
					if not dock.calling() then
						return ui.t("agents.call.tooltip", { name = who() }):get()
					end
					return if who() ~= "" then ui.t("dock.call.end_with", { name = who() }):get() else ui.t("dock.call.end"):get()
				end,
				on_click = function()
					call_said:set("")
					dock.toggle_call(failed_call)
				end,
				ui.show(dock.calling, ds.Icon { name = "phone-down", size = 20 }, ds.Icon { name = "waveform", size = 20 }),
			},
		}
	)
end

-- Who or what the pointer is on, and what it is doing.
local function card(): Node
	local function agent(): roster.Agent?
		if over:get() == "call" then
			return if dock.calling() then dock.called() else dock.callee()
		end
		return roster.agent(over:get())
	end
	return ui.column {
		id = "dock-card",
		absolute = true,
		left = function(): number
			return laid:get().card_x
		end,
		top = card_y,
		w = dock.CARD_W,
		h = dock.CARD_H,
		px = "$space.4",
		justify = "center",
		gap = "$wavex.space.hair",
		rounded = "$radius.xl",
		bg = "$wavex.menu.solid",
		border = 1,
		border_color = "$border",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.1",
			ui.show(function(): boolean
				local a = agent()
				return a ~= nil and a.chief == true
			end, ui.div { color = "$text.tertiary", shrink = 0, ds.Icon { name = "star-bold", size = 12 } }),
			ds.Text {
				function(): string
					if over:get() == "needs" then
						return ui.t("agents.tabs.inbox"):get()
					end
					local a = agent()
					if a then
						return a.name
					end
					return if over:get() == "call" then ui.t("shell.voice.title"):get() else ""
				end,
				style = "body",
				weight = "$font.weight.medium",
				truncate = true,
				literal = true,
			},
		},
		ds.Text {
			function(): string
				if over:get() == "needs" then
					return ui.t("dock.needs.waiting", { n = dock.needing() }):get()
				end
				if over:get() == "call" then
					if call_said:get() ~= "" then
						return call_said:get()
					end
					return if dock.calling() then dock.call_status() else ui.t("dock.call.start"):get()
				end
				local a = agent()
				return if a then dock.doing(a) else ""
			end,
			style = "caption",
			tone = "secondary",
			truncate = true,
			literal = true,
		},
	}
end

local function strip(): Node
	return ui.column {
		id = "dock-strip",
		absolute = true,
		left = function(): number
			return laid:get().strip.x
		end,
		top = function(): number
			return laid:get().strip.y
		end,
		w = dock.STRIP,
		h = function(): number
			return laid:get().strip.h
		end,
		rounded = "$dock.strip.radius",
		bg = "$wavex.menu.solid",
		border = 1,
		border_color = "$border",
		overflow = "hidden",
		role = "toolbar",
		label = ui.t("dock.label"),
		grip(),
		needing(),
		-- More seats than it shows: the list scrolls, and fades out at its ends.
		ui.presence(function(): boolean
			return #dock.agents:get() > dock.MOST
		end, function(many: boolean): Node
			return ui.scroll {
				id = "dock-seats",
				w = dock.STRIP,
				h = function(): number
					return laid:get().list_h
				end,
				shrink = 0,
				offset = scrolled,
				overscroll = "contain",
				fade = if many then { 18, 30 } else nil,
				ui.each(dock.agents :: any, seat, {
					key = function(a: roster.Agent): string
						return a.id
					end,
				}),
			}
		end, { w = dock.STRIP, shrink = 0 }),
		calling(),
	}
end

local function panel(): Node
	local function agent(): roster.Agent?
		return dock.open_agent()
	end
	local function calling_this(): boolean
		local a = agent()
		local with = dock.called()
		return dock.calling() and a ~= nil and with ~= nil and with.id == a.id
	end
	return ui.div {
		id = "dock-panel-frame",
		absolute = true,
		left = function(): number
			local p = laid:get().panel
			return if p then p.x else 0
		end,
		top = function(): number
			local p = laid:get().panel
			return if p then p.y else 0
		end,
		w = dock.PANEL_W,
		h = function(): number
			local p = laid:get().panel
			return if p then p.h else dock.PANEL_H
		end,
		rounded = "$dock.panel.radius",
		bg = "$wavex.menu.solid",
		border = 1,
		border_color = "$border",
		shadow = "$wavex.menu.shadow",
		overflow = "hidden",
		on_mount = function(el: any)
			if not motion.reduced_now() then
				anime.animate(el, { opacity = { 0, 1 }, scale = { 0.97, 1 }, duration = 180, ease = "out(3)" })
			end
		end,
		chat.Panel {
			agent = agent,
			chat = function(): string?
				local a = agent()
				return if a then a.mainChatId else nil
			end,
			close = M.close,
			main = function()
				local a = agent()
				if a then
					tell("dock.open", { agent = a.id, chat = a.mainChatId })
					if not dock.pinned:peek() then
						M.close()
					end
				end
			end,
			call = function()
				local a = agent()
				if not a then
					return
				end
				if dock.calling() and not calling_this() then
					-- Another call is on: this button doesn't end it from here.
					return
				end
				dock.toggle_call(failed_call, a)
			end,
			call_state = function(): chat.CallState
				if not dock.calling() then
					return "idle"
				end
				return if calling_this() then "this" else "other"
			end,
			call_label = function(): string
				local a = agent()
				local name = if a then a.name else ""
				if not dock.calling() then
					return ui.t("dock.panel.call", { name = name }):get()
				elseif calling_this() then
					return ui.t("dock.call.end_with", { name = name }):get()
				end
				local with = dock.called()
				return ui.t("dock.panel.call_busy", { name = if with then with.name else "" }):get()
			end,
		},
	}
end

function M.Dock(): Node
	return ui.div {
		id = "dock",
		w_full = true,
		h_full = true,
		relative = true,
		strip(),
		ui.show(card_shown, card),
		-- The panel is built again for each agent opened: its field and its scroll start afresh.
		ui.presence(function(): string
			return if panel_open() then dock.opened:get() else ""
		end, function(id: string): Node
			if id == "" then
				return ui.div {}
			end
			return panel()
		end),
	}
end

return M
