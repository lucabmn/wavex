-- The groups a team's agents sit in, for an admin: each renamed or deleted, and new ones made. Every change is said to the team as it is made, and what the team refuses is shown in its own words.

local ds = require("@ds")
local toast = require("@ds/toast")
local team = require("@account/team")
local parts = require("@app/screens/agents/parts")

local M = {}

local open = ui.state("team_groups_open", false)
local adding = ui.state("team_groups_new", "")
-- The group whose row asks whether it should really go.
local doomed = ui.state("team_groups_doomed", nil :: string?)

local groups = ui.computed(function(): { team.Group }
	return team.now:get().groups or {}
end)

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

-- How many of the team's agents sit in the group, as far as the person is told of them.
local function members(id: string): number
	local n = 0
	for _, a in team.now:get().agents or {} do
		if a.groupId == id then
			n += 1
		end
	end
	return n
end

local function add()
	local called = trimmed(adding:peek())
	if called == "" then
		return
	end
	adding:set("")
	team.save_group(nil, { name = called }):after(done, failed)
end

local function row(_g: team.Group, _i: number, now: State<team.Group>): Node
	local id = now:peek().id
	local name = ui.state(`team_group_name_{id}`, now:peek().name)
	-- The name already asked for: Enter and then leaving the field is one rename, not two.
	local sent: string? = nil
	-- What the field shows follows the group, as when another admin renames it.
	ui.effect(function()
		local g = now:get()
		sent = nil
		if name:peek() ~= g.name then
			name:set(g.name)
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
			team.save_group(id, { name = text }):after(done, function(err: any)
				sent = nil
				name:set(now:peek().name)
				failed(err)
			end)
		end
	end
	local function going(): boolean
		return doomed:get() == id
	end
	return ui.column {
		id = `team-group-{id}`,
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
					return ui.t("agents.groups.members", { n = members(id) }):get()
				end,
				style = "caption",
				tone = "tertiary",
			}
		),
		-- Deleting says first where its agents go: the team removes the group and leaves them, in no group.
		ui.show(
			going,
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.2",
				ds.Text {
					function(): string
						return ui.t("agents.groups.delete_body", { name = called(), n = members(id) }):get()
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
						team.delete_group(id):after(done, failed)
					end,
				},
			}
		),
	}
end

function M.Dialog(): Node
	team.watch_admin(function()
		open:set(false)
		adding:set("")
		doomed:set(nil)
	end)
	return ds.Dialog {
		open = open,
		title = ui.t("agents.team.groups.title"),
		size = "md",
		cancel = false,
		confirm = { label = ui.t("agents.groups.done") },
		ui.column {
			id = "team-groups",
			w_full = true,
			gap = "$space.4",
			ui.show(function(): boolean
				return #groups:get() == 0
			end, ds.Text { ui.t("agents.groups.none"), style = "body", tone = "secondary", wrap = true }),
			ui.each(groups :: any, row, {
				key = function(g: team.Group): string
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
