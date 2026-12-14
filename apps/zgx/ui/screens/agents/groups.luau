-- The groups the agents sit in, managed in one place: each renamed, given a colour, moved before or after its neighbours, or deleted, and new ones made.

local ds = require("@ds")
local toast = require("@ds/toast")
local roster = require("@account/roster")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local rank = require("@app/screens/agents/rank")

local M = {}

local COLOUR_W = 132

local open = ui.state("agents_groups_open", false)
local adding = ui.state("agents_groups_new", "")
-- The group whose row asks whether it should really go.
local doomed = ui.state("agents_groups_doomed", nil :: string?)

local function trimmed(s: string): string
	return string.match(s, "^%s*(.-)%s*$") or ""
end

local function failed(err: any)
	toast.show { title = ui.t("agents.groups.failed"):get(), body = parts.why(err), tone = "danger" }
end

local function done() end

-- Enter in one of the dialog's fields does that field's work and goes no further: the dialog would take it for Done and close.
local function on_enter(run: () -> ())
	return function(e: any): boolean?
		if e.key == "Enter" and not (e.shift or e.cmd or e.alt or e.ctrl) then
			run()
			return true
		end
		return nil
	end
end

function M.open()
	ui.batch(function()
		adding:set("")
		doomed:set(nil)
		open:set(true)
	end)
end

local function placed(key: string?): boolean
	return key ~= nil and key ~= ""
end

-- Moves the group one place up or down. A place is a text between its new neighbours', so one move writes one group; only the first move among groups nobody has placed, or one between two that share a place, gives every group its place.
local function move(id: string, by: number)
	local order = table.clone(model.groups:peek())
	local at: number? = nil
	for i, g in order do
		if g.id == id then
			at = i
		end
	end
	if not at then
		return
	end
	local to = at + by
	if to < 1 or to > #order then
		return
	end
	local moved = table.remove(order, at) :: roster.Group
	table.insert(order, to, moved)
	local before = if order[to - 1] then order[to - 1].orderKey else nil
	local after = if order[to + 1] then order[to + 1].orderKey else nil
	local all_placed = true
	for _, g in order do
		all_placed = all_placed and (g.id == id or placed(g.orderKey))
	end
	if all_placed and not (before and after and before >= after) then
		roster.save_group(id, { orderKey = rank.between(before, after) }):after(done, failed)
		return
	end
	for i, key in rank.after(nil, #order) do
		if order[i].orderKey ~= key then
			roster.save_group(order[i].id, { orderKey = key }):after(done, failed)
		end
	end
end

local function add()
	local called = trimmed(adding:peek())
	if called == "" then
		return
	end
	adding:set("")
	roster.save_group(nil, { name = called, orderKey = model.key_for_new_group() }):after(done, failed)
end

local function colours(): { any }
	local list: { any } = { { value = "", label = ui.t("agents.groups.no_color") } }
	for _, h in model.HUES do
		table.insert(list, { value = h, label = ui.t(`shell.sidebar.project.edit.hue.{h}`) })
	end
	return list
end

local function row(_g: roster.Group, _i: number, now: State<roster.Group>): Node
	local id = now:peek().id
	local name = ui.state(`agents_group_name_{id}`, now:peek().name)
	local hue = ui.state(`agents_group_hue_{id}`, now:peek().hue or "")
	-- The name already asked for: Enter and then leaving the field is one rename, not two.
	local sent: string? = nil
	-- What the fields show follows the group, as when another device renames it.
	ui.effect(function()
		local g = now:get()
		sent = nil
		if name:peek() ~= g.name then
			name:set(g.name)
		end
		if hue:peek() ~= (g.hue or "") then
			hue:set(g.hue or "")
		end
	end)
	local function called(): string
		return now:get().name
	end
	local function rename()
		local text = trimmed(name:peek())
		local was = now:peek().name
		if text == "" then
			name:set(was)
		elseif text ~= was and text ~= sent then
			sent = text
			roster.save_group(id, { name = text }):after(done, function(err: any)
				sent = nil
				name:set(now:peek().name)
				failed(err)
			end)
		end
	end
	local function place(): number
		for i, g in model.groups:get() do
			if g.id == id then
				return i
			end
		end
		return 0
	end
	local function going(): boolean
		return doomed:get() == id
	end
	return ui.column {
		id = `agents-group-{id}`,
		w_full = true,
		gap = "$space.2",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.2",
			ds.TextField {
				value = name,
				name = ui.t("agents.groups.name", { name = called }),
				on_key = on_enter(rename),
				on_focus_change = function(focused: boolean)
					if not focused then
						rename()
					end
				end,
				grow = 1,
			},
			ds.Select {
				value = hue,
				name = ui.t("agents.groups.color", { name = called }),
				w = COLOUR_W,
				options = colours,
				on_change = function(h: any)
					roster.save_group(id, { hue = h }):after(done, failed)
				end,
			},
			ds.IconButton {
				icon = "arrow-up",
				label = ui.t("agents.groups.up", { name = called }),
				size = "sm",
				disabled = function(): boolean
					return place() <= 1
				end,
				on_click = function()
					move(id, -1)
				end,
			},
			ds.IconButton {
				icon = "arrow-down",
				label = ui.t("agents.groups.down", { name = called }),
				size = "sm",
				disabled = function(): boolean
					return place() >= #model.groups:get()
				end,
				on_click = function()
					move(id, 1)
				end,
			},
			ds.IconButton {
				icon = "trash-bin-minimalistic",
				label = ui.t("agents.groups.delete", { name = called }),
				size = "sm",
				on_click = function()
					doomed:set(if doomed:peek() == id then nil else id)
				end,
			},
		},
		ui.show(
			function(): boolean
				return not going()
			end,
			ds.Text {
				function(): string
					return ui.t("agents.groups.members", { n = #model.members(id) }):get()
				end,
				style = "caption",
				tone = "tertiary",
			}
		),
		-- Deleting says first where its agents go: the engine removes the group and leaves them, in no group.
		ui.show(
			going,
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.2",
				ds.Text {
					function(): string
						return ui.t("agents.groups.delete_body", { name = called(), n = #model.members(id) }):get()
					end,
					style = "caption",
					tone = "secondary",
					wrap = true,
					grow = 1,
					min_w = 0,
				},
				ds.Button {
					ui.t("common.cancel") :: any,
					tone = "ghost",
					size = "sm",
					on_click = function()
						doomed:set(nil)
					end,
				},
				ds.Button {
					ui.t("agents.groups.delete_confirm") :: any,
					tone = "danger",
					size = "sm",
					on_click = function()
						doomed:set(nil)
						roster.delete_group(id):after(done, failed)
					end,
				},
			}
		),
	}
end

function M.Dialog(): Node
	return ds.Dialog {
		open = open,
		title = ui.t("agents.groups.title"),
		size = "md",
		cancel = false,
		confirm = { label = ui.t("agents.groups.done") },
		ui.column {
			id = "agents-groups",
			w_full = true,
			gap = "$space.4",
			ui.show(function(): boolean
				return #model.groups:get() == 0
			end, ds.Text { ui.t("agents.groups.none"), style = "body", tone = "secondary", wrap = true }),
			ui.each(model.groups :: any, row, {
				key = function(g: roster.Group): string
					return g.id
				end,
				w_full = true,
				gap = "$space.4",
			}),
			ui.row {
				w_full = true,
				items = "end",
				gap = "$space.2",
				ds.TextField {
					value = adding,
					label = ui.t("agents.groups.new"),
					on_key = on_enter(add),
					grow = 1,
				},
				ds.Button {
					ui.t("agents.groups.add") :: any,
					tone = "secondary",
					disabled = function(): boolean
						return trimmed(adding:get()) == ""
					end,
					on_click = add,
				},
			},
		},
	}
end

return M
