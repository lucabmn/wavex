-- The dock's content: a floating sidebar of the person's agents beside the screen's edge, in the look of the main window's sidebar. At its head what waits for the person, then each agent in a quiet row with how it is doing, then what the agents are at; at its foot the call. A click on a row opens that chat in the sidebar itself (dock/chat), with a way back to the list. The person resizes it by its inner side and its foot, folds it to a rail of faces, or turns it off; the window (src/dock.rs) keeps all of that in dock.json and is told here how large the sidebar is.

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
		panel = { radius = 16 },
		field = { radius = 20 },
		bubble = { radius = 18, mine = "{wavex.secondary.hover}", theirs = "{wavex.secondary.bg}" },
	},
}

-- The window isn't there in a test or a preview's first window: nothing is told then.
local function tell(name: string, arg: any)
	pcall(ui.invoke, name, arg)
end

-- Why the last call couldn't be started, for a moment.
local call_said = ui.state("dock_call_said", "")
-- Folded to the rail, as last chosen here until the window says so too.
local folded_said = ui.state("dock_folded_said", nil :: boolean?)
-- The size while a grip is held, and the size it was let go at until the window has kept it.
local live_size = ui.state("dock_live_size", nil :: { w: number, h: number }?)
local kept_size = ui.state("dock_kept_size", nil :: { w: number, h: number }?)
local grip_axes = ui.state("dock_grip", "")
local grip_from = { w = dock.W, h = dock.H }
local dragging = ui.state("dock_dragging", false)

local function needs(): boolean
	return dock.needing() > 0
end

function M.collapsed(): boolean
	local said = folded_said:get()
	if said ~= nil then
		return said
	end
	return dock.window:get().collapsed == true
end

local laid = ui.computed(function(): dock.Layout
	local win = dock.window:get()
	local size = live_size:get() or kept_size:get()
	return dock.layout(win, M.collapsed(), size, { count = #dock.agents:get(), needs = needs(), call = dock.can_call() })
end)

ui.effect(function()
	local l = laid:get()
	tell("dock.layout", { count = #dock.agents:get(), w = l.w, h = l.h, solid = dock.solid(l), anchor = { x = 0, y = 0, w = l.w, h = l.h } })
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

-- The pointer went on while a grip is held: the size follows it.
ui.effect(function()
	local s = dock.stretch:get()
	local axes = grip_axes:get()
	if axes == "" or not s.on then
		return
	end
	live_size:set(dock.stretched(grip_from, s.dx, s.dy, dock.window:peek().edge, axes))
end)

function M.close()
	ui.batch(function()
		dock.opened:set("")
		dock.task:set({ agent = "", chat = "" })
		dock.pinned:set(false)
	end)
end

-- Folds the sidebar to its rail, or unfolds it.
function M.fold(on: boolean)
	folded_said:set(on)
	tell("dock.collapse", on)
end

-- Opens an agent's chat in the sidebar, or the main window where the sidebar can't show it.
function M.go(a: roster.Agent, task: string?)
	if dock.chats_here(a) then
		if M.collapsed() then
			M.fold(false)
		end
		dock.open(a, task)
	else
		tell("dock.open", { agent = a.id, chat = task })
	end
end

-- The open chat takes the keyboard, to be written in, and gives it back as it closes. An agent that leaves the list takes its chat with it.
local was_open = false
ui.effect(function()
	local open = dock.opened:get() ~= ""
	if open ~= was_open then
		was_open = open
		tell("dock.focus", open)
	end
end)
ui.effect(function()
	if dock.opened:get() ~= "" and dock.open_agent() == nil and #dock.agents:get() > 0 then
		ui.after(0, function()
			if dock.open_agent() == nil then
				M.close()
			end
		end)
	end
end)

local function failed_call(err: any)
	local why = parts.why(err)
	call_said:set(why)
	ui.after(6000, function()
		if call_said:peek() == why then
			call_said:set("")
		end
	end)
end

local function who_called(): string
	local a = if dock.calling() then dock.called() else dock.callee()
	return if a then a.name else ""
end

local function call_label(): string
	if not dock.calling() then
		return ui.t("agents.call.tooltip", { name = who_called() }):get()
	end
	local who = who_called()
	return if who ~= "" then ui.t("dock.call.end_with", { name = who }):get() else ui.t("dock.call.end"):get()
end

-- The handle the sidebar is moved by: along its edge, or across to the other one.
local function drag_handlers(): { [string]: any }
	return {
		on_press = function()
			local win = dock.window:peek()
			if win.resizable or win.shaped then
				dragging:set(true)
				tell("dock.drag", "start")
			end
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
	}
end

local function head_button(props: { [any]: any }): Node
	props.size = "md"
	props.tone = props.tone or "quiet"
	return ds.IconButton(props)
end

-- The fold points at the screen's edge the sidebar folds towards, the unfold away from it.
local function fold_icon(folding: boolean): () -> any
	return function(): any
		local right = dock.window:get().edge ~= "left"
		return if folding == right then "alt-arrow-right" else "alt-arrow-left"
	end
end

local function head(): Node
	local drag = drag_handlers()
	return ui.row {
		id = "dock-head",
		w_full = true,
		h = dock.HEAD,
		shrink = 0,
		pl = "$space.4",
		pr = "$space.2",
		gap = "$space.1",
		items = "center",
		ui.row {
			id = "dock-grip",
			grow = 1,
			min_w = 0,
			h_full = true,
			items = "center",
			gap = "$space.2",
			cursor = "grab",
			on_press = drag.on_press,
			on_pointer_move = drag.on_pointer_move,
			on_release = drag.on_release,
			ds.Text { ui.t("dock.title"), style = "body", weight = "$font.weight.semibold", truncate = true },
			ui.show(needs, ds.Count { n = dock.needing, tone = "warning", solid = true }),
		},
		ui.show(function()
			return dock.window:get().primary == true
		end, head_button {
			id = "dock-unpin-primary",
			icon = "pin",
			label = ui.t("dock.unpin_primary"),
			tooltip_side = "bottom",
			lit = true,
			on_click = function()
				tell("dock.primary", false)
			end,
		}, head_button {
			id = "dock-pin-primary",
			icon = "pin",
			label = ui.t("dock.pin_primary"),
			tooltip_side = "bottom",
			on_click = function()
				tell("dock.primary", true)
			end,
		}),
		head_button {
			id = "dock-open-main",
			icon = "arrow-up-right",
			label = ui.t("dock.open_main"),
			on_click = function()
				tell("dock.open", {})
			end,
		},
		head_button {
			id = "dock-collapse",
			icon = fold_icon(true),
			label = ui.t("dock.collapse"),
			on_click = function()
				M.fold(true)
			end,
		},
		head_button {
			id = "dock-off",
			icon = "close",
			label = ui.t("dock.off"),
			on_click = function()
				tell("dock.off", true)
			end,
		},
	}
end

-- A section's title over its rows.
local function section(id: string, title: () -> string, trail: Node?): Node
	return ui.row {
		id = id,
		w_full = true,
		h = ui.raw(28, "a section title's line"),
		shrink = 0,
		px = "$space.3",
		pt = "$space.2",
		items = "center",
		ds.SectionTitle { title, trail = trail },
	}
end

-- A quiet row of two lines: what, then whose and what it says. Pressed like the sidebar's own rows.
local function line_row(props: { id: string?, label: () -> string, icon: Node, title: () -> string, sub: () -> string, on_click: () -> () }): Node
	return parts.pressable {
		id = props.id,
		class = "dock-row",
		direction = "row",
		interactive = true,
		role = "button",
		label = props.label,
		w_full = true,
		h = ui.raw(40, "a two-line row, a step of the buttons"),
		shrink = 0,
		px = "$space.3",
		gap = "$space.3",
		items = "center",
		rounded = "$radius.lg",
		cursor = "pointer",
		hover = { bg = "$hover" },
		active = { bg = "$pressed" },
		on_click = props.on_click,
		ui.row { w = ui.raw(20, "the status sign's column"), shrink = 0, justify = "center", props.icon },
		ui.column {
			grow = 1,
			min_w = 0,
			gap = 0,
			ds.Text { props.title, style = "body", truncate = true, literal = true },
			ds.Text { props.sub, style = "caption", tone = "tertiary", truncate = true, literal = true },
		},
	}
end

local function card_title(card: model.Card): string
	if card.main or card.chat.title == "" then
		return card.agent.name
	end
	return card.chat.title
end

local function inbox(): Node
	local function shown(): boolean
		return #dock.inbox:get() > 0 or dock.requests() > 0
	end
	return ui.show(
		shown,
		ui.column {
			id = "dock-inbox",
			w_full = true,
			shrink = 0,
			gap = 0,
			section(
				"dock-inbox-title",
				function(): string
					return ui.t("dock.sections.needs"):get()
				end,
				head_button {
					id = "dock-needs",
					icon = "inbox",
					label = function(): string
						return ui.t("dock.needs.label", { n = dock.needing() }):get()
					end,
					on_click = function()
						tell("dock.open", { needs = true })
					end,
				}
			),
			ui.each(dock.inbox :: any, function(_c: model.Card, _i: number, now: State<model.Card>): Node
				return line_row {
					label = function(): string
						local c = now:get()
						return `{card_title(c)}, {c.agent.name}`
					end,
					icon = ds.StatusIcon {
						kind = function(): any
							return if now:get().chat.status == "failed" then "failed" else "input"
						end,
						size = 16,
					},
					title = function(): string
						return card_title(now:get())
					end,
					sub = function(): string
						local c = now:get()
						local said = model.note(c.chat)
						return if said then `{c.agent.name} · {said}` else c.agent.name
					end,
					on_click = function()
						local c = now:peek()
						M.go(c.agent, if c.main then nil else c.chat.id)
					end,
				}
			end, {
				key = function(c: model.Card): string
					return c.chat.id
				end,
			}),
			-- What only the main window answers: a line that opens it there.
			ui.show(function(): boolean
				return dock.requests() > 0
			end, line_row {
				id = "dock-requests",
				label = function(): string
					return ui.t("dock.requests", { n = dock.requests() }):get()
				end,
				icon = ds.Icon { name = "inbox", size = 16 },
				title = function(): string
					return ui.t("dock.requests", { n = dock.requests() }):get()
				end,
				sub = function(): string
					return ui.t("dock.open_main"):get()
				end,
				on_click = function()
					tell("dock.open", { needs = true })
				end,
			}),
		}
	)
end

local function agents(): Node
	return ui.column {
		id = "dock-agents",
		w_full = true,
		shrink = 0,
		gap = 0,
		section("dock-agents-title", function(): string
			return ui.t("dock.sections.agents"):get()
		end),
		ui.each(dock.agents :: any, function(_a: roster.Agent, _i: number, now: State<roster.Agent>): Node
			local id = now:peek().id
			return ui.div {
				id = `dock-agent-{id}`,
				w_full = true,
				px = "$space.1",
				opacity = function(): number
					return if model.standing_of(id).offline then 0.55 else 1
				end,
				ds.AgentRow.Row {
					agent = function(): any
						return dock.row(now:get())
					end,
					compact = function(): boolean
						return true
					end,
					selected = function(): boolean
						return dock.opened:get() == id
					end,
					says = function(_a: any): string
						return dock.mood(now:get())
					end,
					on_click = function()
						M.go(now:peek())
					end,
				},
			}
		end, {
			key = function(a: roster.Agent): string
				return a.id
			end,
		}),
	}
end

local function tasks(): Node
	return ui.show(
		function(): boolean
			return #dock.working:get() > 0
		end,
		ui.column {
			id = "dock-tasks",
			w_full = true,
			shrink = 0,
			gap = 0,
			section("dock-tasks-title", function(): string
				return ui.t("dock.sections.tasks"):get()
			end),
			ui.each(dock.working :: any, function(_c: model.Card, _i: number, now: State<model.Card>): Node
				return line_row {
					label = function(): string
						local c = now:get()
						return `{card_title(c)}, {c.agent.name}`
					end,
					icon = ds.StatusIcon { kind = "working", size = 16 },
					title = function(): string
						return card_title(now:get())
					end,
					sub = function(): string
						return now:get().agent.name
					end,
					on_click = function()
						local c = now:peek()
						M.go(c.agent, c.chat.id)
					end,
				}
			end, {
				key = function(c: model.Card): string
					return c.chat.id
				end,
			}),
		}
	)
end

-- The call: whoever the dock reaches, and while there is a call how it stands, and a click ends it.
local function foot(): Node
	return ui.show(
		dock.can_call,
		ui.row {
			id = "dock-foot",
			w_full = true,
			h = dock.FOOT,
			shrink = 0,
			px = "$space.2",
			items = "center",
			border_sides = { 1, 0, 0, 0 },
			border_color = "$border.subtle",
			parts.pressable {
				id = "dock-call",
				class = "dock-call",
				direction = "row",
				interactive = true,
				role = "button",
				w_full = true,
				h = ui.raw(40, "the call's row, a step of the buttons"),
				px = "$space.3",
				gap = "$space.3",
				items = "center",
				rounded = "$radius.lg",
				cursor = "pointer",
				hover = { bg = "$hover" },
				active = { bg = "$pressed" },
				color = function(): string
					return if dock.calling() then "$danger" else "$text.secondary"
				end,
				label = call_label,
				on_click = function()
					call_said:set("")
					dock.toggle_call(failed_call)
				end,
				ui.show(dock.calling, ds.Icon { name = "phone-down", size = 18 }, ds.Icon { name = "waveform", size = 18 }),
				ds.Text {
					function(): string
						if call_said:get() ~= "" then
							return call_said:get()
						elseif dock.calling() then
							return dock.call_status()
						end
						return ui.t("dock.call.with", { name = who_called() }):get()
					end,
					style = "body",
					tone = "secondary",
					truncate = true,
					literal = true,
					grow = 1,
				},
			},
		}
	)
end

local function list(): Node
	return ui.column {
		w_full = true,
		h_full = true,
		head(),
		ui.scroll {
			id = "dock-list",
			w_full = true,
			grow = 1,
			overscroll = "contain",
			fade = { 12, 24 },
			ui.column {
				w_full = true,
				pb = "$space.2",
				gap = "$space.1",
				inbox(),
				agents(),
				tasks(),
			},
		},
		foot(),
	}
end

local function opened_chat(): Node
	local function agent(): roster.Agent?
		return dock.open_agent()
	end
	local function calling_this(): boolean
		local a = agent()
		local with = dock.called()
		return dock.calling() and a ~= nil and with ~= nil and with.id == a.id
	end
	return chat.Panel {
		inline = true,
		agent = agent,
		chat = dock.open_chat,
		close = M.close,
		main = function()
			local a = agent()
			if a then
				tell("dock.open", { agent = a.id, chat = dock.open_chat() })
			end
		end,
		call = function()
			local a = agent()
			if not a or (dock.calling() and not calling_this()) then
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
	}
end

-- The folded sidebar: a rail of faces with how each is doing, what waits, and the call; a click unfolds it at that agent's chat.
local function rail(): Node
	local function round(props: { [any]: any }): Node
		props.interactive = true
		props.role = props.role or "button"
		props.w = ui.raw(40, "a rail seat")
		props.h = ui.raw(40, "a rail seat")
		props.items = "center"
		props.justify = "center"
		props.rounded = "$radius.full"
		props.cursor = "pointer"
		props.hover = { bg = "$hover" }
		props.active = { bg = "$pressed" }
		return ui.row { w_full = true, h = dock.RAIL_ROW, shrink = 0, items = "center", justify = "center", parts.pressable(props) }
	end
	local drag = drag_handlers()
	return ui.column {
		w_full = true,
		h_full = true,
		items = "center",
		ui.column {
			id = "dock-grip",
			w_full = true,
			h = dock.HEAD,
			shrink = 0,
			items = "center",
			justify = "center",
			on_press = drag.on_press,
			on_pointer_move = drag.on_pointer_move,
			on_release = drag.on_release,
			head_button {
				id = "dock-expand",
				icon = fold_icon(false),
				label = ui.t("dock.expand"),
				on_click = function()
					M.fold(false)
				end,
			},
		},
		ui.show(
			needs,
			round {
				id = "dock-needs",
				relative = true,
				color = "$text.secondary",
				label = function(): string
					return ui.t("dock.needs.label", { n = dock.needing() }):get()
				end,
				on_click = function()
					tell("dock.open", { needs = true })
				end,
				ds.Icon { name = "inbox", size = 18 },
				ui.div { absolute = true, right = 0, top = 0, ds.Count { n = dock.needing, tone = "warning", solid = true } },
			}
		),
		ui.scroll {
			id = "dock-seats",
			w_full = true,
			grow = 1,
			overscroll = "contain",
			ui.each(dock.agents :: any, function(_a: roster.Agent, _i: number, now: State<roster.Agent>): Node
				local id = now:peek().id
				return round {
					class = "dock-agent",
					label = function(): string
						local a = now:get()
						return `{a.name}, {dock.mood(a)}`
					end,
					opacity = function(): number
						return if model.standing_of(id).offline then 0.55 else 1
					end,
					on_click = function()
						M.go(now:peek())
					end,
					parts.Face {
						size = 32,
						agent = function(): roster.Agent?
							return now:get()
						end,
						status = function(): any
							return parts.status(id)
						end,
					},
				}
			end, {
				key = function(a: roster.Agent): string
					return a.id
				end,
			}),
		},
		ui.show(
			dock.can_call,
			round {
				id = "dock-call",
				class = "dock-call",
				color = function(): string
					return if dock.calling() then "$danger" else "$text.secondary"
				end,
				label = call_label,
				on_click = function()
					call_said:set("")
					dock.toggle_call(failed_call)
				end,
				ui.show(dock.calling, ds.Icon { name = "phone-down", size = 18 }, ds.Icon { name = "waveform", size = 18 }),
			}
		),
	}
end

-- A grip at the sidebar's inner side, its foot, or their corner: held, the window measures the pointer and the size follows it.
local function grip(axes: string): Node
	local inner_left = function(): boolean
		return dock.window:get().edge ~= "left"
	end
	local props: { [string]: any } = {
		id = `dock-resize-{axes}`,
		absolute = true,
		cursor = "col_resize",
		label = ui.t("dock.resize"),
		on_press = function()
			local p = laid:peek().panel
			grip_from = { w = p.w, h = p.h }
			grip_axes:set(axes)
			tell("dock.resize", "start")
		end,
		on_pointer_move = function()
			if grip_axes:peek() ~= "" then
				tell("dock.resize", "move")
			end
		end,
		on_release = function()
			if grip_axes:peek() == "" then
				return
			end
			tell("dock.resize", "end")
			local size = live_size:peek()
			ui.batch(function()
				grip_axes:set("")
				if size then
					kept_size:set(size)
					live_size:set(nil)
				end
			end)
			if size then
				tell("dock.size", size)
			end
		end,
	}
	if axes == "x" then
		props.top = 0
		props.bottom = dock.GRIP
		props.w = dock.GRIP
		props.left = function(): number
			return if inner_left() then 0 else laid:get().panel.w - dock.GRIP
		end
	elseif axes == "y" then
		props.left = dock.GRIP
		props.right = dock.GRIP
		props.bottom = 0
		props.h = dock.GRIP
		props.cursor = "row_resize"
	else
		props.bottom = 0
		props.w = dock.CORNER
		props.h = dock.CORNER
		props.left = function(): number
			return if inner_left() then 0 else laid:get().panel.w - dock.CORNER
		end
	end
	-- Folded, or where the window can't be resized by its content, there is nothing to hold.
	return ui.show(function(): boolean
		local win = dock.window:get()
		return not M.collapsed() and (win.resizable == true or win.shaped)
	end, function(): Node
		return ui.div(props)
	end)
end

local function sidebar(): Node
	return ui.column {
		id = "dock-panel",
		absolute = true,
		left = function(): number
			return laid:get().panel.x
		end,
		top = function(): number
			return laid:get().panel.y
		end,
		w = function(): number
			return laid:get().panel.w
		end,
		h = function(): number
			return laid:get().panel.h
		end,
		rounded = "$dock.panel.radius",
		bg = "$wavex.menu.solid",
		border = 1,
		border_color = "$border",
		shadow = "$wavex.menu.shadow",
		overflow = "hidden",
		role = "group",
		label = ui.t("dock.label"),
		on_mount = function(el: any)
			if not motion.reduced_now() then
				anime.animate(el, { opacity = { 0, 1 }, duration = 160, ease = "out(3)" })
			end
		end,
		-- Folded, open at a chat, or the list: each built afresh, so a chat's field and scroll start anew.
		ui.presence(function(): string
			if M.collapsed() then
				return "rail"
			end
			return if dock.open_agent() then `chat:{dock.opened:get()}:{dock.open_chat() or ""}` else "list"
		end, function(what: string): Node
			if what == "rail" then
				return rail()
			elseif what == "list" then
				return list()
			end
			return opened_chat()
		end),
		grip("x"),
		grip("y"),
		grip("xy"),
	}
end

function M.Dock(): Node
	return ui.div {
		id = "dock",
		w_full = true,
		h_full = true,
		relative = true,
		sidebar(),
	}
end

return M
