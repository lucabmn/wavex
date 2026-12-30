-- Settings → Providers → CLIProxyAPI hubs: the CLIProxyAPI hubs on the device the page manages, whose accounts' plan limits the Usage page shows and which can run Claude Code and Codex chats. Each row says at a glance what the hub does now: runs chats (and for which agents), only shows limits (with the switch for chats right there), or why chats don't run through it, with what to do about it.
-- Connecting asks for the address and the management key, reads the hub before keeping it, and turns chats on unless told not to. A hub can run on another of the person's devices: its address is then that device's, and Wavex goes there for it.
-- A hub here can be set up on the person's other devices in a click, and a device without one is offered the hub another device has.
-- The management key is never shown: a hub that has one says "set", and an empty key when changing it keeps it. The client key chats use is read from the hub unless one is given under Advanced; it is never shown either.

local ds = require("@ds")
local locale = require("@ds/locale")
local toast = require("@ds/toast")
local field = require("@ds/field")
local git = require("@ds/git")
local Menu = require("@ds/menu")
local usage_hubs = require("@account/usage_hubs")
local sessions = require("@account/sessions")

local M = {}

local form_open = ui.state("settings_hubs_form_open", false)
-- The hub being changed; "" while adding one.
local form_id = ui.state("settings_hubs_form_id", "")
local form_name = ui.state("settings_hubs_form_name", "")
local form_url = ui.state("settings_hubs_form_url", "")
local form_key = ui.state("settings_hubs_form_key", "")
local form_chats = ui.state("settings_hubs_form_chats", true)
local form_client_key = ui.state("settings_hubs_form_client_key", "")
local form_advanced = ui.state("settings_hubs_form_advanced", false)
-- The device the hub runs on, while adding one: "" the device the page manages.
local form_via = ui.state("settings_hubs_form_via", "")
local form_busy = ui.state("settings_hubs_form_busy", false)
local form_error = ui.state("settings_hubs_form_error", "")

local remove_open = ui.state("settings_hubs_remove_open", false)
local remove_id = ui.state("settings_hubs_remove_id", "")

-- Hubs whose chats are being switched, and whose list of other devices is open, by id; hubs being set up elsewhere, by `{hub}|{device}`.
local switching = ui.state("settings_hubs_switching", {} :: { [string]: boolean })
local share_open = ui.state("settings_hubs_share_open", {} :: { [string]: boolean })
local sharing = ui.state("settings_hubs_sharing", {} :: { [string]: boolean })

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

local function mark(state: State<{ [string]: boolean }>, key: string, on: boolean)
	local now = table.clone(state:peek())
	now[key] = if on then true else nil
	state:set(now)
end

function M.open_add()
	ui.batch(function()
		form_id:set("")
		form_name:set("")
		form_url:set("")
		form_key:set("")
		form_chats:set(true)
		form_client_key:set("")
		form_advanced:set(false)
		form_via:set("")
		form_error:set("")
		form_busy:set(false)
		form_open:set(true)
	end)
end

-- `advanced`: open with the client key in view, for a hub whose chats need one.
function M.open_edit(h: usage_hubs.Hub, advanced: boolean?)
	ui.batch(function()
		form_id:set(h.id)
		form_name:set(h.name)
		form_url:set(h.url)
		form_key:set("")
		form_chats:set(h.use_for_chats or advanced == true)
		form_client_key:set("")
		form_advanced:set(advanced == true)
		form_via:set("")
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

-- Devices --------------------------------------------------------------------

-- The managed device by its id: nil for the cloud, or while this one's id isn't known.
local function managed_id(props: Props): string?
	local d = props.device()
	if d == "" then
		return sessions.here:get()
	end
	return if d == "cloud" then nil else d
end

-- Where a device's hubs are kept (account/usage_hubs): "" for this one.
local function key_of(d: sessions.Device): string
	return if d.here then "" else d.id
end

-- Whether a device's Wavex sets up a hub another device shares with it (`usage-hubs-share-v1`). This one's always does.
local function takes_hubs(d: sessions.Device): boolean
	return d.here or (d :: any).hubs_share == true
end

-- The person's own computers besides the managed one: no phones, cloud machines, Boxes or team devices.
local function others(props: Props): { sessions.Device }
	if props.device() == "cloud" then
		return {}
	end
	local managed = managed_id(props)
	local out: { sessions.Device } = {}
	for _, d in sessions.computers(sessions.devices:get(), true) do
		if d.id ~= managed and not (props.device() == "" and d.here) then
			table.insert(out, d)
		end
	end
	return out
end

local function device_name(id: string?): string?
	if not id then
		return nil
	end
	for _, d in sessions.devices:get() do
		if d.id == id then
			return d.name
		end
	end
	return ui.t("settings.providers.hubs.another_device"):get()
end

-- The agents a hub runs chats for, by name: "Claude Code and Codex".
local function agent_names(h: usage_hubs.Hub): string?
	if #h.chat_harnesses == 0 then
		return nil
	end
	local known: { [string]: string } = {}
	pcall(function()
		for _, a in require("@account/agents").now:get().list do
			known[a.id] = a.name
		end
	end)
	local fallback: { [string]: string } = { ["claude-code"] = "Claude Code", codex = "Codex" }
	local names: { string } = {}
	for _, id in h.chat_harnesses do
		table.insert(names, known[id] or fallback[id] or id)
	end
	if #names == 1 then
		return names[1]
	end
	local last = table.remove(names) :: string
	return ui.t("settings.providers.hubs.and", { first = table.concat(names, ", "), last = last }):get()
end

-- Connecting and changing ------------------------------------------------------

local function key_error(): string?
	return if usage_hubs.is_hash(form_key:get()) then ui.t("settings.providers.hubs.key_is_hash"):get() else nil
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
	elseif usage_hubs.is_hash(key) then
		return
	end
	form_error:set("")
	form_busy:set(true)
	local device = props.device()
	local client_key = trim(form_client_key:peek())
	local chats: usage_hubs.Chats = { on = form_chats:peek(), client_key = if client_key ~= "" then client_key else nil }
	local via = if id == "" and form_via:peek() ~= "" then form_via:peek() else nil
	local asked = if id == "" then usage_hubs.add(device, name, url, key, chats, via) else usage_hubs.update(device, id, name, url, key, chats)
	asked:after(function(h: usage_hubs.Hub?)
		form_busy:set(false)
		form_open:set(false)
		local shown = if h then name_of(h) elseif name ~= "" then name else url
		local agents = if h then agent_names(h) else nil
		toast.show {
			title = ui.t(if id == "" then "settings.providers.hubs.added" else "settings.providers.hubs.saved", { name = shown }):get(),
			-- That the next chats go through it, when they do.
			body = if h and h.use_for_chats and not h.chat_error and agents
				then ui.t("settings.providers.hubs.next_chats", { agents = agents }):get()
				else nil,
			tone = "success",
		}
	end, function(reason: string)
		form_busy:set(false)
		form_error:set(usage_hubs.words(reason, url, if via then device_name(via) else nil))
	end)
end

-- Where the hub runs: the managed device, or another of the person's computers that Wavex goes through. Only while adding, and only when there is another. Through another, the address is the one that device reaches: said under the choice, the one trap here.
local function via_field(props: Props): Node
	return ui.show(function(): boolean
		return form_id:get() == "" and #others(props) > 0
	end, function(): Node
		return ui.column {
			w_full = true,
			gap = "$space.1",
			ds.Select {
				value = form_via,
				label = ui.t("settings.providers.hubs.runs_on"),
				options = function(): { any }
					-- The managed device by its name, this one as "This computer".
					local managed = if props.device() == "" then ui.t("settings.providers.hubs.runs_here"):get() else props.device_name()
					local out: { any } = { { value = "", label = managed } }
					for _, d in others(props) do
						local ready = d.here or (d.online == true and takes_hubs(d))
						table.insert(out, {
							value = d.id,
							label = d.name,
							disabled = not ready,
							description = if d.online ~= true and not d.here
								then ui.t("settings.providers.hubs.device_offline"):get()
								elseif not ready then ui.t("settings.providers.hubs.device_old"):get()
								else nil,
						})
					end
					return out
				end,
				w_full = true,
			},
			ui.show(function(): boolean
				return form_via:get() ~= ""
			end, function(): Node
				return field.hint(function(): string
					return ui.t("settings.providers.hubs.runs_via_hint", { device = device_name(form_via:get()) or "" }):get()
				end)
			end),
		}
	end)
end

-- What the form folds away under Advanced: the hub's name, where it runs, whether chats go through it (on unless turned off) and, while they do, a client key of its own.
local function advanced_fields(props: Props): Node
	local words = ui.t("settings.providers.hubs.advanced")
	return ui.column {
		w_full = true,
		gap = "$space.4",
		items = "start",
		ds.Button {
			ui.text { words },
			git.chevron(function(): number
				return git.fold_angle(form_advanced:get())
			end, 12),
			id = "settings-hubs-form-advanced",
			label = words,
			expanded = form_advanced,
			size = "sm",
			tone = "ghost",
			-- Its words on the form's left edge, like the fields' labels.
			flush = "start",
			gap = "$space.1",
			on_click = function()
				form_advanced:set(not form_advanced:peek())
			end,
		},
		ui.show(function(): boolean
			return form_advanced:get()
		end, function(): Node
			return ui.column {
				id = "settings-hubs-form-more",
				w_full = true,
				gap = "$space.4",
				ds.TextField {
					value = form_name,
					label = ui.t("settings.providers.hubs.name"),
					placeholder = ui.t("settings.providers.hubs.name_placeholder"),
					w_full = true,
				},
				via_field(props),
				ui.row {
					id = "settings-hubs-form-chats",
					w_full = true,
					items = "center",
					gap = "$space.3",
					ds.Text { ui.t("settings.providers.hubs.chats"), style = "body", grow = 1, min_w = 0 },
					ds.Switch { value = form_chats, label = ui.t("settings.providers.hubs.chats") },
				},
				ui.show(function(): boolean
					return form_chats:get()
				end, function(): Node
					return ds.TextField {
						value = form_client_key,
						label = ui.t("settings.providers.hubs.client_key"),
						-- Empty, the hub's own is read.
						placeholder = ui.t("settings.providers.hubs.client_key_placeholder"),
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
		-- Where the keys are kept, honestly: on the managed device. That setting it up elsewhere copies them is said there, before the click.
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
				return trim(form_url:get()) == "" or (form_id:get() == "" and trim(form_key:get()) == "") or key_error() ~= nil
			end,
			on_click = function()
				submit(props)
			end,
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
			-- A hash copied out of the hub's config is said at once, before anything is sent.
			error = key_error,
			-- A hub's key is never shown: changing the hub, an empty one keeps it.
			placeholder = function(): string
				return if form_id:get() == "" then "" else ui.t("settings.providers.hubs.key_kept"):get()
			end,
			password = true,
			w_full = true,
		},
		advanced_fields(props),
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

-- A hub's row -------------------------------------------------------------------

-- A hub's reading is said only once it is this old: a fresh one is what the row shows anyway.
local OLD = 15 * 60

-- Why the hub can't be read, or its chats don't run: the engine's words, or nil while all is well.
local function trouble_words(h: usage_hubs.Hub): string?
	local via = device_name(h.via)
	if h.state == "failed" then
		return usage_hubs.words(h.error, h.url, via)
	elseif h.use_for_chats and h.chat_error then
		return usage_hubs.words(h.chat_error, h.url, via)
	end
	return nil
end

-- Words cut after their first sentence: what is wrong, then what else there is to say about it (nil when nothing).
local function first_sentence(words: string): (string, string?)
	for _, stop in { ". ", "。" } do
		local at = string.find(words, stop, 1, true)
		if at and at + #stop <= #words then
			local head = string.sub(words, 1, at + #stop - 1)
			local rest = string.gsub(string.sub(words, at + #stop), "^%s+", "")
			return (string.gsub(head, "%s+$", "")), if rest ~= "" then rest else nil
		end
	end
	return words, nil
end

-- What a hub's row says under its name, on one line: its address (and the device it is on, when that's another), how many accounts it had, how old that is once it's old, and, while all is well, what it does.
local function description(h: usage_hubs.Hub): string
	local where = if h.via then ui.t("settings.providers.hubs.url_on", { url = h.url, device = device_name(h.via) or "" }):get() else h.url
	if h.state == "checking" and not h.fetched then
		return `{where} · {ui.t("settings.providers.hubs.reading"):get()}`
	elseif h.state == "failed" and not h.fetched then
		-- Never read: how many accounts it has isn't known.
		return where
	end
	local parts = { where, ui.t("usage.limits.accounts", { n = #h.accounts }):get() }
	if h.fetched and clock:get() - (h.fetched :: number) >= OLD then
		table.insert(parts, ui.t("settings.providers.hubs.read", { ago = locale.ago(clock:get() - (h.fetched :: number)) }):get())
	end
	if not trouble_words(h) then
		if h.use_for_chats then
			local agents = agent_names(h)
			table.insert(parts, if agents
				then ui.t("settings.providers.hubs.status_chats", { agents = agents }):get()
				else ui.t("settings.providers.hubs.status_chats_any"):get())
		else
			table.insert(parts, ui.t("settings.providers.hubs.status_limits"):get())
		end
	end
	return table.concat(parts, " · ")
end

-- The one thing to do about what's wrong: change the key, give a client key, or ask again.
local function status_action(props: Props, now: State<usage_hubs.Hub>): Node
	local function reason(): string?
		local h = now:get()
		if h.state == "failed" then
			return h.error or "failed"
		end
		return if h.use_for_chats then h.chat_error else nil
	end
	return ui.show(function(): boolean
		return reason() ~= nil
	end, function(): Node
		return ds.Button {
			function(): string
				local fix = usage_hubs.fix(reason())
				return ui.t(`settings.providers.hubs.fix_{fix}`):get()
			end,
			size = "sm",
			tone = "secondary",
			on_click = function()
				local h = now:peek()
				local fix = usage_hubs.fix(reason())
				if fix == "key" then
					M.open_edit(h)
				elseif fix == "client_key" then
					M.open_edit(h, true)
				else
					usage_hubs.list(props.device(), true)
				end
			end,
		}
	end)
end

-- Chats on or off, straight from the row: the engine makes the hub's account the agents' own while on, and gives the one before back when off.
local function chats_switch(props: Props, now: State<usage_hubs.Hub>): Node
	local first = now:peek()
	local on = ui.use_state(first.use_for_chats)
	ui.effect(function()
		local said = now:get().use_for_chats
		if on:peek() ~= said and not switching:peek()[first.id] then
			on:set(said)
		end
	end)
	return ds.Switch {
		value = on,
		label = ui.t("settings.providers.hubs.chats_named", { name = name_of(first) }),
		disabled = function(): boolean
			return switching:get()[first.id] == true
		end,
		on_change = function(v: boolean)
			local h = now:peek()
			mark(switching, h.id, true)
			usage_hubs.update(props.device(), h.id, h.name, h.url, nil, { on = v }):after(function(kept: usage_hubs.Hub?)
				mark(switching, h.id, false)
				on:set(if kept then kept.use_for_chats else v)
			end, function(reason: string)
				mark(switching, h.id, false)
				on:set(not v)
				toast.show {
					title = ui.t(if v then "settings.providers.hubs.couldnt_turn_on" else "settings.providers.hubs.couldnt_turn_off", { name = name_of(h) }):get(),
					body = usage_hubs.words(reason, h.url, device_name(h.via)),
					tone = "danger",
				}
			end)
		end,
	}
end

-- What a device says of a hub here: it uses it already, it's offline, its Wavex is too old to take it, or it can.
local function share_state(props: Props, h: usage_hubs.Hub, d: sessions.Device): string
	local owner = managed_id(props) or ""
	for _, theirs in usage_hubs.hubs(key_of(d)) do
		if usage_hubs.origin(theirs, d.id) == usage_hubs.origin(h, owner) then
			return "uses"
		end
	end
	if not d.here and d.online ~= true then
		return "offline"
	elseif not takes_hubs(d) then
		return "old"
	end
	return "ready"
end

local function share_to(props: Props, h: usage_hubs.Hub, d: sessions.Device)
	local slot = `{h.id}|{d.id}`
	if sharing:peek()[slot] then
		return
	end
	mark(sharing, slot, true)
	usage_hubs.share(props.device(), h.id, d.id, key_of(d)):after(function()
		mark(sharing, slot, false)
		toast.show { title = ui.t("settings.providers.hubs.shared", { name = name_of(h), device = d.name }):get(), tone = "success" }
	end, function(reason: string)
		mark(sharing, slot, false)
		toast.show {
			title = ui.t("settings.providers.hubs.couldnt_share", { name = name_of(h), device = d.name }):get(),
			body = usage_hubs.words(reason, h.url, d.name),
			tone = "danger",
		}
	end)
end

-- The person's other devices under a hub's row, each with whether it uses the hub, and a click to set it up there. Their own hubs are asked as the list opens.
local function share_list(props: Props, now: State<usage_hubs.Hub>): Node
	local first = now:peek()
	ui.effect(function()
		if share_open:get()[first.id] then
			for _, d in others(props) do
				if d.here or (d.online and takes_hubs(d)) then
					usage_hubs.list(key_of(d))
				end
			end
		end
	end)
	local devices = ui.computed(function(): { sessions.Device }
		return others(props)
	end)
	return ui.show(function(): boolean
		return share_open:get()[first.id] == true
	end, function(): Node
		return ui.column {
			id = `settings-hub-share-{first.id}`,
			w_full = true,
			-- Setting it up elsewhere copies its keys: said before the click, on the names' edge.
			ui.row {
				w_full = true,
				px = "$space.4",
				pb = "$space.3",
				gap = "$space.3",
				ui.div { w = 32, shrink = 0 },
				ds.Text {
					ui.t("settings.providers.hubs.share_body"),
					style = "caption",
					tone = "tertiary",
					wrap = true,
					grow = 1,
					min_w = 0,
				},
			},
			ui.each(devices, function(d: sessions.Device): Node
				local function state(): string
					return share_state(props, now:get(), d)
				end
				return ui.column {
					w_full = true,
					ds.Settings.Rule(),
					ds.Settings.Row {
						-- Under the hub's name, not under its mark.
						lead = ui.div { w = 32, shrink = 0 },
						label = d.name,
						truncate = true,
						description = function(): string
							local s = state()
							-- The device the hub runs on, which doesn't use it itself yet.
							if s == "ready" and now:get().via == d.id then
								return ui.t("settings.providers.hubs.share_host"):get()
							end
							return ui.t(`settings.providers.hubs.share_{s}`):get()
						end,
						control = ui.show(function(): boolean
							return state() == "ready"
						end, function(): Node
							return ds.Button {
								ui.t("settings.providers.hubs.set_up"),
								label = ui.t("settings.providers.hubs.set_up_on", { device = d.name }),
								size = "sm",
								tone = "secondary",
								busy = function(): boolean
									return sharing:get()[`{first.id}|{d.id}`] == true
								end,
								on_click = function()
									share_to(props, now:peek(), d)
								end,
							}
						end),
					},
				}
			end, {
				key = function(d: sessions.Device): string
					return `{d.id}|{d.name}`
				end,
			}),
		}
	end)
end

-- The row's other actions, behind "⋯": change it, use it on other devices, remove it.
local MoreButton = ui.component(function(props: { label: () -> string, items: (close: () -> ()) -> { Node } }): Node
	local open = ui.use_state(false)
	local function close()
		open:set(false)
	end
	local trigger = ds.IconButton {
		icon = "more-horizontal",
		label = props.label,
		size = "sm",
		tone = "quiet",
		on_click = function()
			open:set(not open:peek())
		end,
	}
	return ui.row {
		shrink = 0,
		ui.menu(Menu.panel {
			open = open,
			anchor = trigger,
			placement = { side = "bottom", align = "end", offset = 4 },
			w = 232,
			ui.column {
				w_full = true,
				p = "$space.1",
				gap = "$wavex.list.gap",
				table.unpack(props.items(close)),
			},
		}),
	}
end)

local function hub_row(props: Props, now: State<usage_hubs.Hub>): Node
	local first = now:peek()
	-- The rest of a long reason, folded under its first sentence.
	local details = ui.use_state(false)
	local function rest(): string?
		local words = trouble_words(now:get())
		if not words then
			return nil
		end
		local _, more = first_sentence(words)
		return more
	end
	return ui.column {
		id = `settings-hub-{first.id}`,
		w_full = true,
		ds.Settings.Row {
			lead = ds.ProviderCard.disc(ds.Icon { name = "remote-server", size = 16 }),
			label = function(): string
				return name_of(now:get())
			end,
			truncate = true,
			description = function(): string
				return description(now:get())
			end,
			control = ui.row {
				gap = "$space.2",
				items = "center",
				chats_switch(props, now),
				MoreButton {
					label = function(): string
						return ui.t("settings.providers.hubs.actions", { name = name_of(now:get()) }):get()
					end,
					items = function(close: () -> ()): { Node }
						return {
							Menu.Row {
								icon = "pen",
								label = ui.t("settings.providers.hubs.menu_edit"),
								on_click = function()
									close()
									M.open_edit(now:peek())
								end,
							},
							ui.show(function(): boolean
								return #others(props) > 0
							end, Menu.Row {
								icon = "monitor",
								label = ui.t("settings.providers.hubs.menu_share"),
								on_click = function()
									close()
									mark(share_open, first.id, not share_open:peek()[first.id])
								end,
							}),
							Menu.Rule(),
							Menu.Row {
								icon = "trash-bin-minimalistic",
								label = ui.t("settings.providers.hubs.remove"),
								danger = true,
								on_click = function()
									close()
									remove_id:set(now:peek().id)
									remove_open:set(true)
								end,
							},
						}
					end,
				},
			},
		},
		-- What's wrong in a sentence, the rest on a click, and the one thing to do about it: under the hub's name and across the row's width, past its controls, so a narrow window still reads it.
		ui.show(function(): boolean
			return trouble_words(now:get()) ~= nil
		end, function(): Node
			return ui.row {
				id = `settings-hub-status-{first.id}`,
				w_full = true,
				px = "$space.3",
				pb = "$space.3",
				mt = ui.raw(-6, "the status follows the row's lines at their own spacing"),
				gap = "$space.2",
				items = "center",
				-- Past the hub's mark, on its name's edge.
				ui.div { w = 32 + 4, shrink = 0 },
				ui.text {
					function(): string
						local words = trouble_words(now:get()) or ""
						local head = first_sentence(words)
						return if details:get() then words else head
					end,
					literal = true,
					grow = 1,
					min_w = 0,
					wrap = true,
					text_size = "$font.size.sm",
					line_height = "$font.line.sm",
					color = "$wavex.tone.warning.ink",
				},
				ui.show(function(): boolean
					return rest() ~= nil
				end, function(): Node
					local words = ui.t("settings.providers.hubs.details")
					return ds.Button {
						ui.text { words },
						git.chevron(function(): number
							return git.fold_angle(details:get())
						end, 12),
						label = words,
						expanded = details,
						size = "sm",
						tone = "ghost",
						gap = "$space.1",
						on_click = function()
							details:set(not details:peek())
						end,
					}
				end),
				status_action(props, now),
			}
		end),
		share_list(props, now),
	}
end

-- Another device's hub, offered here ----------------------------------------------

export type Offer = { device: sessions.Device, hub: usage_hubs.Hub }

-- The hubs the person's other devices have, for a device without one, each once; none while the managed device's own hubs aren't known yet.
local function offers(props: Props): { Offer }
	local mine = usage_hubs.entry(props.device())
	if not mine or mine.status ~= "ready" or #mine.hubs > 0 or props.device() == "cloud" then
		return {}
	end
	local out: { Offer } = {}
	local seen: { [string]: boolean } = {}
	for _, d in others(props) do
		if d.online and takes_hubs(d) then
			for _, h in usage_hubs.hubs(key_of(d)) do
				local at = usage_hubs.origin(h, d.id)
				if not seen[at] and h.state ~= "failed" then
					seen[at] = true
					table.insert(out, { device = d, hub = h })
				end
			end
		end
	end
	return out
end

local function offer_row(props: Props, o: Offer): Node
	local slot = `{o.hub.id}|{o.device.id}`
	return ds.Settings.Row {
		lead = ds.ProviderCard.disc(ds.Icon { name = "remote-server", size = 16 }),
		label = ui.t("settings.providers.hubs.offer", { device = o.device.name }),
		truncate = true,
		-- Using it here copies its keys here: said before the click.
		description = ui.t("settings.providers.hubs.offer_body", { name = name_of(o.hub), url = o.hub.url }),
		control = ds.Button {
			ui.t("settings.providers.hubs.offer_use"),
			label = ui.t("settings.providers.hubs.offer", { device = o.device.name }),
			size = "sm",
			tone = "secondary",
			busy = function(): boolean
				return sharing:get()[slot] == true
			end,
			on_click = function()
				local to = managed_id(props)
				if not to or sharing:peek()[slot] then
					return
				end
				mark(sharing, slot, true)
				usage_hubs.share(key_of(o.device), o.hub.id, to, props.device()):after(function()
					mark(sharing, slot, false)
					toast.show { title = ui.t("settings.providers.hubs.added", { name = name_of(o.hub) }):get(), tone = "success" }
				end, function(reason: string)
					mark(sharing, slot, false)
					toast.show {
						title = ui.t("settings.providers.hubs.couldnt_share_here", { name = name_of(o.hub) }):get(),
						body = usage_hubs.words(reason, o.hub.url, o.device.name),
						tone = "danger",
					}
				end)
			end,
		},
	}
end

function M.Section(props: Props): Node
	ui.effect(function()
		usage_hubs.list(props.device())
	end)
	-- A device without hubs asks the others for theirs, once each, to offer one. Whether it has none is read on its own: the asking mustn't start over (and drop what's asked) as the answers come in.
	local asked_others: { [string]: boolean } = {}
	local without = ui.computed(function(): boolean
		local mine = usage_hubs.entry(props.device())
		return mine ~= nil and mine.status == "ready" and #mine.hubs == 0
	end)
	ui.effect(function()
		if not without:get() then
			return
		end
		for _, d in others(props) do
			local k = key_of(d)
			if d.online and takes_hubs(d) and not asked_others[k] then
				asked_others[k] = true
				usage_hubs.list(k)
			end
		end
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
	local offered = ui.computed(function(): { Offer }
		return offers(props)
	end)
	local function any(): boolean
		return #hubs:get() > 0
	end
	-- No hub yet: one row that connects one, in a card of its own. With hubs: their heading, the hubs, and connecting another as the card's last row.
	local section = ds.Settings.Section {
		ui.show(any, function(): Node
			return ds.Settings.Section { title = ui.t("settings.providers.hubs.title") }
		end),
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
						hub_row(props, now),
					}
				end, {
					-- The name is in the buttons' labels: a new name, a new row.
					key = function(h: usage_hubs.Hub): string
						return `{props.device()}|{h.id}|{h.name}`
					end,
				}),
				ui.show(any, ds.Settings.Rule),
				ui.column {
					id = "settings-usage-hubs-add",
					w_full = true,
					ds.Settings.Row {
						label = function(): string
							return ui.t(if any() then "settings.providers.hubs.add" else "settings.providers.hubs.add_first"):get()
						end,
						lead = ds.ProviderCard.disc(ds.Icon { name = "plus", size = 16 }),
						on_click = M.open_add,
					},
				},
			},
		},
		ui.show(function(): boolean
			return #offered:get() > 0
		end, function(): Node
			return ds.Settings.Group {
				ui.column {
					id = "settings-usage-hubs-offers",
					w_full = true,
					ui.each(offered, function(o: Offer, i: number): Node
						return ui.column {
							w_full = true,
							if i > 1 then ds.Settings.Rule() else nil,
							offer_row(props, o),
						}
					end, {
						key = function(o: Offer): string
							return `{o.device.id}|{o.hub.id}|{o.device.name}`
						end,
					}),
				},
			}
		end),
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
