-- Settings → Devices, the team's part: the computers that belong to the team and to no person, where its agents run. An admin adds one (it then signs in with a line shown once) and removes one; nobody else is shown them here.

local ds = require("@ds")
local status = require("@ds/status")
local toast = require("@ds/toast")
local team = require("@account/team")

local M = {}

-- The most a device's name holds, as the team counts it.
local NAME_MOST = 64

local adding_open = ui.state("settings_team_device_adding_open", false)
local adding_name = ui.state("settings_team_device_adding_name", "")
local adding_busy = ui.state("settings_team_device_adding_busy", false)
-- The device just added and the command that signs it in, shown once.
local added = ui.state("settings_team_device_added", nil :: team.AddedDevice?)
local command_open = ui.state("settings_team_device_command_open", false)
local command_clock = ui.state("settings_team_device_command_clock", 0)
local removing = ui.state("settings_team_device_removing", "")
local removing_open = ui.state("settings_team_device_removing_open", false)
local removing_busy = ui.state("settings_team_device_removing_busy", false)
local clock = ui.state("settings_team_devices_clock", 0)
local generation = 0

local function reset()
	generation += 1
	adding_open:set(false)
	adding_busy:set(false)
	adding_name:set("")
	command_open:set(false)
	added:set(nil)
	removing_open:set(false)
	removing_busy:set(false)
	removing:set("")
end

local function trimmed(s: string): string
	return string.match(s, "^%s*(.-)%s*$") or ""
end

-- What went wrong, in the team's own sentence where it gave one.
local function why(err: any): string
	local word = if type(err) == "string" then err elseif type(err) == "table" or type(err) == "userdata" then err.message else nil
	if word == "offline" or word == "closed" then
		return ui.t("settings.engine.offline"):get()
	elseif type(word) == "string" and word ~= "" then
		return word
	end
	return ui.t("common.something_went_wrong"):get()
end

-- Whether the team's devices are the person's to keep: an admin's, while the team lets them in.
function M.shown(): boolean
	local now = team.now:get()
	return now.state == "ready" and now.access == "member" and now.admin
end

local function name_of(d: team.Device?): string
	return if d and d.name and d.name ~= "" then d.name else ui.t("settings.devices.team.unnamed"):get()
end

-- The team's agents at home on a device, in use or put away: each needs another once this one goes.
local function living(device: string): { team.Agent }
	local out: { team.Agent } = {}
	for _, a in team.agents:get() do
		if a.homeDeviceId == device then
			table.insert(out, a)
		end
	end
	return out
end

local function names(list: { team.Agent }): string
	local out: { string } = {}
	for _, a in list do
		table.insert(out, a.name)
	end
	return table.concat(out, ", ")
end

local function describe(d: team.Device): string
	local words: { string } = {}
	if not d.enrolled then
		table.insert(words, ui.t("settings.devices.team.waiting"):get())
	elseif d.online == true then
		table.insert(words, ui.t("settings.devices.online"):get())
	elseif d.seen then
		table.insert(words, ui.t("settings.devices.last_seen", { ago = status.ago(math.max(0, clock:get() - d.seen)) }):get())
	elseif d.online == false then
		-- Not heard from just now, with the team's view in step: it may still be up, so it is said as that and no more.
		table.insert(words, ui.t("settings.devices.team.unreached"):get())
	else
		-- Signed in, and nothing says whether it can be reached now.
		table.insert(words, ui.t("settings.devices.team.signed_in"):get())
	end
	if d.version then
		table.insert(words, `v{d.version}`)
	end
	local here = #living(d.id)
	if here > 0 then
		table.insert(words, ui.t("settings.devices.team.agents", { n = here }):get())
	end
	return table.concat(words, " · ")
end

local function name_too_long(): boolean
	return (utf8.len(trimmed(adding_name:get())) or NAME_MOST + 1) > NAME_MOST
end

local function open_add()
	ui.batch(function()
		adding_name:set("")
		adding_busy:set(false)
		adding_open:set(true)
	end)
end

local function add()
	if not M.shown() or adding_busy:peek() or name_too_long() then
		return
	end
	local turn = generation
	local name = trimmed(adding_name:peek())
	adding_busy:set(true)
	team.add_device(if name ~= "" then name else nil):after(function(device: any)
		if turn ~= generation then
			return
		end
		ui.batch(function()
			adding_busy:set(false)
			adding_open:set(false)
			if type(device) == "table" and type(device.command) == "string" and device.command ~= "" then
				added:set(device)
				command_clock:set(os.time())
				command_open:set(true)
			end
		end)
	end, function(err: any)
		if turn ~= generation then
			return
		end
		adding_busy:set(false)
		toast.show { title = ui.t("settings.devices.team.add_failed"):get(), body = why(err), tone = "danger" }
	end)
end

local function command(): string
	local a = added:get()
	return if a then a.command else ""
end

-- Whether the device whose line is open has traded it.
local function added_signed_in(): boolean
	local a = added:get()
	local d = if a then team.device(a.id) else nil
	return d ~= nil and d.enrolled
end

-- What became of the open line: traded, run out, or how long it still works.
local function command_words(): string
	local a = added:get()
	if not a then
		return ""
	elseif added_signed_in() then
		return ui.t("settings.devices.team.signed_in_now"):get()
	elseif not a.expires then
		return ui.t("settings.devices.team.once"):get()
	end
	local left = a.expires - command_clock:get()
	if left <= 0 then
		return ui.t("settings.devices.team.expired"):get()
	end
	return ui.t("settings.devices.team.expires", { n = math.ceil(left / 60) }):get()
end

local function ask_remove(id: string)
	ui.batch(function()
		removing:set(id)
		removing_busy:set(false)
		removing_open:set(true)
	end)
end

local function remove()
	local id = removing:peek()
	if not M.shown() or id == "" or removing_busy:peek() then
		return
	end
	local turn = generation
	removing_busy:set(true)
	team.remove_device(id):after(function()
		if turn ~= generation then
			return
		end
		ui.batch(function()
			removing_busy:set(false)
			removing_open:set(false)
		end)
	end, function(err: any)
		if turn ~= generation then
			return
		end
		ui.batch(function()
			removing_busy:set(false)
			removing_open:set(false)
		end)
		toast.show { title = ui.t("settings.devices.team.remove_failed"):get(), body = why(err), tone = "danger" }
	end)
end

local function device_row(_d: team.Device, _i: number, now: State<team.Device>): Node
	local id = now:peek().id
	return ds.Settings.Row {
		label = function(): string
			return name_of(now:get())
		end,
		description = function(): string
			return describe(now:get())
		end,
		icon = "remote-server",
		truncate = true,
		control = ds.Button {
			ui.t("settings.devices.remove") :: any,
			label = function(): string
				return ui.t("agents.devices.servers.remove_named", { name = name_of(now:get()) }):get()
			end,
			tone = "ghost",
			flush = "end",
			size = "sm",
			on_click = function()
				ask_remove(id)
			end,
		},
	}
end

-- The line the admin runs on the computer that becomes the team's, with a button that copies it.
local function command_line(): Node
	local copied = ui.use_state(false)
	return ui.row {
		id = "team-device-command",
		w_full = true,
		gap = "$space.2",
		items = "center",
		pl = "$space.3",
		pr = "$space.1",
		py = "$space.1",
		rounded = "$radius.lg",
		bg = "$wavex.secondary.bg",
		ds.Text { command, style = "mono", grow = 1, min_w = 0, wrap = true, selectable = true, literal = true },
		ds.IconButton {
			icon = function(): any
				return if copied:get() then "check" else "copy"
			end,
			label = ui.t("agents.devices.servers.copy"),
			size = "sm",
			tone = "quiet",
			on_click = function()
				ui.clipboard.write(command())
				copied:set(true)
				ui.after(1400, function()
					copied:set(false)
				end)
			end,
		},
	}
end

local function trust_warning(): Node
	return ds.Callout {
		tone = "warning",
		title = ui.t("settings.devices.team.trust_title") :: any,
		body = ui.t("settings.devices.team.trust_body") :: any,
	}
end

-- The team's devices, for an admin.
function M.Section(): Node
	return ui.show(
		M.shown,
		ds.Settings.Section {
			title = ui.t("settings.devices.team.title"),
			description = ui.t("settings.devices.team.description"),
			trail = ds.Button { ui.t("settings.devices.team.add") :: any, tone = "secondary", size = "sm", on_click = open_add },
			trust_warning(),
			ui.show(function(): boolean
				return #team.devices:get() == 0
			end, ds.Settings.Group {
				ds.Settings.Row {
					label = ui.t("settings.devices.team.empty_title"),
					description = ui.t("settings.devices.team.empty_body"),
					icon = "remote-server",
				},
			}),
			ds.Settings.Each(team.devices :: any, device_row, {
				key = function(d: team.Device): string
					return d.id
				end,
			}),
		}
	)
end

-- Adding a device, the line that signs it in, and sending one away.
function M.Dialogs(): Node
	team.watch_admin(reset)
	clock:set(os.time())
	ui.every(60000, function()
		clock:set(os.time())
		return true
	end)
	-- While a line is open, its minutes run down.
	ui.every(10000, function()
		if command_open:peek() then
			command_clock:set(os.time())
		end
		return true
	end)
	return ui.column {
		ds.Dialog {
			open = adding_open,
			title = ui.t("settings.devices.team.add_title"),
			body = ui.t("settings.devices.team.add_body"),
			size = "sm",
			confirm = {
				label = ui.t("settings.devices.team.get_command"),
				keep_open = true,
				busy = function(): boolean
					return adding_busy:get()
				end,
				disabled = name_too_long,
				on_click = add,
			},
			trust_warning(),
			ds.TextField {
				value = adding_name,
				label = ui.t("agents.devices.servers.name"),
				placeholder = function(): string
					return ui.t("agents.devices.servers.name_placeholder"):get()
				end,
				error = function(): string?
					return if name_too_long() then ui.t("agents.devices.servers.name_too_long"):get() else nil
				end,
				autofocus = true,
				on_commit = add,
				w_full = true,
			},
		},
		ds.Dialog {
			open = command_open,
			title = ui.t("settings.devices.team.command_title"),
			body = ui.t("settings.devices.team.command_body"),
			size = "md",
			cancel = false,
			confirm = { label = ui.t("agents.devices.servers.done") },
			trust_warning(),
			ui.component(command_line)({}),
			ds.Text { command_words, id = "team-device-command-state", style = "caption", tone = "secondary", wrap = true, literal = true },
			ds.Callout { tone = "info", title = ui.t("settings.devices.team.own_title") :: any, body = ui.t("settings.devices.team.own_body") :: any },
		},
		ds.Dialog {
			open = removing_open,
			title = (function(): string
				return ui.t("settings.devices.remove_title", { name = name_of(team.device(removing:get())) }):get()
			end) :: any,
			-- The agents at home on it are named before it goes: they stay, and can't work until they are given another device.
			body = function(): string
				local here = living(removing:get())
				if #here == 0 then
					return ui.t("settings.devices.team.remove_body"):get()
				end
				return ui.t("settings.devices.team.remove_body_agents", { n = #here, names = names(here) }):get()
			end,
			tone = "danger",
			size = "sm",
			confirm = {
				label = ui.t("settings.devices.remove_confirm"),
				keep_open = true,
				busy = function(): boolean
					return removing_busy:get()
				end,
				on_click = remove,
			},
		},
	}
end

return M
