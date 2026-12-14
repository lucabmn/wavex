-- The devices tab: each computer with the agents at home on it and the sandbox machines it keeps for them, and how readily it takes new agents, then the Cloud machines. Where an agent runs is read from the agent, so a machine sits under the computer that keeps it.

local ds = require("@ds")
local toast = require("@ds/toast")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local device_words = require("@app/screens/settings/devices")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local machine = require("@app/screens/agents/machine")
local private = require("@app/screens/agents/private_cloud")
local stage = require("@app/screens/agents/stage")

local M = {}

local WIDE = 760
-- How often the open tab asks the devices how they are doing.
local ASK_EVERY = 30000
local GB = 1024 * 1024 * 1024

-- What each device last said of itself, by id; `false` is one that couldn't be asked.
local stats = ui.state("agents_devices_stats", {} :: { [string]: any })
local clock = ui.state("agents_devices_clock", 0)

-- The person's servers as the account lists them, signed in or still expected; what was heard last stays while it can't be asked.
local servers = ui.state("agents_devices_servers", {} :: { roster.Server })
local adding_open = ui.state("agents_devices_adding_open", false)
local adding_name = ui.state("agents_devices_adding_name", "")
local adding_busy = ui.state("agents_devices_adding_busy", false)
-- The server just added and its code, shown once.
local added = ui.state("agents_devices_added", nil :: roster.AddedServer?)
local code_open = ui.state("agents_devices_code_open", false)
local code_clock = ui.state("agents_devices_code_clock", 0)
local removing = ui.state("agents_devices_removing", "")
local removing_name = ui.state("agents_devices_removing_name", "")
local removing_open = ui.state("agents_devices_removing_open", false)
local removing_busy = ui.state("agents_devices_removing_busy", false)

-- The most a server's name holds, as the engine counts it.
local NAME_MOST = 64
-- How often an open code asks whether its server has signed in.
local CODE_EVERY = 10000

local function trimmed(s: string): string
	return string.match(s, "^%s*(.-)%s*$") or ""
end

local function load_servers()
	roster.servers():after(function(list: any)
		if type(list) == "table" then
			servers:set(list)
		end
	end, function() end)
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
	if adding_busy:peek() or name_too_long() then
		return
	end
	local name = trimmed(adding_name:peek())
	adding_busy:set(true)
	roster.add_server(if name ~= "" then name else nil):after(function(server: any)
		ui.batch(function()
			adding_busy:set(false)
			adding_open:set(false)
			if type(server) == "table" and type(server.code) == "string" then
				added:set(server)
				code_clock:set(os.time())
				code_open:set(true)
			end
		end)
		load_servers()
	end, function(err: any)
		adding_busy:set(false)
		toast.show { title = ui.t("agents.devices.servers.add_failed"):get(), body = parts.why(err), tone = "danger" }
	end)
end

local function command(): string
	local a = added:get()
	return if a then `wavex login --code {a.code}` else ""
end

-- Whether the server whose code is open has traded it.
local function added_signed_in(): boolean
	local a = added:get()
	if a then
		for _, s in servers:get() do
			if s.deviceId == a.deviceId then
				return s.enrolled
			end
		end
	end
	return false
end

-- What became of the open code: traded, run out, or how long it still works.
local function code_words(): string
	local a = added:get()
	if not a then
		return ""
	elseif added_signed_in() then
		return ui.t("agents.devices.servers.signed_in"):get()
	end
	local left = a.expires - code_clock:get()
	if left <= 0 then
		return ui.t("agents.devices.servers.expired"):get()
	end
	return ui.t("agents.devices.servers.expires", { n = math.ceil(left / 60) }):get()
end

-- A server is gone from the list at once; the account says the same when asked again.
local function forget_server(id: string)
	local left: { roster.Server } = {}
	for _, s in servers:peek() do
		if s.deviceId ~= id then
			table.insert(left, s)
		end
	end
	servers:set(left)
	load_servers()
end

local function remove_failed(err: any)
	toast.show { title = ui.t("agents.devices.servers.remove_failed"):get(), body = parts.why(err), tone = "danger" }
end

-- One still expected holds nothing yet: it goes without asking.
local function remove_waiting(id: string)
	roster.remove_server(id):after(function()
		forget_server(id)
	end, remove_failed)
end

local function ask_remove(id: string, name: string)
	ui.batch(function()
		removing:set(id)
		removing_name:set(name)
		removing_busy:set(false)
		removing_open:set(true)
	end)
end

local function remove()
	local id = removing:peek()
	if id == "" or removing_busy:peek() then
		return
	end
	removing_busy:set(true)
	roster.remove_server(id):after(function()
		ui.batch(function()
			removing_busy:set(false)
			removing_open:set(false)
		end)
		-- Its card goes with it: the engine takes the device away in the same call, whether or not the server is still on.
		forget_server(id)
	end, function(err: any)
		ui.batch(function()
			removing_busy:set(false)
			removing_open:set(false)
		end)
		remove_failed(err)
	end)
end

local function heard(id: string, said: any)
	stats:set_key({ id }, said)
end

-- Asks every device that can answer: a computer or a machine that is on. A phone runs no engine.
local function ask_all()
	clock:set(os.time())
	for _, d in sessions.devices:peek() do
		local id = d.id
		if (d.here or d.online) and d.platform ~= "ios" and d.platform ~= "android" then
			roster.device_stats(id):after(function(said: any)
				heard(id, if type(said) == "table" then said else false)
			end, function()
				heard(id, false)
			end)
		end
	end
end

local function gb(bytes: number): string
	local n = bytes / GB
	return if n >= 10 then string.format("%.0f", n) else string.format("%.1f", n)
end

-- What a device said of itself, in a line; nothing until it has.
local function load_words(id: string): string
	local said = stats:get()[id]
	if type(said) ~= "table" then
		return ""
	end
	local words: { string } = {}
	if said.memoryFree and said.memoryTotal then
		table.insert(words, ui.t("agents.devices.memory", { free = gb(said.memoryFree), total = gb(said.memoryTotal) }):get())
	end
	if said.diskFree then
		table.insert(words, ui.t("agents.devices.disk", { free = gb(said.diskFree) }):get())
	end
	if said.cores then
		table.insert(words, ui.t("agents.devices.cores", { n = tostring(said.cores) }):get())
	end
	return table.concat(words, " · ")
end

local function computers(): { sessions.Device }
	return sessions.computers(sessions.devices:get(), true)
end

local function clouds(): { sessions.Device }
	local out: { sessions.Device } = {}
	for _, d in sessions.devices:get() do
		if d.cloud or d.platform == "cloud" then
			table.insert(out, d)
		end
	end
	return out
end

-- Who lives on `device`: the agents at home on a computer, or the ones a Cloud machine runs.
local function living(device: string, cloud: boolean): { roster.Agent }
	local out: { roster.Agent } = {}
	for _, a in model.live:get() do
		if (cloud and a.place == "cloud" and a.runDeviceId == device) or (not cloud and a.homeDeviceId == device) then
			table.insert(out, a)
		end
	end
	return out
end

local function place_of(a: roster.Agent): string
	return ui.t(`agents.place.{if a.place == "sandbox" or a.place == "cloud" then a.place else "host"}`):get()
end

local function agent_row(on_open: (agent: string) -> (), cloud: boolean)
	return function(_a: roster.Agent, _i: number, now: State<roster.Agent>): Node
		local id = now:peek().id
		return ui.column {
			w_full = true,
			gap = "$space.2",
			ds.AgentCard.AgentCard {
				class = "agent-resident",
				w_full = true,
				name = function(): string
					return now:get().name
				end,
				line = function(): string
					return place_of(now:get())
				end,
				hue = function(): string?
					return model.hue(now:get())
				end,
				emoji = function(): string?
					local icon = now:get().icon
					return if icon then icon.emoji else nil
				end,
				-- As its seat in the office says it: away with its device, asleep with its machine, and how many things wait for the person.
				status = function(): ds.StatusKind
					return stage.status(id)
				end,
				named = true,
				needs = function(): number
					return model.standing_of(id).needs
				end,
				on_click = function()
					on_open(id)
				end,
			},
			-- Its sandbox machine, where it has one: how it stands, and starting or stopping it.
			machine.Row { agent = id, id = `device-machine-{id}` },
			if not cloud then private.Row { agent = id, id = `device-cloud-{id}` } else nil,
		}
	end
end

local function card(cloud: boolean, on_open: (agent: string) -> ())
	return function(_d: sessions.Device, _i: number, now: State<sessions.Device>): Node
		local id = now:peek().id
		local here = ui.computed(function(): { roster.Agent }
			return living(id, cloud)
		end)
		local function load(): string
			return load_words(id)
		end
		-- How readily this computer takes a new agent nobody placed: the person's word, kept with the device.
		local placed = ui.state(`agents_device_placement_{id}`, now:peek().placement or "normal")
		ui.effect(function()
			placed:set(now:get().placement or "normal")
		end)
		local function place(to: string)
			sessions.set_device_placement(id, to):after(function() end, function(err: any)
				placed:set(now:peek().placement or "normal")
				toast.show { title = ui.t("agents.devices.placement_failed"):get(), body = parts.why(err), tone = "danger" }
			end)
		end
		return ds.Surface {
			kind = "raised",
			class = "agent-device",
			id = `agent-device-{id}`,
			w_full = true,
			px = "$space.4",
			py = "$space.3",
			ui.column {
				w_full = true,
				gap = "$space.3",
				ui.row {
					w_full = true,
					items = "center",
					gap = "$space.3",
					ui.div {
						color = "$text.secondary",
						shrink = 0,
						ds.Icon { name = if cloud then "cloud" else device_words.icon(now:peek().platform), size = 20 },
					},
					ui.column {
						grow = 1,
						min_w = 0,
						gap = "$space.1",
						ui.row {
							w_full = true,
							items = "center",
							gap = "$space.2",
							ds.Text {
								function(): string
									return now:get().name
								end,
								style = "body",
								truncate = true,
								literal = true,
							},
							if now:peek().here then ds.Badge { ui.t("settings.devices.this_device"), size = "sm" } else nil,
						},
						ds.Text {
							function(): string
								return device_words.describe(now:get(), clock:get())
							end,
							style = "caption",
							tone = "secondary",
							truncate = true,
							literal = true,
						},
						ui.show(function(): boolean
							return load() ~= ""
						end, ds.Text { load, style = "caption", tone = "tertiary", wrap = true, literal = true }),
					},
					if cloud
						then nil
						else ds.Select {
							value = placed,
							name = ui.t("agents.devices.placement", { device = now:peek().name }),
							size = "sm",
							w = 172,
							options = function(): { any }
								local options: { any } = {}
								for _, p in sessions.PLACEMENTS do
									table.insert(options, {
										value = p,
										label = ui.t(`agents.devices.placements.{p}`),
										description = ui.t(`agents.devices.placement_hints.{p}`),
									})
								end
								return options
							end,
							on_change = place,
						},
					-- A server the person added with a code is sent away from here; any other computer is removed in Settings.
					if not cloud and roster.is_server(id)
						then ds.Button {
							ui.t("common.remove") :: any,
							tone = "ghost",
							size = "sm",
							label = function(): string
								return ui.t("agents.devices.servers.remove_named", { name = now:get().name }):get()
							end,
							on_click = function()
								ask_remove(id, now:peek().name)
							end,
						}
						else nil,
				},
				ui.show(
					function(): boolean
						return #here:get() > 0
					end,
					ui.each(here :: any, agent_row(on_open, cloud), {
						key = function(a: roster.Agent): string
							return a.id
						end,
						w_full = true,
						gap = "$space.2",
					}),
					ds.Text { ui.t("agents.devices.nobody"), style = "caption", tone = "tertiary", wrap = true }
				),
			},
		}
	end
end

-- The servers with no card yet: one still expected, or one that signed in and hasn't been seen since.
local function waiting(): { roster.Server }
	local seen: { [string]: boolean } = {}
	for _, d in sessions.devices:get() do
		seen[d.id] = true
	end
	local out: { roster.Server } = {}
	for _, s in servers:get() do
		if not s.enrolled or not seen[s.deviceId] then
			table.insert(out, s)
		end
	end
	return out
end

local function waiting_row(_s: roster.Server, _i: number, now: State<roster.Server>): Node
	local id = now:peek().deviceId
	local function name(): string
		return now:get().name or ui.t("agents.devices.servers.unnamed"):get()
	end
	return ds.Surface {
		kind = "raised",
		class = "agent-server",
		id = `agent-server-{id}`,
		w_full = true,
		px = "$space.4",
		py = "$space.3",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			ui.div {
				color = "$text.secondary",
				shrink = 0,
				ds.Icon { name = "remote-server", size = 20 },
			},
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$space.1",
				ds.Text { name, style = "body", truncate = true, literal = true },
				ds.Text {
					function(): string
						if now:get().enrolled then
							return ui.t("agents.devices.servers.unseen"):get()
						end
						return ui.t("agents.devices.servers.waiting"):get()
					end,
					style = "caption",
					tone = "secondary",
					truncate = true,
					literal = true,
				},
			},
			ds.Button {
				ui.t("common.remove") :: any,
				tone = "ghost",
				size = "sm",
				label = function(): string
					return ui.t("agents.devices.servers.remove_named", { name = name() }):get()
				end,
				on_click = function()
					remove_waiting(id)
				end,
			},
		},
	}
end

-- The line the person runs on the server, with a button that copies it.
local function command_line(): Node
	local copied = ui.use_state(false)
	return ui.row {
		id = "server-command",
		w_full = true,
		gap = "$space.2",
		items = "center",
		pl = "$space.3",
		pr = "$space.1",
		py = "$space.1",
		rounded = "$radius.lg",
		bg = "$wavex.secondary.bg",
		ds.Text { command, style = "mono", grow = 1, min_w = 0, selectable = true, literal = true },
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

-- Adding a server, its code once it is added, and sending one that signed in away.
local function dialogs(): Node
	return ui.column {
		ds.Dialog {
			open = adding_open,
			title = ui.t("agents.devices.servers.add_title"),
			body = ui.t("agents.devices.servers.add_body"),
			size = "sm",
			confirm = {
				label = ui.t("agents.devices.servers.get_code"),
				keep_open = true,
				busy = function(): boolean
					return adding_busy:get()
				end,
				disabled = name_too_long,
				on_click = add,
			},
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
			open = code_open,
			title = ui.t("agents.devices.servers.code_title"),
			body = ui.t("agents.devices.servers.code_body"),
			size = "sm",
			cancel = false,
			confirm = { label = ui.t("agents.devices.servers.done") },
			ui.row {
				w_full = true,
				justify = "center",
				py = "$space.2",
				ui.text {
					function(): string
						local a = added:get()
						return if a then a.code else ""
					end,
					id = "server-code",
					font = "$font.mono",
					text_size = "$font.size.xxl",
					line_height = "$font.line.xxl",
					weight = "$font.weight.semibold",
					color = "$text.primary",
					selectable = true,
					literal = true,
				},
			},
			ui.component(command_line)({}),
			ds.Text { code_words, id = "server-code-state", style = "caption", tone = "secondary", wrap = true, literal = true },
		},
		ds.Dialog {
			open = removing_open,
			title = (function(): string
				return ui.t("agents.devices.servers.remove_title", { name = removing_name:get() }):get()
			end) :: any,
			-- Agents at home on it are named before it goes: they stay, and can't work until they have another computer.
			body = function(): string
				local names: { string } = {}
				for _, a in living(removing:get(), false) do
					table.insert(names, a.name)
				end
				if #names == 0 then
					return ui.t("agents.devices.servers.remove_body"):get()
				end
				return ui.t("agents.devices.servers.remove_body_agents", { n = #names, names = table.concat(names, ", ") }):get()
			end,
			tone = "danger",
			size = "sm",
			confirm = {
				label = ui.t("agents.devices.servers.remove_confirm"),
				keep_open = true,
				busy = function(): boolean
					return removing_busy:get()
				end,
				on_click = remove,
			},
		},
	}
end

function M.Devices(props: { on_open: (agent: string) -> () }): Node
	local computer_list = ui.computed(computers)
	local cloud_list = ui.computed(clouds)
	-- A removed home leaves no computer card to carry the machine row.
	local without_home = ui.computed(function(): { roster.Agent }
		local known: { [string]: boolean } = {}
		for _, d in computer_list:get() do
			known[d.id] = true
		end
		local list: { roster.Agent } = {}
		for _, a in model.live:get() do
			if a.place == "cloud" and not known[a.homeDeviceId] then
				table.insert(list, a)
			end
		end
		return list
	end)
	local waiting_list = ui.computed(waiting)
	local function ask()
		ask_all()
		load_servers()
	end
	ui.on_mount(ask)
	ui.every(ASK_EVERY, function()
		ask()
		return true
	end)
	-- An open code counts down, and is asked after until its server signed in or it ran out.
	ui.every(CODE_EVERY, function()
		local a = added:peek()
		if code_open:peek() and a then
			local was = code_clock:peek()
			code_clock:set(os.time())
			if was < a.expires and not added_signed_in() then
				load_servers()
			end
		end
		return true
	end)
	local function key(d: sessions.Device): string
		return d.id
	end
	return ui.column {
		w_full = true,
		h_full = true,
		ui.scroll {
			id = "agents-devices",
			w_full = true,
			grow = 1,
			min_h = 0,
			ui.column {
				w_full = true,
				max_w = WIDE,
				gap = "$space.3",
				pb = "$space.6",
				ui.row {
					w_full = true,
					items = "center",
					gap = "$space.2",
					ds.Text { ui.t("agents.devices.computers"), style = "label", tone = "secondary", grow = 1 },
					ds.Button {
						ui.t("agents.devices.servers.add") :: any,
						tone = "ghost",
						size = "sm",
						on_click = open_add,
					},
					ds.Button {
						ui.t("agents.devices.manage") :: any,
						tone = "ghost",
						size = "sm",
						on_click = function()
							route.settings("devices")
						end,
					},
				},
				ui.each(computer_list :: any, card(false, props.on_open), { key = key, w_full = true, gap = "$space.2" }),
				ui.show(
					function(): boolean
						return #waiting_list:get() > 0
					end,
					ui.each(waiting_list :: any, waiting_row, {
						key = function(s: roster.Server): string
							return s.deviceId
						end,
						id = "agent-servers",
						w_full = true,
						gap = "$space.2",
					})
				),
				ui.show(
					function(): boolean
						return #cloud_list:get() > 0 or #without_home:get() > 0
					end,
					ui.column {
						w_full = true,
						gap = "$space.3",
						pt = "$space.2",
						ds.Text { ui.t("agents.devices.cloud"), style = "label", tone = "secondary" },
						ui.each(without_home :: any, agent_row(props.on_open, false), {
							key = function(a: roster.Agent): string
								return a.id
							end,
							w_full = true,
							gap = "$space.2",
						}),
						ui.each(cloud_list :: any, card(true, props.on_open), { key = key, w_full = true, gap = "$space.2" }),
					}
				),
			},
		},
		dialogs(),
	}
end

return M
