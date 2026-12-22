-- Settings → Providers → Usage hubs: the CLIProxyAPI hubs whose accounts' plan limits the Usage page shows, on the device the page manages. Each with what it said last (its accounts, when it was read, or why it couldn't be); added and changed in a dialog that reads the hub before it keeps it, and removed after asking.
-- The management key is never shown: a hub that has one says "set", and an empty key when changing it keeps it.
-- A hub can run Claude Code and Codex chats too ("Use for chats"). The client key those chats use is read from the hub unless one is given under Advanced; it is never shown either.

local ds = require("@ds")
local locale = require("@ds/locale")
local toast = require("@ds/toast")
local usage_hubs = require("@account/usage_hubs")

local M = {}

local form_open = ui.state("settings_hubs_form_open", false)
-- The hub being changed; "" while adding one.
local form_id = ui.state("settings_hubs_form_id", "")
local form_name = ui.state("settings_hubs_form_name", "")
local form_url = ui.state("settings_hubs_form_url", "")
local form_key = ui.state("settings_hubs_form_key", "")
local form_chats = ui.state("settings_hubs_form_chats", false)
local form_client_key = ui.state("settings_hubs_form_client_key", "")
local form_advanced = ui.state("settings_hubs_form_advanced", false)
local form_busy = ui.state("settings_hubs_form_busy", false)
local form_error = ui.state("settings_hubs_form_error", "")

local remove_open = ui.state("settings_hubs_remove_open", false)
local remove_id = ui.state("settings_hubs_remove_id", "")

local clock = ui.state("settings_hubs_clock", os.time())

local function trim(s: string): string
	return (string.gsub(s, "^%s*(.-)%s*$", "%1"))
end

local function name_of(h: usage_hubs.Hub?): string
	if not h then
		return ""
	end
	return if h.name ~= "" then h.name else h.url
end

function M.open_add()
	ui.batch(function()
		form_id:set("")
		form_name:set("")
		form_url:set("")
		form_key:set("")
		form_chats:set(false)
		form_client_key:set("")
		form_advanced:set(false)
		form_error:set("")
		form_busy:set(false)
		form_open:set(true)
	end)
end

function M.open_edit(h: usage_hubs.Hub)
	ui.batch(function()
		form_id:set(h.id)
		form_name:set(h.name)
		form_url:set(h.url)
		form_key:set("")
		form_chats:set(h.use_for_chats)
		form_client_key:set("")
		form_advanced:set(false)
		form_error:set("")
		form_busy:set(false)
		form_open:set(true)
	end)
end

export type Props = {
	-- The device whose hubs these are: "" this one, "cloud", or a device's id.
	device: () -> string,
	device_name: () -> string,
}

local function find(device: string, id: string): usage_hubs.Hub?
	for _, h in usage_hubs.hubs(device) do
		if h.id == id then
			return h
		end
	end
	return nil
end

local function submit(props: Props)
	if form_busy:peek() then
		return
	end
	local id, name, url, key = form_id:peek(), trim(form_name:peek()), trim(form_url:peek()), trim(form_key:peek())
	if url == "" then
		form_error:set(ui.t("settings.providers.hubs.error_url"):get())
		return
	elseif id == "" and key == "" then
		form_error:set(ui.t("settings.providers.hubs.error_key"):get())
		return
	end
	form_error:set("")
	form_busy:set(true)
	local device = props.device()
	local client_key = trim(form_client_key:peek())
	local chats: usage_hubs.Chats = { on = form_chats:peek(), client_key = if client_key ~= "" then client_key else nil }
	local asked = if id == "" then usage_hubs.add(device, name, url, key, chats) else usage_hubs.update(device, id, name, url, key, chats)
	asked:after(function(h: usage_hubs.Hub?)
		form_busy:set(false)
		form_open:set(false)
		local shown = if h then name_of(h) elseif name ~= "" then name else url
		toast.show {
			title = ui.t(if id == "" then "settings.providers.hubs.added" else "settings.providers.hubs.saved", { name = shown }):get(),
			tone = "success",
		}
	end, function(reason: string)
		form_busy:set(false)
		form_error:set(usage_hubs.words(reason, url))
	end)
end

-- "Use for chats", one line on what that means, and, while it is on, the client key folded under Advanced.
local function chats_fields(): Node
	return ui.column {
		id = "settings-hubs-form-chats",
		w_full = true,
		gap = "$space.2",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$wavex.space.hair",
				ds.Text { ui.t("settings.providers.hubs.chats"), style = "body" },
				ds.Text { ui.t("settings.providers.hubs.chats_hint"), style = "caption", tone = "tertiary", wrap = true },
			},
			ds.Switch { value = form_chats, label = ui.t("settings.providers.hubs.chats") },
		},
		ui.show(function(): boolean
			return form_chats:get()
		end, function(): Node
			return ui.column {
				w_full = true,
				gap = "$space.2",
				items = "start",
				ds.Button {
					id = "settings-hubs-form-advanced",
					function(): string
						return ui.t(if form_advanced:get() then "settings.providers.hubs.advanced_hide" else "settings.providers.hubs.advanced"):get()
					end,
					size = "sm",
					tone = "ghost",
					on_click = function()
						form_advanced:set(not form_advanced:peek())
					end,
				},
				ui.show(function(): boolean
					return form_advanced:get()
				end, function(): Node
					return ds.TextField {
						value = form_client_key,
						label = ui.t("settings.providers.hubs.client_key"),
						hint = ui.t("settings.providers.hubs.client_key_hint"),
						password = true,
						w_full = true,
					}
				end),
			}
		end),
	}
end

local function form_dialog(props: Props): Node
	return ds.Dialog {
		open = form_open,
		size = "md",
		hold = function(): boolean
			return form_busy:get()
		end,
		title = function(): string
			local id = form_id:get()
			if id == "" then
				return ui.t("settings.providers.hubs.add_title"):get()
			end
			return ui.t("settings.providers.hubs.edit_title", { name = name_of(find(props.device(), id)) }):get()
		end,
		body = function(): string
			return ui.t("settings.providers.hubs.form_body", { device = props.device_name() }):get()
		end,
		confirm = {
			label = function(): string
				if form_busy:get() then
					return ui.t("settings.providers.hubs.checking"):get()
				end
				return ui.t(if form_id:get() == "" then "settings.providers.hubs.connect" else "settings.providers.hubs.save"):get()
			end,
			keep_open = true,
			busy = function(): boolean
				return form_busy:get()
			end,
			disabled = function(): boolean
				return trim(form_url:get()) == "" or (form_id:get() == "" and trim(form_key:get()) == "")
			end,
			on_click = function()
				submit(props)
			end,
		},
		ds.TextField {
			value = form_name,
			label = ui.t("settings.providers.hubs.name"),
			placeholder = ui.t("settings.providers.hubs.name_placeholder"),
			w_full = true,
		},
		ds.TextField {
			value = form_url,
			label = ui.t("settings.providers.hubs.url"),
			placeholder = "http://127.0.0.1:8317",
			inputmode = "url",
			w_full = true,
		},
		ds.TextField {
			value = form_key,
			label = ui.t("settings.providers.hubs.key"),
			hint = function(): string
				return ui.t(if form_id:get() == "" then "settings.providers.hubs.key_hint" else "settings.providers.hubs.key_kept"):get()
			end,
			placeholder = function(): string
				return if form_id:get() == "" then "" else ui.t("settings.providers.hubs.key_set"):get()
			end,
			password = true,
			w_full = true,
		},
		chats_fields(),
		ui.show(function(): boolean
			return form_error:get() ~= ""
		end, function(): Node
			return ui.text {
				id = "settings-hubs-form-error",
				function(): string
					return form_error:get()
				end,
				literal = true,
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				color = "$wavex.tone.danger.ink",
				wrap = true,
			}
		end),
	}
end

local function remove_dialog(props: Props): Node
	local function name(): string
		return name_of(find(props.device(), remove_id:get()))
	end
	return ds.Dialog {
		open = remove_open,
		tone = "danger",
		title = function(): string
			return ui.t("settings.providers.hubs.remove_title", { name = name() }):get()
		end,
		body = ui.t("settings.providers.hubs.remove_body"),
		confirm = {
			label = ui.t("settings.providers.hubs.remove"),
			on_click = function()
				local id, shown = remove_id:peek(), name()
				usage_hubs.remove(props.device(), id):after(function() end, function(reason: string)
					toast.show {
						title = ui.t("settings.providers.hubs.couldnt_remove", { name = shown }):get(),
						body = usage_hubs.words(reason),
						tone = "danger",
					}
				end)
			end,
		},
	}
end

-- What a hub's row says under its name: its address, how many accounts it had when it was read, and whether chats run through it.
local function description(h: usage_hubs.Hub): string
	local chats = ui.t(if h.use_for_chats then "settings.providers.hubs.chats_on" else "settings.providers.hubs.chats_off"):get()
	if h.state == "checking" and not h.fetched then
		return `{h.url} · {ui.t("settings.providers.hubs.reading"):get()}`
	elseif h.state == "failed" and not h.fetched then
		-- Never read: how many accounts it has isn't known.
		return `{h.url} · {chats}`
	end
	local n = ui.t("usage.limits.accounts", { n = #h.accounts }):get()
	if h.fetched then
		local ago = locale.ago(clock:get() - (h.fetched :: number))
		return `{h.url} · {ui.t("settings.providers.hubs.read", { accounts = n, ago = ago }):get()} · {chats}`
	end
	return `{h.url} · {n} · {chats}`
end

local function hub_row(now: State<usage_hubs.Hub>): Node
	local first = now:peek()
	return ds.Settings.Row {
		lead = ds.ProviderCard.disc(ds.Icon { name = "remote-server", size = 16 }),
		label = function(): string
			return name_of(now:get())
		end,
		truncate = true,
		badge = ui.show(function(): boolean
			return now:get().state == "failed"
		end, function(): Node
			return ds.Badge { ui.t("settings.providers.hubs.cant_read") :: any, tone = "warning" }
		end),
		description = function(): string
			return description(now:get())
		end,
		detail = function(): string?
			local h = now:get()
			return if h.state == "failed" then usage_hubs.words(h.error, h.url) else nil
		end,
		control = ui.row {
			gap = "$space.1",
			items = "center",
			ds.IconButton {
				icon = "pen",
				label = ui.t("settings.providers.hubs.edit", { name = name_of(first) }),
				size = "sm",
				tone = "quiet",
				on_click = function()
					M.open_edit(now:peek())
				end,
			},
			ds.IconButton {
				icon = "trash-bin-minimalistic",
				label = ui.t("settings.providers.hubs.remove_named", { name = name_of(first) }),
				size = "sm",
				tone = "quiet",
				on_click = function()
					remove_id:set(now:peek().id)
					remove_open:set(true)
				end,
			},
		},
	}
end

function M.Section(props: Props): Node
	ui.effect(function()
		usage_hubs.list(props.device())
	end)
	local tick = ui.every(30000, function()
		clock:set(os.time())
	end)
	ui.on_cleanup(function()
		if type(tick) == "function" then
			tick()
		end
	end)
	clock:set(os.time())
	local hubs = ui.computed(function(): { usage_hubs.Hub }
		return usage_hubs.hubs(props.device())
	end)
	local section = ds.Settings.Section {
		title = ui.t("settings.providers.hubs.title"),
		description = ui.t("settings.providers.hubs.description"),
		ds.Settings.Group {
			ui.column {
				w_full = true,
				ui.each(hubs, function(h: usage_hubs.Hub, _i: number, now: State<usage_hubs.Hub>): Node
					return ui.column {
						w_full = true,
						ui.show(function(): boolean
							local top = hubs:get()[1]
							return top ~= nil and top.id ~= h.id
						end, ds.Settings.Rule),
						hub_row(now),
					}
				end, {
					-- The name is in the buttons' labels: a new name, a new row.
					key = function(h: usage_hubs.Hub): string
						return `{props.device()}|{h.id}|{h.name}`
					end,
				}),
				ui.show(function(): boolean
					return #hubs:get() > 0
				end, ds.Settings.Rule),
				ds.Settings.Row {
					label = ui.t("settings.providers.hubs.add"),
					description = ui.t("settings.providers.hubs.add_description"),
					lead = ds.ProviderCard.disc(ds.Icon { name = "plus", size = 16 }),
					on_click = M.open_add,
				},
			},
		},
	}
	-- The dialogs stand beside the section, not in it: closed, they are no part of what it shows.
	return ui.column {
		w_full = true,
		ui.column { id = "settings-usage-hubs", w_full = true, section },
		form_dialog(props),
		remove_dialog(props),
	}
end

return M
