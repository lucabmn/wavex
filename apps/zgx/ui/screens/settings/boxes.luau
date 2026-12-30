-- Settings → Boxes: whether chats can run in a Box on this computer, how big a Box is and what goes along into it; the person's Cubicle token and what it opens; and every Box there is, with its chat.
-- All of it is one computer's (account/boxes): this one's, or that of another of the person's the page was told to show. Each has a body of its own with its own values, so none is ever shown as another's or saved there.
-- The token only goes in: the page never gets it back, and forgets what was typed as soon as it is sent.

local ds = require("@ds")
local status = require("@ds/status")
local toast = require("@ds/toast")
local locale = require("@ds/locale")
local sessions = require("@account/sessions")
local boxes = require("@account/boxes")
local roster = require("@account/roster")
local box_menu = require("@app/screens/shell/box_menu")
local devices_page = require("@app/screens/settings/devices")
local route = require("@app/screens/shell/route")
local search = require("@app/screens/settings/search")

local M = {}

M.ID = "boxes"
M.TITLE = "Boxes"

search.index(M.ID, ui.t("settings.boxes.title"), ui.t("settings.boxes.terms"), {
	{ key = "boxes-here", title = ui.t("settings.boxes.here.title"), terms = ui.t("settings.boxes.here.terms") },
	{ key = "boxes-cubicle", title = "Cubicle", terms = ui.t("settings.boxes.cubicle.terms") },
	{ key = "boxes-list", title = ui.t("settings.boxes.list.title"), terms = ui.t("settings.boxes.list.terms") },
})

local function word(key: string, args: { [string]: any }?): string
	return locale.s(`settings.boxes.{key}`, args)
end

local function failed(title: string, on: string?): (error: any) -> ()
	return function(error: any)
		toast.show { title = title, body = boxes.failure(error, on), tone = "danger" }
	end
end

-- The words for this computer, or the same ones with the name of the other one shown.
local function of(key: string, on: string?, args: { [string]: any }?): string
	if not on then
		return word(key, args)
	end
	local all = table.clone(args or {})
	all.device = boxes.computer_name(on)
	return word(`{key}_on`, all)
end

local CPUS = { 1, 2, 4, 6, 8, 12, 16 }
local MEMORY_MB = { 2048, 4096, 6144, 8192, 12288, 16384 }
local IDLE_MINUTES = { 15, 30, 60, 120, 240 }
local FIELDS = { "cpus", "memoryMb", "idleMinutes", "carryEnvFiles", "carryLoginsToCubicle" }
local DEFAULTS = { cpus = 4, memoryMb = 4096, idleMinutes = 30, carryEnvFiles = true, carryLoginsToCubicle = false }

-- What the page holds of one computer. `on` is the other one; nothing is this one. `chosen` are the choices: the engine's, but for one just changed and still on its way there.
type Held = {
	on: string?,
	chosen: { [string]: State<any> },
	saving: State<boolean>,
	asked_prepare: State<boolean>,
	now: () -> boxes.Now,
	-- Whether it can be changed: not while its computer can't be asked, or has a Wavex too old to be.
	open: () -> boolean,
	take: () -> (),
	save: () -> (),
}
local all_held: { [string]: Held } = {}
local function held_of(on: string?): Held
	local known = all_held[on or ""]
	if known then
		return known
	end
	local at = if on then `@{on}` else ""
	local h = {
		on = on,
		chosen = {},
		saving = ui.state(`settings_boxes_saving{at}`, false),
		asked_prepare = ui.state(`settings_boxes_asked_prepare{at}`, false),
	} :: Held
	for _, field in FIELDS do
		h.chosen[field] = ui.state(`settings_boxes_{field}{at}`, (DEFAULTS :: any)[field])
	end
	function h.now(): boxes.Now
		return boxes.now_on(on)
	end
	function h.open(): boolean
		return boxes.unreached(on) == nil and boxes.outdated(on) == nil
	end
	function h.take()
		local now = h.now().settings
		for _, field in FIELDS do
			local value = now[field]
			if value ~= nil and h.chosen[field]:peek() ~= value then
				h.chosen[field]:set(value)
			end
		end
	end
	function h.save()
		if not h.open() then
			h.take()
			return
		end
		local wanted: any = {}
		for _, field in FIELDS do
			wanted[field] = h.chosen[field]:peek()
		end
		h.saving:set(true)
		boxes.set_settings(wanted, on):after(function()
			h.saving:set(false)
		end, function(error: any)
			h.saving:set(false)
			h.take()
			failed(word("save_failed"), on)(error)
		end)
	end
	all_held[on or ""] = h
	return h
end

-- `most` is the field of `local` with the most its computer gives a Box. What is set stays in the list even above it, or the row would show nothing.
local function options(h: Held, list: { number }, field: string, say: (n: number) -> string, most: string?): () -> { any }
	return function(): { any }
		local out, has = {}, false
		local now = h.chosen[field]:get()
		local limit = if most then (h.now()["local"] :: any)[most] else nil
		for _, n in list do
			if type(limit) == "number" and n > limit then
				continue
			end
			has = has or n == now
			table.insert(out, { value = n, label = say(n) })
		end
		if not has and type(now) == "number" then
			table.insert(out, { value = now, label = say(now) })
			table.sort(out, function(a: any, b: any): boolean
				return a.value < b.value
			end)
		end
		return out
	end
end

local function choice_row(h: Held, field: string, list: { number }, say: (n: number) -> string, most: string?): Node
	return ds.Settings.Row {
		label = ui.t(`settings.boxes.{field}.label` :: any),
		-- What each choice reaches (each new Box; how a stopped one wakes) is there on a hover, not twice as a line.
		tip = ui.t(`settings.boxes.{field}.description` :: any),
		control = ds.Select {
			value = h.chosen[field],
			name = ui.t(`settings.boxes.{field}.label` :: any),
			options = options(h, list, field, say, most),
			disabled = function(): boolean
				return not h.open()
			end,
			on_change = h.save,
		},
	}
end

local function dot(tone: () -> string): Node
	return ui.div { w = 6, h = 6, shrink = 0, rounded = "$radius.full", bg = tone }
end

-- "ready", "unprepared", "preparing" or "no": what a computer says of its own Boxes: this one where none is named.
function M.here_state(on: string?): string
	local here = boxes.now_on(on)["local"]
	if here.available ~= true then
		return "no"
	elseif here.preparing then
		return "preparing"
	end
	return if here.prepared == true then "ready" else "unprepared"
end

local function percent(p: any): string?
	if type(p.done) ~= "number" or type(p.total) ~= "number" or p.total <= 0 then
		return nil
	end
	return tostring(math.clamp(math.floor(p.done / p.total * 100), 0, 100))
end

local function here_words(h: Held): string
	local state = M.here_state(h.on)
	if state == "no" then
		local said = h.now()["local"].reason
		return if said and said ~= "" then said else if h.on then ui.t("boxes.reason.local_on", { device = boxes.computer_name(h.on) }):get() else ui.t("boxes.reason.local"):get()
	elseif state == "preparing" then
		local p = h.now()["local"].preparing
		local n = percent(p)
		return if n then word("here.preparing_percent", { n = n }) else word("here.preparing")
	end
	return word(`here.{state}`)
end

local function here_section(h: Held): Node
	local function usable(): boolean
		return M.here_state(h.on) ~= "no"
	end
	return search.anchor(
		"boxes-here",
		ds.Settings.Section {
			title = (if h.on
				then function(): string
					return boxes.computer_name(h.on)
				end
				else ui.t("settings.boxes.here.title")) :: any,
			ds.Settings.Group {
				ds.Settings.Row {
					icon = "box",
					label = ui.t("boxes.name.box"),
					description = function(): string
						return here_words(h)
					end,
					control = ui.presence(function(): string
						local state = M.here_state(h.on)
						return if state == "unprepared" and h.asked_prepare:get() then "preparing" else state
					end, function(state: string): Node
						if state == "unprepared" then
							return ds.Button {
								ui.t("settings.boxes.here.prepare"),
								size = "sm",
								tone = "secondary",
								disabled = function(): boolean
									return not h.open()
								end,
								on_click = function()
									h.asked_prepare:set(true)
									boxes.prepare(h.on):after(function()
										h.asked_prepare:set(false)
									end, function(error: any)
										h.asked_prepare:set(false)
										failed(word("here.prepare_failed"), h.on)(error)
									end)
								end,
							}
						elseif state == "preparing" then
							return status.Spinner { size = 16 }
						end
						return ui.row {
							gap = "$space.2",
							items = "center",
							dot(function(): string
								return if state == "ready" and h.open() then "$wavex.tone.success.ink" else "$text.disabled"
							end),
							ui.text {
								ui.t(if state == "ready" then "settings.boxes.here.state_ready" else "settings.boxes.here.state_no"),
								text_size = "$font.size.sm",
								color = "$text.secondary",
							},
						}
					end),
				},
			},
			ui.show(usable, function(): Node
				return ds.Settings.Group {
					choice_row(h, "cpus", CPUS, function(n: number): string
						return word("cpus.value", { n = n })
					end, "maxCpus"),
					choice_row(h, "memoryMb", MEMORY_MB, function(n: number): string
						return word("memoryMb.value", { n = if n % 1024 == 0 then tostring(n // 1024) else string.format("%.1f", n / 1024) })
					end, "maxMemoryMb"),
					choice_row(h, "idleMinutes", IDLE_MINUTES, function(n: number): string
						return if n % 60 == 0 and n > 0 then word("idleMinutes.hours", { n = n // 60 }) else word("idleMinutes.minutes", { n = n })
					end),
				}
			end),
		}
	)
end

local function env_group(h: Held): Node
	return ds.Settings.Group {
		ds.Settings.Row {
			label = ui.t("settings.boxes.env.label"),
			description = ui.t("settings.boxes.env.description"),
			control = ds.Switch { value = h.chosen.carryEnvFiles, label = ui.t("settings.boxes.env.label"), disabled = function(): boolean
				return not h.open()
			end, on_change = h.save },
		},
	}
end

local removing_token = ui.state("settings_boxes_removing_token", false)
-- Whose token is asked about, as it stood when the dialog opened.
local removing_on = ui.state("settings_boxes_removing_on", nil :: string?)

local function cubicle_section(h: Held): Node
	local token = ui.use_state("")
	local busy = ui.use_state(false)
	local refused = ui.use_state("")
	local function connected(): boolean
		return h.now().cubicle.connected == true
	end
	ui.on_cleanup(function()
		token:set("")
	end)
	local function connect()
		local typed = string.match(token:peek(), "^%s*(.-)%s*$") or ""
		if typed == "" or busy:peek() or not h.open() then
			return
		end
		busy:set(true)
		refused:set("")
		boxes.set_token(typed, h.on):after(function()
			busy:set(false)
			token:set("")
		end, function(error: any)
			busy:set(false)
			refused:set(boxes.failure(error, h.on))
		end)
	end
	local function token_row(): Node
		return ds.Settings.Row {
			stacked = true,
			label = ui.t("settings.boxes.cubicle.token.label"),
			description = function(): string
				return h.now().cubicle.reason or of("cubicle.token.description", h.on)
			end,
			control = ui.column {
				w_full = true,
				gap = "$space.2",
				ui.row {
					w_full = true,
					gap = "$space.2",
					items = "center",
					ds.TextField {
						value = token,
						name = ui.t("settings.boxes.cubicle.token.label"),
						placeholder = "cbk_…",
						password = true,
						disabled = function(): boolean
							return not h.open()
						end,
						grow = 1,
						on_commit = connect,
					},
					ds.Button {
						ui.t("settings.boxes.cubicle.token.connect"),
						busy = busy,
						disabled = function(): boolean
							return not h.open() or not string.find(token:get(), "%S")
						end,
						on_click = connect,
					},
				},
				ui.show(function(): boolean
					return refused:get() ~= ""
				end, ui.text {
					function(): string
						return refused:get()
					end,
					id = "boxes-token-refused",
					role = "alert",
					wrap = true,
					text_size = "$font.size.sm",
					line_height = "$font.line.sm",
					color = "$wavex.tone.danger.ink",
				}),
			},
		}
	end
	local function connected_row(): Node
		return ds.Settings.Row {
			label = ui.t("settings.boxes.cubicle.connected"),
			description = function(): string
				local label = h.now().cubicle.label
				return if label and label ~= "" then `{label} · cbk_••••••••` else "cbk_••••••••"
			end,
			control = ds.Button {
				ui.t("settings.boxes.cubicle.token.remove"),
				size = "sm",
				tone = "secondary",
				disabled = function(): boolean
					return not h.open()
				end,
				on_click = function()
					removing_on:set(h.on)
					removing_token:set(true)
				end,
			},
		}
	end
	return search.anchor(
		"boxes-cubicle",
		ds.Settings.Section {
			title = "Cubicle",
			description = function(): string
				return of("cubicle.description", h.on)
			end,
			ds.Settings.Group {
				ui.presence(function(): string
					return if connected() then "connected" else "token"
				end, function(which: string): Node
					return if which == "connected" then connected_row() else token_row()
				end, { w_full = true }),
				ds.Settings.Row {
					label = ui.t("settings.boxes.logins.label"),
					description = ui.t("settings.boxes.logins.short"),
					tip = ui.t("settings.boxes.logins.description"),
					control = ds.Switch { value = h.chosen.carryLoginsToCubicle, label = ui.t("settings.boxes.logins.label"), disabled = function(): boolean
						return not h.open()
					end, on_change = h.save },
				},
			},
		}
	)
end

-- What is asked about and whether its chat goes with it, as it stood when the dialog opened: neither changes under the person's hand.
local deleting = ui.state("settings_boxes_deleting", nil :: { box: boxes.Box, on: string?, chat: string?, name: string, unowned: boolean }?)
local delete_open = ui.state("settings_boxes_delete_open", false)

local function chat_of(id: string?): any
	if not id then
		return nil
	end
	local now = sessions.now:get()
	local function among(list: { any }): any
		for _, c in list do
			if c.id == id then
				return c
			end
		end
		return nil
	end
	local found = among(now.chats) or among(now.archived or {})
	if found then
		return found
	end
	for _, list in now.children or {} do
		found = among(list)
		if found then
			return found
		end
	end
	return nil
end

-- The chat that goes when this Box is deleted. Until the chats are known it counts as there, for a chat must not stay behind without its Box.
local function goes_with(box: boxes.Box): string?
	return if chat_of(box.chatId) ~= nil or sessions.state:get() ~= "ready" then box.chatId else nil
end

function M.owner(box: boxes.Box): string
	local chat = chat_of(box.chatId)
	if chat then
		return if chat.title ~= "" then (string.gsub(chat.title, "%s+", " ")) else locale.s("shell.sidebar.session.new_session")
	end
	local agent = roster.agent(box.agentId)
	if agent then
		return agent.name
	end
	return word("list.no_owner")
end

local function state_words(box: boxes.Box): string
	local doing = boxes.doing:get()[box.deviceId]
	if doing and doing.busy then
		return word(`state.{doing.action}`)
	elseif box.state == "failed" then
		return box.error or word("state.failed")
	end
	return word(`state.{box.state}`)
end

local function box_row(h: Held, now: State<boxes.Box>): Node
	local function box(): boxes.Box
		return now:get()
	end
	local function busy(): boolean
		local doing = boxes.doing:get()[box().deviceId]
		return doing ~= nil and doing.busy == true
	end
	local function still(): boolean
		return not h.open()
	end
	return ds.Settings.Row {
		truncate = true,
		label = function(): string
			return M.owner(box())
		end,
		-- A failure's own sentence wraps under the row, never cut short.
		description = function(): string
			local b = box()
			local said = if b.state == "failed" then word("state.failed") else state_words(b)
			return `{boxes.name(b.provider)} · {said}`
		end,
		detail = function(): string?
			local b = box()
			return if b.state == "failed" then b.error else nil
		end,
		control = ui.row {
			gap = "$space.1",
			items = "center",
			shrink = 0,
			ui.show(function(): boolean
				return chat_of(box().chatId) ~= nil
			end, function(): Node
				return ds.IconButton {
					icon = "arrow-right",
					label = function(): string
						return word("list.open", { name = M.owner(box()) })
					end,
					size = "md",
					tone = "quiet",
					on_click = function()
						route.open_session(box().chatId :: string)
					end,
				}
			end),
			ui.presence(function(): string
				local b = box()
				-- What it last was doing is no doing now.
				return if still() then "still" elseif busy() or b.state == "creating" then "busy" elseif b.state == "running" then "stop" else "start"
			end, function(which: string): Node
				if which == "still" then
					return ui.div {}
				elseif which == "busy" then
					return ui.row { w = 24, h = 24, items = "center", justify = "center", status.Spinner { size = 14 } }
				end
				return ds.IconButton {
					icon = if which == "stop" then "stop" else "action-play",
					label = function(): string
						return word(`list.{which}`, { name = M.owner(box()) })
					end,
					size = "md",
					tone = "quiet",
					on_click = function()
						if which == "stop" then
							box_menu.stop(now:peek())
						else
							box_menu.start(now:peek())
						end
					end,
				}
			end),
			ds.IconButton {
				icon = "trash-bin-minimalistic",
				label = function(): string
					return word(if goes_with(box()) then "list.delete_chat" else "list.delete", { name = M.owner(box()) })
				end,
				size = "md",
				tone = "quiet",
				disabled = function(): boolean
					return still() or busy()
				end,
				on_click = function()
					local b = now:peek()
					local chat = goes_with(b)
					deleting:set { box = b, on = h.on, chat = chat, name = M.owner(b), unowned = chat == nil and roster.agent(b.agentId) == nil }
					delete_open:set(true)
				end,
			},
		},
	}
end

-- The other computer the page shows; nothing for this one, also where the other is no longer there.
local function shown_on(): string?
	local on = boxes.looking_at:get()
	for _, d in boxes.others() do
		if d.id == on then
			return on
		end
	end
	return nil
end

local function list_section(h: Held): Node
	local listed = ui.computed(function(): { boxes.Box }
		return h.now().boxes
	end)
	return search.anchor(
		"boxes-list",
		ds.Settings.Section {
			title = function(): string
				if h.on then
					return word("list.title_on", { device = boxes.computer_name(h.on) })
				end
				return word(if #boxes.others() > 0 then "list.title_here" else "list.title")
			end,
			ds.Settings.Each(listed :: any, function(_b: boxes.Box, _i: number, now: State<boxes.Box>): Node
				return box_row(h, now)
			end, {
				key = function(b: any): string
					return b.deviceId
				end,
			}),
			ui.show(function(): boolean
				return #listed:get() == 0
			end, ds.Settings.Group {
				ds.Settings.Row {
					label = ui.t("settings.boxes.list.none"),
					description = ui.t("settings.boxes.list.none_description"),
				},
			}),
		}
	)
end

-- One computer's page. Its own values are in place before anything of it is drawn.
local function body(on: string?): Node
	local h = held_of(on)
	if not h.saving:peek() then
		h.take()
	end
	ui.effect(function()
		h.now()
		if not h.saving:get() then
			h.take()
		end
	end)
	local function only(description: () -> string): Node
		return ds.Settings.Group {
			ds.Settings.Row { icon = "box", label = ui.t("boxes.name.box"), description = description },
		}
	end
	return ui.presence(function(): string
		local now = h.now()
		return if now.known
			then "ready"
			elseif boxes.unreached(on) or boxes.outdated(on) then "never"
			elseif now.outdated then "outdated"
			else "loading"
	end, function(shown: string): Node
		if shown == "outdated" then
			return only(function(): string
				return boxes.failure("outdated", on)
			end)
		elseif shown == "never" then
			return only(function(): string
				return boxes.outdated(on) or boxes.unreached(on) or ""
			end)
		elseif shown == "loading" then
			return ui.column {
				id = "boxes-loading",
				w_full = true,
				label = ui.t("settings.boxes.loading"),
				role = "status",
				ds.Settings.Group { ds.SkeletonRow { trail = 72 }, ds.SkeletonRow { title = 110, line = 180, trail = 72 } },
			}
		end
		local sections: { Node } = {
			here_section(h),
			env_group(h),
			cubicle_section(h),
			list_section(h),
		}
		if on then
			table.insert(sections, 1, ui.show(function(): boolean
				return not h.open()
			end, function(): Node
				return ui.div {
					id = "boxes-last-seen",
					w_full = true,
					ds.Callout {
						tone = "neutral",
						title = function(): string
							return boxes.outdated(on) or `{boxes.unreached(on) or ""} {word("last_seen")}`
						end,
					},
				}
			end))
		end
		return ui.column { w_full = true, gap = "$space.6", table.unpack(sections) }
	end, { w_full = true })
end

function M.view(): Node
	return ds.Settings.Page {
		title = ui.t("settings.boxes.title"),
		description = ui.t("settings.boxes.description"),
		trail = devices_page.picker(function(): string?
			return shown_on() or sessions.here:get()
		end, boxes.look_at, nil, function(d: sessions.Device): boolean
			return d.here or d.boxes == true or d.boxes_outdated == true
		end),
		trail_top = true,
		ui.presence(function(): string
			return shown_on() or "here"
		end, function(shown: string): Node
			return body(if shown == "here" then nil else shown)
		end, { w_full = true }),
		ds.Dialog {
			open = removing_token,
			tone = "danger",
			size = "sm",
			title = ui.t("settings.boxes.cubicle.token.remove_title") :: any,
			body = ui.t("settings.boxes.cubicle.token.remove_body") :: any,
			confirm = {
				label = ui.t("settings.boxes.cubicle.token.remove") :: any,
				on_click = function()
					local on = removing_on:peek()
					boxes.remove_token(on):after(function() end, failed(word("cubicle.token.remove_failed"), on))
				end,
			},
		},
		ds.Dialog {
			open = delete_open,
			tone = "danger",
			size = "sm",
			title = function(): string
				local asked = deleting:get()
				return if asked and asked.chat then locale.s("boxes.delete.title") else word("delete.title")
			end,
			body = function(): string
				local asked = deleting:get()
				if not asked then
					return ""
				end
				if asked.unowned then
					return of("delete.body_unowned", asked.on)
				end
				local key = if asked.chat then "delete.chat_body" else "delete.body"
				return if asked.box.state == "creating" then word(`{key}_empty`, { name = asked.name }) else of(key, asked.on, { name = asked.name })
			end,
			confirm = {
				label = ui.t("common.delete") :: any,
				on_click = function()
					local asked = deleting:peek()
					if not asked then
						return
					end
					local function refused(why: string)
						toast.show { title = word(if asked.chat then "delete.chat_failed" else "delete.failed"), body = why, tone = "danger" }
					end
					if not asked.chat then
						boxes.act(asked.box.deviceId, "delete", nil, refused)
						return
					end
					boxes.delete_with_chat(asked.box.deviceId, asked.chat, refused)
				end,
			},
		},
	}
end

return M
