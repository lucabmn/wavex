-- Personal server enrollment. Only fixed commands can go to the clipboard.
local ds = require("@ds")
local toast = require("@ds/toast")
local auth = require("@account/auth")
local roster = require("@account/roster")

local M = {}

local LINUX = "curl -fsS https://wavex.codes/install.sh | sh -s -- --pair"
local WINDOWS = "& ([scriptblock]::Create((Invoke-RestMethod https://wavex.codes/pair.ps1)))"
local EXISTING = "wavex pair"

local function command_line(id: string, command: string, label: string): Node
	local copied = ui.use_state(false)
	return ui.row {
		id = id,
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
			label = ui.t(label),
			size = "sm",
			tone = "quiet",
			on_click = function()
				ui.clipboard.write(command)
				copied:set(true)
				ui.after(1400, function()
					copied:set(false)
				end)
			end,
		},
	}
end

-- The long form, every command at once: kept for the Agents page until it takes the short one (WUENSCHE.md).
local function big_code(code: () -> string): Node
	return ui.row {
		w_full = true,
		justify = "center",
		py = "$space.2",
		ui.text {
			code,
			id = "server-code",
			font = "$font.mono",
			text_size = "$font.size.xxl",
			line_height = "$font.line.xxl",
			weight = "$font.weight.semibold",
			color = "$text.primary",
			literal = true,
		},
	}
end

local function full(open: State<boolean>, code: () -> string, words: () -> string): Node
	return ds.Dialog {
		open = open,
		title = ui.t("agents.devices.servers.code_title"),
		body = ui.t("settings.devices.pair_trust"),
		size = "lg",
		cancel = false,
		confirm = { label = ui.t("agents.devices.servers.done") },
		ds.Text { ui.t("settings.devices.pair_linux"), style = "caption", wrap = true },
		command_line("server-install", LINUX, "settings.devices.copy_install"),
		ds.Text { ui.t("settings.devices.pair_windows"), style = "caption", wrap = true },
		command_line("server-windows", WINDOWS, "settings.devices.copy_windows"),
		ds.Text { ui.t("settings.devices.pair_existing"), style = "caption", wrap = true },
		command_line("server-command", EXISTING, "agents.devices.servers.copy"),
		big_code(code),
		ds.Text { words, id = "server-code-state", style = "caption", tone = "secondary", wrap = true, literal = true },
	}
end

-- The short form: the code first, then the one command for the computer at hand, and one line on how long the code
-- works and where to use it. Only "Already installed" says more, since the engine must be stopped first or pairing fails.
local function short(open: State<boolean>, code: () -> string, words: () -> string): Node
	local where = ui.use_state("linux")
	ui.effect(function()
		if open:get() then
			where:set("linux")
		end
	end)
	local function on(v: string): () -> boolean
		return function(): boolean
			return where:get() == v
		end
	end
	return ds.Dialog {
		open = open,
		title = ui.t("agents.devices.servers.code_title"),
		cancel = false,
		confirm = { label = ui.t("agents.devices.servers.done") },
		big_code(code),
		ui.text {
			words,
			id = "server-code-state",
			w_full = true,
			align = "center",
			text_size = "$font.size.sm",
			line_height = "$font.line.sm",
			color = "$text.secondary",
			wrap = true,
			literal = true,
		},
		ds.Segmented {
			value = where,
			label = ui.t("settings.devices.pair_where"),
			fill = true,
			options = {
				{ value = "linux", label = ui.t("settings.devices.pair_linux_short") },
				{ value = "windows", label = ui.t("settings.devices.pair_windows_short") },
				{ value = "existing", label = ui.t("settings.devices.pair_existing_short") },
			},
		},
		ui.show(on("linux"), command_line("server-install", LINUX, "settings.devices.copy_install")),
		ui.show(on("windows"), command_line("server-windows", WINDOWS, "settings.devices.copy_windows")),
		ui.show(on("existing"), ui.column {
			w_full = true,
			gap = "$space.2",
			command_line("server-command", EXISTING, "agents.devices.servers.copy"),
			ds.Text { ui.t("settings.devices.pair_stop_first"), style = "caption", tone = "secondary", wrap = true },
		}),
	}
end

function M.Dialog(open: State<boolean>, code: () -> string, words: () -> string, compact: boolean?): Node
	return if compact then short(open, code, words) else full(open, code, words)
end

local function owner(): string?
	local a = auth.account:get()
	if a.state == "signed_in" and a.user then
		return `{a.env}/{a.user.id}/{a.organization_id or ""}`
	end
	return nil
end

function M.Section(): Node
	local open = ui.use_state(false)
	local busy = ui.use_state(false)
	local added = ui.use_state(nil :: roster.AddedServer?)
	local clock = ui.use_state(os.time())
	local enrolled = ui.use_state(false)
	local generation = 0
	local function reset()
		generation += 1
		open:set(false)
		added:set(nil)
		busy:set(false)
		enrolled:set(false)
	end
	ui.on_cleanup(reset)
	local active = owner()
	ui.effect(function()
		local current = owner()
		if current ~= active then
			active = current
			reset()
		end
	end)
	ui.effect(function()
		if not open:get() then
			added:set(nil)
		end
	end)
	local function add()
		if busy:peek() or not owner() then
			return
		end
		local run = generation
		busy:set(true)
		roster.add_server(nil):after(function(server: any)
			if generation ~= run then
				return
			end
			busy:set(false)
			if type(server) ~= "table" or type(server.code) ~= "string" or type(server.expires) ~= "number"
				or type(server.deviceId) ~= "string" or not roster.is_server(server.deviceId) then
				toast.show { title = ui.t("agents.devices.servers.add_failed"):get(), tone = "danger" }
				return
			end
			enrolled:set(false)
			clock:set(os.time())
			added:set(server)
			open:set(true)
		end, function(err: any)
			if generation == run then
				busy:set(false)
				toast.show {
					title = ui.t("agents.devices.servers.add_failed"):get(),
					body = if type(err) == "table" then err.message else ui.t("settings.devices.try_later"):get(),
					tone = "danger",
				}
			end
		end)
	end
	ui.every(5000, function()
		local a = added:peek()
		if a and open:peek() and not enrolled:peek() then
			clock:set(os.time())
			if a.expires > clock:peek() then
				roster.servers():after(function(list: any)
					for _, server in list or {} do
						local current = added:peek()
						if server.deviceId == a.deviceId and server.enrolled and current and current.deviceId == a.deviceId then
							enrolled:set(true)
						end
					end
				end, function() end)
			end
		end
		return true
	end)
	local function code(): string
		local a = added:get()
		return if a and a.expires > clock:get() and not enrolled:get() then a.code else ""
	end
	local function words(): string
		local a = added:get()
		if not a then
			return ""
		elseif enrolled:get() then
			return ui.t("agents.devices.servers.signed_in"):get()
		elseif a.expires <= clock:get() then
			return ui.t("agents.devices.servers.expired"):get()
		end
		return ui.t("settings.devices.pair_expires", { n = math.ceil((a.expires - clock:get()) / 60) }):get()
	end
	return ui.show(function(): boolean
		return owner() ~= nil
	end, ds.Settings.Group {
		ds.Settings.Row {
			label = ui.t("settings.devices.pair"),
			description = ui.t("settings.devices.pair_hint"),
			icon = "remote-server",
			control = ds.Button {
				ui.t("agents.devices.servers.get_code"),
				tone = "secondary",
				size = "sm",
				busy = function(): boolean
					return busy:get()
				end,
				on_click = add,
			},
		},
		M.Dialog(open, code, words, true),
	})
end

return M
