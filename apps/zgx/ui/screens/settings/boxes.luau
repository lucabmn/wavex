-- Settings → Boxes: whether chats can run in a Box on this computer, how big a Box is and what goes along into it; the person's Cubicle token and what it opens; and every Box there is, with its chat.
-- All of it is this computer's (account/boxes). The token only goes in: the page never gets it back, and forgets what was typed as soon as it is sent.

local ds = require("@ds")
local status = require("@ds/status")
local toast = require("@ds/toast")
local locale = require("@ds/locale")
local sessions = require("@account/sessions")
local boxes = require("@account/boxes")
local roster = require("@account/roster")
local box_menu = require("@app/screens/shell/box_menu")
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

local function failed(title: string): (error: any) -> ()
	return function(error: any)
		toast.show { title = title, body = boxes.failure(error), tone = "danger" }
	end
end

local CPUS = { 1, 2, 4, 6, 8, 12, 16 }
local MEMORY_MB = { 2048, 4096, 6144, 8192, 12288, 16384 }
local IDLE_MINUTES = { 15, 30, 60, 120, 240 }
local FIELDS = { "cpus", "memoryMb", "idleMinutes", "carryEnvFiles", "carryLoginsToCubicle" }
local DEFAULTS = { cpus = 4, memoryMb = 4096, idleMinutes = 30, carryEnvFiles = true, carryLoginsToCubicle = false }

-- The choices as the page holds them: the engine's, but for one just changed and still on its way there.
local chosen: { [string]: State<any> } = {}
for _, field in FIELDS do
	chosen[field] = ui.state(`settings_boxes_{field}`, (DEFAULTS :: any)[field])
end
local saving = ui.state("settings_boxes_saving", false)

local function take_settings()
	local now = boxes.now:get().settings
	for _, field in FIELDS do
		local value = now[field]
		if value ~= nil and chosen[field]:peek() ~= value then
			chosen[field]:set(value)
		end
	end
end

local function save()
	local wanted: any = {}
	for _, field in FIELDS do
		wanted[field] = chosen[field]:peek()
	end
	saving:set(true)
	boxes.set_settings(wanted):after(function()
		saving:set(false)
	end, function(error: any)
		saving:set(false)
		take_settings()
		failed(word("save_failed"))(error)
	end)
end

-- `most` is the field of `local` with the most this computer gives a Box. What is set stays in the list even above it, or the row would show nothing.
local function options(list: { number }, field: string, say: (n: number) -> string, most: string?): () -> { any }
	return function(): { any }
		local out, has = {}, false
		local now = chosen[field]:get()
		local limit = if most then (boxes.now:get()["local"] :: any)[most] else nil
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

local function choice_row(field: string, list: { number }, say: (n: number) -> string, most: string?): Node
	return ds.Settings.Row {
		label = ui.t(`settings.boxes.{field}.label` :: any),
		description = ui.t(`settings.boxes.{field}.description` :: any),
		control = ds.Select {
			value = chosen[field],
			name = ui.t(`settings.boxes.{field}.label` :: any),
			w = 132,
			options = options(list, field, say, most),
			on_change = save,
		},
	}
end

local function dot(tone: () -> string): Node
	return ui.div { w = 6, h = 6, shrink = 0, rounded = "$radius.full", bg = tone }
end

-- "ready", "unprepared", "preparing" or "no": what this computer says of its own Boxes.
function M.here_state(): string
	local here = boxes.now:get()["local"]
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

local function here_words(): string
	local state = M.here_state()
	if state == "no" then
		return boxes.reason("local") or ""
	elseif state == "preparing" then
		local p = boxes.now:get()["local"].preparing
		local n = percent(p)
		return if n then word("here.preparing_percent", { n = n }) else word("here.preparing")
	end
	return word(`here.{state}`)
end

local asked_prepare = ui.state("settings_boxes_asked_prepare", false)

local function here_section(): Node
	local function usable(): boolean
		return M.here_state() ~= "no"
	end
	return search.anchor(
		"boxes-here",
		ds.Settings.Section {
			title = ui.t("settings.boxes.here.title"),
			ds.Settings.Group {
				ds.Settings.Row {
					icon = "box",
					label = ui.t("boxes.name.box"),
					description = here_words,
					control = ui.presence(function(): string
						local state = M.here_state()
						return if state == "unprepared" and asked_prepare:get() then "preparing" else state
					end, function(state: string): Node
						if state == "unprepared" then
							return ds.Button {
								ui.t("settings.boxes.here.prepare"),
								size = "sm",
								tone = "secondary",
								on_click = function()
									asked_prepare:set(true)
									boxes.prepare():after(function()
										asked_prepare:set(false)
									end, function(error: any)
										asked_prepare:set(false)
										failed(word("here.prepare_failed"))(error)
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
								return if state == "ready" then "$wavex.tone.success.ink" else "$text.disabled"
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
					choice_row("cpus", CPUS, function(n: number): string
						return word("cpus.value", { n = n })
					end, "maxCpus"),
					choice_row("memoryMb", MEMORY_MB, function(n: number): string
						return word("memoryMb.value", { n = if n % 1024 == 0 then tostring(n // 1024) else string.format("%.1f", n / 1024) })
					end, "maxMemoryMb"),
					choice_row("idleMinutes", IDLE_MINUTES, function(n: number): string
						return if n % 60 == 0 and n > 0 then word("idleMinutes.hours", { n = n // 60 }) else word("idleMinutes.minutes", { n = n })
					end),
				}
			end),
		}
	)
end

local function env_group(): Node
	return ds.Settings.Group {
		ds.Settings.Row {
			label = ui.t("settings.boxes.env.label"),
			description = ui.t("settings.boxes.env.description"),
			control = ds.Switch { value = chosen.carryEnvFiles, label = ui.t("settings.boxes.env.label"), on_change = save },
		},
	}
end

local removing_token = ui.state("settings_boxes_removing_token", false)

local function cubicle_section(): Node
	local token = ui.use_state("")
	local busy = ui.use_state(false)
	local refused = ui.use_state("")
	local function connected(): boolean
		return boxes.now:get().cubicle.connected == true
	end
	ui.on_cleanup(function()
		token:set("")
	end)
	local function connect()
		local typed = string.match(token:peek(), "^%s*(.-)%s*$") or ""
		if typed == "" or busy:peek() then
			return
		end
		busy:set(true)
		refused:set("")
		boxes.set_token(typed):after(function()
			busy:set(false)
			token:set("")
		end, function(error: any)
			busy:set(false)
			refused:set(boxes.failure(error))
		end)
	end
	local function token_row(): Node
		return ds.Settings.Row {
			stacked = true,
			label = ui.t("settings.boxes.cubicle.token.label"),
			description = function(): string
				return boxes.now:get().cubicle.reason or word("cubicle.token.description")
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
						grow = 1,
						on_commit = connect,
					},
					ds.Button {
						ui.t("settings.boxes.cubicle.token.connect"),
						busy = busy,
						disabled = function(): boolean
							return not string.find(token:get(), "%S")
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
				local label = boxes.now:get().cubicle.label
				return if label and label ~= "" then `{label} · cbk_••••••••` else "cbk_••••••••"
			end,
			control = ds.Button {
				ui.t("settings.boxes.cubicle.token.remove"),
				size = "sm",
				tone = "secondary",
				on_click = function()
					removing_token:set(true)
				end,
			},
		}
	end
	return search.anchor(
		"boxes-cubicle",
		ds.Settings.Section {
			title = "Cubicle",
			description = ui.t("settings.boxes.cubicle.description"),
			ds.Settings.Group {
				ui.presence(function(): string
					return if connected() then "connected" else "token"
				end, function(which: string): Node
					return if which == "connected" then connected_row() else token_row()
				end, { w_full = true }),
				ds.Settings.Row {
					label = ui.t("settings.boxes.logins.label"),
					description = ui.t("settings.boxes.logins.description"),
					control = ds.Switch { value = chosen.carryLoginsToCubicle, label = ui.t("settings.boxes.logins.label"), on_change = save },
				},
			},
		}
	)
end

-- What is asked about and whether its chat goes with it, as it stood when the dialog opened: neither changes under the person's hand.
local deleting = ui.state("settings_boxes_deleting", nil :: { box: boxes.Box, chat: string?, name: string, unowned: boolean }?)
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

local function box_row(_b: boxes.Box, _i: number, now: State<boxes.Box>): Node
	local function box(): boxes.Box
		return now:get()
	end
	local function busy(): boolean
		local doing = boxes.doing:get()[box().deviceId]
		return doing ~= nil and doing.busy == true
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
				return if busy() or b.state == "creating" then "busy" elseif b.state == "running" then "stop" else "start"
			end, function(which: string): Node
				if which == "busy" then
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
				disabled = busy,
				on_click = function()
					local b = now:peek()
					local chat = goes_with(b)
					deleting:set { box = b, chat = chat, name = M.owner(b), unowned = chat == nil and roster.agent(b.agentId) == nil }
					delete_open:set(true)
				end,
			},
		},
	}
end

local listed = ui.computed(function(): { boxes.Box }
	return boxes.now:get().boxes
end)

local function list_section(): Node
	return search.anchor(
		"boxes-list",
		ds.Settings.Section {
			title = ui.t("settings.boxes.list.title"),
			ds.Settings.Each(listed :: any, box_row, {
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

function M.view(): Node
	ui.effect(function()
		boxes.now:get()
		if not saving:get() then
			take_settings()
		end
	end)
	return ds.Settings.Page {
		title = ui.t("settings.boxes.title"),
		description = ui.t("settings.boxes.description"),
		ui.presence(function(): string
			local now = boxes.now:get()
			return if now.known then "ready" elseif now.outdated then "outdated" else "loading"
		end, function(shown: string): Node
			if shown == "outdated" then
				return ds.Settings.Group {
					ds.Settings.Row { icon = "box", label = ui.t("boxes.name.box"), description = ui.t("boxes.failure.outdated") },
				}
			end
			if shown == "loading" then
				return ui.column {
					id = "boxes-loading",
					w_full = true,
					label = ui.t("settings.boxes.loading"),
					role = "status",
					ds.Settings.Group { ds.SkeletonRow { trail = 72 }, ds.SkeletonRow { title = 110, line = 180, trail = 72 } },
				}
			end
			return ui.column {
				w_full = true,
				gap = "$space.6",
				here_section(),
				env_group(),
				cubicle_section(),
				list_section(),
			}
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
					boxes.remove_token():after(function() end, failed(word("cubicle.token.remove_failed")))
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
					return word("delete.body_unowned")
				end
				local key = if asked.chat then "delete.chat_body" else "delete.body"
				return word(if asked.box.state == "creating" then `{key}_empty` else key, { name = asked.name })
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
