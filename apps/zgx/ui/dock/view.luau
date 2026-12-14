-- The dock's content: a strip of the person's agents against the screen's edge, the chief first, each with how it is doing, the count of what needs the person above them, a call button under them, and beside whatever the pointer is on, a card with its name and what it is doing. A click opens the app there; the call button calls the chief, and ends the call while there is one. It tells its window (src/dock.rs) which parts of it are there to see and press; the rest of the window is air the pointer goes through.

local ds = require("@ds")
local roster = require("@account/roster")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local dock = require("@app/dock/model")

local M = {}

-- The window isn't there in a test or a preview's first window: nothing is told then.
local function tell(name: string, arg: any)
	pcall(ui.invoke, name, arg)
end

-- What the pointer is on: an agent's id, "needs" for the count, "call" for the call button, or nothing.
local over = ui.state("dock_over", "")
local dragging = ui.state("dock_dragging", false)
-- Why the last call couldn't be started, for a moment: the strip has no room for a notice, so its card says it.
local call_said = ui.state("dock_call_said", "")

local function needs(): boolean
	return dock.needing() > 0
end

local laid = ui.computed(function(): dock.Layout
	return dock.layout(#dock.agents:get(), needs(), dock.window:get(), dock.can_call())
end)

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

ui.effect(function()
	local l = laid:get()
	local solid: { dock.Rect } = { l.strip }
	local at = over_index()
	if at and dock.window:get().shaped then
		table.insert(solid, { x = l.card_x, y = dock.card_y(l, at), w = dock.CARD_W, h = dock.CARD_H })
	elseif on_call() and dock.window:get().shaped then
		table.insert(solid, { x = l.card_x, y = dock.call_card_y(l), w = dock.CARD_W, h = dock.CARD_H })
	end
	tell("dock.layout", { count = #dock.agents:get(), w = l.w, h = l.h, solid = solid })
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

-- The handle the dock is moved by: along its edge, or across to the other one.
local function grip(): Node
	return ui.row {
		id = "dock-grip",
		w = dock.STRIP,
		h = dock.GRIP,
		shrink = 0,
		items = "center",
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

local function needing(): Node
	return ui.show(
		needs,
		cell {
			on_hover = hover("needs"),
			parts.pressable {
				id = "dock-needs",
				class = "dock-needs",
				interactive = true,
				w = dock.FACE,
				h = dock.FACE,
				items = "center",
				justify = "center",
				relative = true,
				color = "$text.secondary",
				label = function(): string
					return ui.t("dock.needs.label", { n = dock.needing() }):get()
				end,
				on_click = function()
					tell("dock.open", { needs = true })
				end,
				ds.Icon { name = "inbox", size = 18 },
				ui.div {
					absolute = true,
					right = -4,
					top = -4,
					ds.Count { n = dock.needing, tone = "warning", solid = true },
				},
			},
		}
	)
end

local function agent_row(_a: roster.Agent, _i: number, now: State<roster.Agent>): Node
	local id = now:peek().id
	return cell {
		on_hover = hover(id),
		parts.pressable {
			class = "dock-agent",
			interactive = true,
			w = dock.FACE,
			h = dock.FACE,
			items = "center",
			justify = "center",
			label = function(): string
				local a = now:get()
				return `{a.name}, {dock.mood(a)}`
			end,
			opacity = function(): number
				return if model.standing_of(id).offline then 0.55 else 1
			end,
			on_click = function()
				tell("dock.open", { agent = id })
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
local function calling(): Node
	local function who(): string
		local a = if dock.calling() then dock.called() else dock.callee()
		return if a then a.name else ""
	end
	return ui.show(
		dock.can_call,
		cell {
			on_hover = hover("call"),
			parts.pressable {
				id = "dock-call",
				class = "dock-call",
				interactive = true,
				w = dock.FACE,
				h = dock.FACE,
				items = "center",
				justify = "center",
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
					dock.toggle_call(function(err: any)
						local why = parts.why(err)
						call_said:set(why)
						ui.after(6000, function()
							if call_said:peek() == why then
								call_said:set("")
							end
						end)
					end)
				end,
				ui.show(dock.calling, ds.Icon { name = "phone-down", size = 18 }, ds.Icon { name = "waveform", size = 18 }),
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
		top = function(): number
			if on_call() then
				return dock.call_card_y(laid:get())
			end
			return dock.card_y(laid:get(), over_index() or 1)
		end,
		w = dock.CARD_W,
		h = dock.CARD_H,
		px = "$space.3",
		justify = "center",
		gap = "$space.1",
		rounded = "$radius.lg",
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
			end, ui.div { color = "$accent", shrink = 0, ds.Icon { name = "star-bold", size = 12 } }),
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
				style = "label",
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
			style = "label",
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
		rounded = "$radius.xl",
		bg = "$wavex.menu.solid",
		border = 1,
		border_color = "$border",
		overflow = "hidden",
		role = "toolbar",
		label = ui.t("dock.label"),
		grip(),
		needing(),
		ui.scroll {
			w = dock.STRIP,
			h = function(): number
				return laid:get().list_h
			end,
			shrink = 0,
			ui.each(dock.agents :: any, agent_row, {
				key = function(a: roster.Agent): string
					return a.id
				end,
			}),
		},
		calling(),
	}
end

function M.Dock(): Node
	return ui.div {
		id = "dock",
		w_full = true,
		h_full = true,
		relative = true,
		strip(),
		-- The card is there while the pointer is on a row, where the window has room for it.
		ui.show(function(): boolean
			return (over_index() ~= nil or on_call()) and dock.window:get().shaped
		end, card),
	}
end

return M
