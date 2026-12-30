-- A project's worktree environment, beside its actions: which ignored files each fresh
-- worktree gets, and what starts there before the agent does. Shown only where the
-- project's computer prepares worktrees (`worktree-environment-v1`).

local ds = require("@ds")
local locale = require("@ds/locale")
local PanelHome = require("@ds/panel_home")
local control = require("@ds/control")
local git = require("@ds/git")
local env = require("@account/environment")

local M = {}

export type Context = { space: string, device: string, slot: string, box: string? }
type File = { path: string, bytes: number?, on: boolean, own: boolean }
type Entry = { key: string, id: string? }

local open = ui.state("panel_environment_open", false)
local for_slot = ui.state("panel_environment_for", nil :: Context?)
-- loading | ready | failed
local phase = ui.state("panel_environment_phase", "loading")
local why = ui.state("panel_environment_why", "")
-- Whether what couldn't be read never will be here: this computer's Wavex is too old. Then there is nothing to try again or save.
local too_old = ui.state("panel_environment_too_old", false)
-- The commands folded out, by key: one just added, or opened by hand.
local unfolded = ui.state("panel_environment_unfolded", {} :: { [string]: boolean })
-- loading | ready | failed
local looked = ui.state("panel_environment_looked", "loading")
local files = ui.state("panel_environment_files", {} :: { File })
local entries = ui.state("panel_environment_entries", {} :: { Entry })
local wait = ui.state("panel_environment_wait", true)
local minutes = ui.state("panel_environment_minutes", 5)
local adding = ui.state("panel_environment_adding", "")
local add_wrong = ui.state("panel_environment_add_wrong", "")
local saving = ui.state("panel_environment_saving", false)
local problem = ui.state("panel_environment_problem", nil :: string?)
local tried = ui.state("panel_environment_tried", false)
-- What each project's environment holds, for the row's summary: false where it can't be read.
local known = ui.state("panel_environment_known", {} :: { [string]: any })

local next_key = 0
type Fields = { title: State<string>, command: State<string>, kind: State<string>, port: State<string>, text: State<string> }
local made: { [string]: Fields } = {}

-- The states one startup entry is edited in.
local function fields_of(key: string): Fields
	local f = made[key]
	if not f then
		f = {
			title = ui.state(`panel_environment_{key}_title`, ""),
			command = ui.state(`panel_environment_{key}_command`, ""),
			kind = ui.state(`panel_environment_{key}_kind`, "exit"),
			port = ui.state(`panel_environment_{key}_port`, ""),
			text = ui.state(`panel_environment_{key}_text`, ""),
		}
		made[key] = f
	end
	return f :: Fields
end

local function new_entry(s: env.Startup?): Entry
	next_key += 1
	local key = `e{next_key}`
	local f = fields_of(key)
	f.title:set(if s then s.title or "" else "")
	f.command:set(if s then s.command or "" else "")
	local ready = if s and s.ready then s.ready else { kind = "exit" }
	f.kind:set(ready.kind or "exit")
	f.port:set(if ready.port then tostring(ready.port) else "")
	f.text:set(ready.text or "")
	return { key = key, id = if s then s.id else nil }
end

local function why_words(err: any): string
	local said = if type(err) == "table" and err.message then tostring(err.message) else tostring(err)
	if said == "unsupported" then
		return locale.s("panel.environment.update")
	elseif said == "offline" then
		return locale.s("panel.environment.offline")
	end
	return said
end

-- The files offered: the project's ignored .env files, then what the person added.
local function merge_files(copy: { string }, suggested: { env.Suggestion })
	local list: { File } = {}
	local seen: { [string]: boolean } = {}
	for _, s in suggested do
		table.insert(list, { path = s.path, bytes = s.bytes, on = table.find(copy, s.path) ~= nil, own = false })
		seen[s.path] = true
	end
	for _, p in copy do
		if not seen[p] then
			table.insert(list, { path = p, on = true, own = true })
			seen[p] = true
		end
	end
	files:set(list)
end

-- Each reading is numbered: answers to an earlier one, for a project since left, are dropped.
local reading = 0

local function read(c: Context)
	reading += 1
	local mine = reading
	local function stale(): boolean
		return mine ~= reading
	end
	phase:set("loading")
	too_old:set(false)
	looked:set("loading")
	local copy: { string } = {}
	local suggested: { env.Suggestion }? = nil
	local got = false
	env.get(c.space, c.device):after(function(e: env.Environment)
		if stale() then
			return
		end
		got = true
		copy = e.copy or {}
		local list: { Entry } = {}
		for _, s in e.startup or {} do
			table.insert(list, new_entry(s))
		end
		entries:set(list)
		wait:set(e.waitForReady ~= false)
		minutes:set(math.clamp(math.floor((e.timeoutSeconds or env.DEFAULT_TIMEOUT) / 60 + 0.5), 1, 60))
		merge_files(copy, suggested or {})
		phase:set("ready")
		known:set_key(c.slot, e)
	end, function(err: any)
		if stale() then
			return
		end
		why:set(why_words(err))
		local said = if type(err) == "table" and err.message then tostring(err.message) else tostring(err)
		too_old:set(said == "unsupported")
		phase:set("failed")
	end)
	env.suggest(c.space, c.device):after(function(r: any)
		if stale() then
			return
		end
		suggested = r.copy or {}
		looked:set("ready")
		if got then
			-- What was ticked while it looked stays ticked.
			local on: { string } = {}
			for _, f in files:peek() do
				if f.on then
					table.insert(on, f.path)
				end
			end
			merge_files(on, suggested :: { env.Suggestion })
		end
	end, function()
		if not stale() then
			looked:set("failed")
		end
	end)
end

function M.open(c: Context)
	for_slot:set(c)
	files:set({})
	entries:set({})
	unfolded:set({})
	adding:set("")
	add_wrong:set("")
	problem:set(nil)
	tried:set(false)
	saving:set(false)
	open:set(true)
	read(c)
end

-- What an entry lacks, as a key; nil when it is whole.
local function entry_wrong(e: Entry): string?
	local f = fields_of(e.key)
	if string.match(f.command:peek(), "^%s*$") then
		return "command"
	end
	local kind = f.kind:peek()
	if kind == "port" then
		local n = tonumber(f.port:peek())
		if not n or n < 1 or n > 65535 or n ~= math.floor(n) then
			return "port"
		end
	elseif kind == "output" and string.match(f.text:peek(), "^%s*$") then
		return "text"
	end
	return nil
end

local function trim(s: string): string
	return (string.gsub(s, "^%s*(.-)%s*$", "%1"))
end

-- What is sent: only what the dialog shows, tidied.
function M.asked(): env.Environment
	local copy: { string } = {}
	for _, f in files:peek() do
		if f.on then
			table.insert(copy, f.path)
		end
	end
	local startup: { env.Startup } = {}
	for _, e in entries:peek() do
		local f = fields_of(e.key)
		local command = trim(f.command:peek())
		local kind = f.kind:peek()
		local ready: env.Ready = { kind = kind }
		if kind == "port" then
			ready.port = tonumber(f.port:peek())
		elseif kind == "output" then
			ready.text = trim(f.text:peek())
		end
		local title = trim(f.title:peek())
		table.insert(startup, {
			id = e.id,
			title = if title ~= "" then title else command,
			command = command,
			ready = ready,
		})
	end
	return { copy = copy, startup = startup, waitForReady = wait:peek(), timeoutSeconds = minutes:peek() * 60 }
end

local function save()
	local c = for_slot:peek()
	if not c or saving:peek() or phase:peek() ~= "ready" then
		return
	end
	tried:set(true)
	for _, e in entries:peek() do
		if entry_wrong(e) then
			return
		end
	end
	saving:set(true)
	problem:set(nil)
	local asked = M.asked()
	env.set(c.space, c.device, asked):after(function(e: any)
		saving:set(false)
		known:set_key(c.slot, if type(e) == "table" then e else asked)
		open:set(false)
	end, function(err: any)
		saving:set(false)
		problem:set(why_words(err))
	end)
end

local function add_path()
	local path = trim(adding:peek())
	path = (string.gsub(path, "\\", "/"))
	local wrong = env.path_wrong(path)
	if wrong then
		add_wrong:set(locale.s(`panel.environment.path_{wrong}`))
		return
	end
	local list = table.clone(files:peek())
	for i, f in list do
		if f.path == path then
			list[i] = table.clone(f)
			list[i].on = true
			files:set(list)
			adding:set("")
			add_wrong:set("")
			return
		end
	end
	if #list >= env.MAX_FILES then
		add_wrong:set(locale.s("panel.environment.path_many", { n = env.MAX_FILES }))
		return
	end
	table.insert(list, { path = path, on = true, own = true })
	files:set(list)
	adding:set("")
	add_wrong:set("")
end

-- A part of the dialog: its name, set apart from the fields' own labels.
local function group_title(text: any): Node
	return ds.Text { text, style = "body", weight = "$font.weight.medium", role = "heading" }
end

local function file_row(f: File, i: number): Node
	local on = ui.state(`panel_environment_file_{f.path}`, f.on)
	on:set(f.on)
	return ui.row {
		w_full = true,
		items = "center",
		gap = "$space.3",
		h = 28,
		ds.Checkbox {
			value = on,
			label = f.path,
			on_change = function(v: boolean)
				local list = table.clone(files:peek())
				if list[i] and list[i].path == f.path then
					list[i] = table.clone(list[i])
					list[i].on = v
					files:set(list)
				end
			end,
		},
		ui.div { grow = 1 },
		ds.Text {
			if f.own then locale.s("panel.environment.added") else env.size_words(f.bytes),
			style = "caption",
			tone = "tertiary",
			literal = true,
		},
	}
end

local function files_part(): Node
	return ui.column {
		id = "panel-environment-files",
		w_full = true,
		gap = "$space.2",
		group_title(locale.t("panel.environment.files")),
		-- Said before anything is ticked: these files stay here, and what never happens to them.
		ds.Text { locale.t("panel.environment.private"), id = "panel-environment-private", style = "caption", tone = "secondary", wrap = true, w_full = true },
		ui.presence(function(): string
			local n = #files:get()
			local l = looked:get()
			if n > 0 then
				return `list:{n}`
			end
			return l
		end, function(shown: string): Node
			if shown == "loading" then
				return ds.Text { locale.t("panel.environment.looking"), style = "caption", tone = "tertiary" }
			elseif shown == "failed" then
				return ds.Text { locale.t("panel.environment.look_failed"), style = "caption", tone = "tertiary", wrap = true }
			elseif shown == "ready" then
				return ds.Text { locale.t("panel.environment.none_found"), style = "caption", tone = "tertiary", wrap = true }
			end
			local rows: { Node } = {}
			for i, f in files:peek() do
				table.insert(rows, file_row(f, i))
			end
			return ui.column { id = "panel-environment-file-list", w_full = true, role = "group", label = locale.t("panel.environment.files"), table.unpack(rows) }
		end, { w_full = true }),
		ui.row {
			w_full = true,
			gap = "$space.2",
			items = "start",
			ds.TextField {
				value = adding,
				name = locale.t("panel.environment.add_path"),
				placeholder = locale.t("panel.environment.add_placeholder"),
				grow = 1,
				error = function(): string?
					local w = add_wrong:get()
					return if w ~= "" then w else nil
				end,
				on_commit = function()
					add_path()
				end,
			},
			ds.Button { locale.t("panel.environment.add"), tone = "secondary", on_click = add_path },
		},
	}
end

-- Name, when ready, and port or line: three to a line across the large dialog's content (518 inside its edge), two gaps between.
local THIRD = 167

local READY_KEYS = { exit = "ready_exit", port = "ready_port", output = "ready_output", none = "ready_none" }

-- How a command counts as ready, in a few words: "finishes", "port 5432", "prints 'ready in'".
local function ready_words(f: Fields): string
	local kind = f.kind:get()
	if kind == "port" then
		return locale.s("panel.environment.sum_port", { port = trim(f.port:get()) })
	elseif kind == "output" then
		return locale.s("panel.environment.sum_output", { text = trim(f.text:get()) })
	elseif kind == "none" then
		return locale.s("panel.environment.sum_none")
	end
	return locale.s("panel.environment.sum_exit")
end

local function entry_part(e: Entry, n: number): Node
	local f = fields_of(e.key)
	local function wrong(what: string): () -> string?
		return function(): string?
			if not tried:get() then
				return nil
			end
			f.command:get()
			f.port:get()
			f.text:get()
			f.kind:get()
			return if entry_wrong(e) == what then locale.s(`panel.environment.wrong_{what}`) else nil
		end
	end
	-- Open while folded out by hand or just added, and while it lacks something after a save was tried.
	local function is_open(): boolean
		if unfolded:get()[e.key] then
			return true
		end
		if tried:get() then
			f.command:get()
			f.port:get()
			f.text:get()
			f.kind:get()
			return entry_wrong(e) ~= nil
		end
		return false
	end
	local options = {}
	for _, k in env.READY do
		table.insert(options, { value = k, label = locale.t(`panel.environment.{READY_KEYS[k]}`) })
	end
	local function name(): string
		local t, c = trim(f.title:get()), trim(f.command:get())
		return if t ~= "" then t elseif c ~= "" then c else locale.s("panel.environment.command_n", { n = n })
	end
	-- One line: its name, the command muted in mono, how it counts as ready; a press folds its fields out. The remove button ends on the dialog's right edge.
	local head = ui.row {
		w_full = true,
		gap = "$space.2",
		items = "center",
		ui.button {
			id = `panel-environment-entry-{n}-fold`,
			grow = 1,
			min_w = 0,
			h = "$control.height",
			gap = "$space.2",
			items = "center",
			px = 0,
			rounded = "$radius.md",
			bg = "transparent",
			hover = { bg = "transparent", color = "$text.primary" },
			cursor = "pointer",
			focus = control.ring,
			label = name,
			expanded = is_open,
			on_click = function()
				unfolded:set_key({ e.key }, if is_open() then nil else true)
			end,
			git.chevron(function(): number
				return git.fold_angle(is_open())
			end),
			ui.text { name, literal = true, truncate = true, shrink = 0, max_w = THIRD, text_size = "$font.size.md", color = "$text.primary" },
			ui.text {
				function(): string
					return trim(f.command:get())
				end,
				literal = true,
				truncate = true,
				grow = 1,
				min_w = 0,
				font = "$font.mono",
				text_size = "$font.size.sm",
				color = "$text.tertiary",
			},
			ui.text { function(): string
				return ready_words(f)
			end, literal = true, shrink = 0, text_size = "$font.size.sm", color = "$text.secondary" },
		},
		ds.IconButton {
			icon = "close",
			tone = "quiet",
			label = locale.s("panel.environment.remove_command", { n = n }),
			tooltip = locale.s("panel.environment.remove_command", { n = n }),
			on_click = function()
				local list = table.clone(entries:peek())
				for i, x in list do
					if x.key == e.key then
						table.remove(list, i)
						break
					end
				end
				entries:set(list)
			end,
		},
	}
	return ui.column {
		id = `panel-environment-entry-{n}`,
		w_full = true,
		gap = "$space.3",
		role = "group",
		label = locale.t("panel.environment.command_n", { n = n }),
		head,
		ui.show(is_open, function(): Node
			return ui.column {
				id = `panel-environment-entry-{n}-fields`,
				w_full = true,
				gap = "$space.4",
				pb = "$space.2",
				ds.TextArea {
					value = f.command,
					label = locale.t("panel.environment.command"),
					placeholder = locale.t("panel.environment.command_placeholder"),
					rows = 1,
					max_rows = 4,
					w_full = true,
					mono = true,
					error = wrong("command"),
				},
				-- One line, never wrapped: the third field is the port or the line waited for, or nothing.
				ui.row {
					w_full = true,
					gap = "$space.2",
					items = "start",
					ds.TextField {
						value = f.title,
						label = locale.t("panel.environment.title"),
						placeholder = locale.t("panel.environment.title_placeholder"),
						w = THIRD,
					},
					ds.Select { value = f.kind, label = locale.t("panel.environment.ready"), options = options, w = THIRD },
					ui.presence(function(): string
						return f.kind:get()
					end, function(kind: string): Node
						if kind == "port" then
							return ds.TextField {
								value = f.port,
								label = locale.t("panel.environment.port"),
								placeholder = "3000",
								inputmode = "numeric",
								w = THIRD,
								error = wrong("port"),
							}
						elseif kind == "output" then
							return ds.TextField {
								value = f.text,
								label = locale.t("panel.environment.output"),
								placeholder = locale.t("panel.environment.output_placeholder"),
								w = THIRD,
								error = wrong("text"),
							}
						end
						return ui.div {}
					end, { shrink = 0 }),
				},
			}
		end),
	}
end

local function startup_part(): Node
	return ui.column {
		id = "panel-environment-startup",
		w_full = true,
		gap = "$space.2",
		role = "group",
		label = locale.t("panel.environment.startup"),
		-- How they run is read out, not shown: in order, a terminal each, stopping with the chat.
		description = locale.s("panel.environment.startup_hint"),
		group_title(locale.t("panel.environment.startup")),
		-- The commands and the button that adds one are one column: with none yet, no empty row takes a gap.
		ui.presence(function(): string
			local keys = {}
			for _, e in entries:get() do
				table.insert(keys, e.key)
			end
			return table.concat(keys, ",")
		end, function(): Node
			local rows: { Node } = {}
			local list = entries:peek()
			for i, e in list do
				table.insert(rows, entry_part(e, i))
			end
			if #list < env.MAX_STARTUP then
				table.insert(rows, ui.row {
					w_full = true,
					pt = if #list > 0 then "$space.2" else nil,
					ds.Button {
						locale.t("panel.environment.add_command"),
						tone = "secondary",
						size = "sm",
						on_click = function()
							local added = new_entry(nil)
							unfolded:set_key({ added.key }, true)
							entries:push(added)
						end,
					},
				})
			end
			return ui.column { w_full = true, gap = "$space.1", table.unpack(rows) }
		end, { w_full = true }),
	}
end

-- Waiting, and while it waits, for how long at most: one line, the limit at its right end.
local function wait_part(): Node
	return ui.row {
		id = "panel-environment-wait",
		w_full = true,
		h = "$control.height",
		gap = "$space.3",
		items = "center",
		ds.Checkbox {
			value = wait,
			label = locale.t("panel.environment.wait"),
		},
		ui.div { grow = 1 },
		ui.show(function(): boolean
			return wait:get()
		end, function(): Node
			return ui.row {
				gap = "$space.2",
				items = "center",
				shrink = 0,
				ds.Text { locale.t("panel.environment.timeout"), style = "caption", tone = "secondary", aria_hidden = true },
				ds.NumberStepper {
					value = minutes,
					min = 1,
					max = 60,
					name = locale.t("panel.environment.timeout"),
					unit = locale.t("panel.environment.minutes"),
				},
			}
		end),
	}
end

-- The dialog as it stands: editing, unreadable for now (try again), or never readable here (only close).
local function dialog(kind: string): Node
	local editing = kind == "edit"
	return ds.Dialog {
		open = open,
		title = locale.t("panel.environment.title_dialog") :: any,
		size = "lg",
		cancel = if editing then nil else locale.t("common.close") :: any,
		confirm = if not editing
			then nil
			else {
				label = function(): string
					return locale.s(if saving:get() then "panel.environment.saving" else "common.save")
				end,
				keep_open = true,
				busy = function(): boolean
					return saving:get()
				end,
				on_click = save,
			},
		ui.column {
			id = "panel-environment",
			w_full = true,
			gap = "$space.4",
			ui.presence(function(): string
				return phase:get()
			end, function(p: string): Node
				if p == "loading" then
					return ui.column {
						w_full = true,
						gap = "$space.3",
						label = locale.t("common.loading"),
						live = "polite",
						ds.SkeletonRow { title = 140, line = 220 },
						ds.SkeletonRow { title = 180, line = 160 },
					}
				elseif p == "failed" then
					-- What went wrong and what to do, plainly: no box in the dialog.
					return ui.column {
						id = "panel-environment-unread",
						w_full = true,
						gap = "$space.1",
						items = "start",
						role = "alert",
						ds.Text { locale.t("panel.environment.unread"), style = "body", weight = "$font.weight.medium" },
						ds.Text { function(): string
							return why:get()
						end, style = "caption", tone = "secondary", wrap = true, literal = true },
						if kind == "old"
							then nil
							else ui.div {
								pt = "$space.2",
								ds.Button {
									locale.t("panel.environment.retry"),
									tone = "secondary",
									size = "sm",
									on_click = function()
										local c = for_slot:peek()
										if c then
											read(c)
										end
									end,
								},
							},
					}
				end
				return ui.column {
					w_full = true,
					gap = "$space.5",
					files_part(),
					startup_part(),
					wait_part(),
				}
			end, { w_full = true }),
			ui.show(function(): boolean
				return problem:get() ~= nil
			end, ds.Text {
				function(): string
					return problem:get() or ""
				end,
				id = "panel-environment-problem",
				style = "caption",
				tone = "danger",
				wrap = true,
				literal = true,
			}),
		},
	}
end

-- "2 files · 1 command", or that nothing is set up yet.
function M.summary(e: any): string
	if type(e) ~= "table" then
		return ""
	end
	local nf, nc = #(e.copy or {}), #(e.startup or {})
	if nf == 0 and nc == 0 then
		return locale.s("panel.environment.summary_none")
	end
	local parts: { string } = {}
	if nf > 0 then
		table.insert(parts, locale.s(if nf == 1 then "panel.environment.files_one" else "panel.environment.files_n", { n = nf }))
	end
	if nc > 0 then
		table.insert(parts, locale.s(if nc == 1 then "panel.environment.commands_one" else "panel.environment.commands_n", { n = nc }))
	end
	return table.concat(parts, " · ")
end

-- The row under a project's actions. `context` is the panel's own: the project, and the computer keeping it.
function M.Row(props: { context: () -> Context? }): Node
	ui.effect(function()
		local c = props.context()
		if not c or not env.can(c.device) or known:peek()[c.slot] ~= nil then
			return
		end
		known:set_key(c.slot, false)
		env.get(c.space, c.device):after(function(e: any)
			known:set_key(c.slot, e)
		end, function() end)
	end)
	return ui.show(function(): boolean
		local c = props.context()
		return c ~= nil and env.can(c.device)
	end, ui.column {
		w_full = true,
		PanelHome.Row {
			id = "panel-home-environment",
			icon = "tuning",
			label = locale.t("panel.environment.row"),
			tooltip = function(): string
				return locale.s("panel.environment.row_hint")
			end,
			trail = ds.Text {
				function(): string
					local c = props.context()
					return if c then M.summary(known:get()[c.slot]) else ""
				end,
				style = "caption",
				tone = "tertiary",
				literal = true,
				truncate = true,
			},
			on_click = function()
				local c = props.context()
				if c then
					M.open(c)
				end
			end,
		},
		-- Rebuilt only when what it offers changes: editing, or a reading that failed (for now, or for good).
		ui.div {
			hook = false,
			ui.presence(function(): string
				if phase:get() ~= "failed" then
					return "edit"
				end
				return if too_old:get() then "old" else "failed"
			end, dialog),
		},
	})
end

return M
