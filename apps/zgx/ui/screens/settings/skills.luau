-- Settings → Skills: the person's own skills (those in their home folders: ~/.claude/skills, ~/.codex/skills, ~/.agents/skills and the like), kept the same on all their personal devices by the engine's SkillSync (account/skill_sync).
-- The page asks for the sync's status while it is open, every few seconds and right after each change, and stops once it closes: the engine sends no news of its own.
-- What it shows: this computer's switch; one line on how the sync stands, with Sync now; every skill under the folder it lives in, with where and when it last changed, and a menu to keep it on this device or bring back an earlier version; the skills deleted in the last 30 days, each with Restore.
-- Where the sync can't run (signed out, a team device, a Cloud machine, Wavex without an account) one sentence says why, and nothing else is offered.

local ds = require("@ds")
local Menu = require("@ds/menu")
local Icon = require("@ds/icon")
local locale = require("@ds/locale")
local toast = require("@ds/toast")
local sessions = require("@account/sessions")
local skill_sync = require("@account/skill_sync")
local search = require("@app/screens/settings/search")

local M = {}

M.ID = "skills"
M.TITLE = "Skills"
-- How often the open page asks again, in milliseconds.
M.POLL = 3000

search.index(M.ID, ui.t("settings.skills.title"), ui.t("settings.skills.terms"), {
	{ key = "skills-sync", title = ui.t("settings.skills.sync.label"), terms = ui.t("settings.skills.sync.terms") },
	{ key = "skills-list", title = ui.t("settings.skills.list.title"), terms = ui.t("settings.skills.list.terms") },
	{ key = "skills-removed", title = ui.t("settings.skills.removed.title"), terms = ui.t("settings.skills.removed.terms") },
})

local function word(key: string, args: { [string]: any }?): string
	return locale.s(`settings.skills.{key}`, args)
end

-- The last status the engine gave, and why it couldn't give one when it last failed to.
M.status = ui.state("settings_skills_status", nil :: skill_sync.Status?)
local failure = ui.state("settings_skills_failure", "")
-- What the person asked for that hasn't come back yet: "" for nothing, else the action (and the skill or version it is for).
local working = ui.state("settings_skills_working", "")
local clock = ui.state("settings_skills_clock", os.time())
local on = ui.state("settings_skills_on", true)

local versions_open = ui.state("settings_skills_versions_open", false)
local versions_for = ui.state("settings_skills_versions_for", nil :: { key: string, name: string }?)
local versions = ui.state("settings_skills_versions", { phase = "loading", list = {}, error = "" } :: { phase: string, list: { skill_sync.Version }, error: string })

-- Each request takes a number; only the newest one's status is shown, so a poll that was already under way can't undo what an action just changed.
local asked = 0
local polling = false

local function said(err: any): string
	local msg = if type(err) == "string" then err elseif type(err) == "table" or type(err) == "userdata" then err.message else nil
	return if type(msg) == "string" and msg ~= "" and #msg <= 240 then msg else word("failed")
end

local function took(s: any): boolean
	if type(s) ~= "table" or type(s.skills) ~= "table" then
		return false
	end
	ui.batch(function()
		M.status:set(s)
		failure:set("")
		clock:set(os.time())
		if working:peek() ~= "setEnabled" then
			on:set(s.enabled == true)
		end
	end)
	return true
end

local function ask(action: string, params: { [string]: any }?, done: ((s: any) -> ())?, fail: ((err: any) -> ())?)
	asked += 1
	local mine = asked
	skill_sync.call(action, params):after(function(s: any)
		if mine == asked then
			took(s)
		end
		if done then
			done(s)
		end
	end, function(err: any)
		if fail then
			fail(err)
		end
	end)
end

-- Asks for the status, unless an answer or a change is still on its way.
function M.refresh()
	if polling or working:peek() ~= "" or not skill_sync.here() then
		return
	end
	polling = true
	asked += 1
	local mine = asked
	skill_sync.call("status"):after(function(s: any)
		polling = false
		if mine == asked and not took(s) then
			failure:set(word("failed"))
		end
	end, function(err: any)
		polling = false
		if mine == asked then
			failure:set(said(err))
		end
	end)
end

local function act(what: string, action: string, params: { [string]: any }?, done: ((s: any) -> ())?, undo: (() -> ())?)
	if working:peek() ~= "" then
		return
	end
	working:set(what)
	ask(action, params, function(s: any)
		working:set("")
		if done then
			done(s)
		end
	end, function(err: any)
		working:set("")
		if undo then
			undo()
		end
		toast.show { title = word("couldnt"), body = said(err), tone = "danger" }
	end)
end

local function here_id(): string?
	return sessions.now:get().here
end

local function ago(ms: number?): string
	if type(ms) ~= "number" then
		return ""
	end
	return locale.ago(math.max(0, clock:get() - ms / 1000))
end

-- "Changed on laptop, 5 minutes ago", "Changed on this computer, …" or, with no device known, "Changed …".
local function where_when(prefix: string, at: number?, device: skill_sync.Device?): string
	if type(at) ~= "number" then
		return ""
	end
	if device and device.id == here_id() then
		return word(`{prefix}.here`, { ago = ago(at) })
	elseif device and type(device.name) == "string" and device.name ~= "" then
		return word(`{prefix}.on`, { device = device.name, ago = ago(at) })
	end
	return word(`{prefix}.plain`, { ago = ago(at) })
end

local TOOLS: { [string]: string } = {
	claude = "Claude Code",
	codex = "Codex",
	cursor = "Cursor",
	gemini = "Gemini CLI",
	opencode = "OpenCode",
	grok = "Grok",
	pi = "Pi",
	hermes = "Hermes",
}
function M.tool(root: string): string
	return TOOLS[root] or root
end

local DETAILS = {
	tooLarge = true,
	tooManyFiles = true,
	link = true,
	unreadable = true,
	toolMissing = true,
	offline = true,
	quota = true,
	failed = true,
}

-- Why a skill isn't synced or is waiting, in the person's words; the engine's own sentence only for a failure it describes.
function M.detail(s: skill_sync.Skill): string?
	local d = s.detail
	if s.state == "error" and type(s.message) == "string" and s.message ~= "" then
		return s.message
	end
	if type(d) ~= "string" or not DETAILS[d] then
		return if s.state == "error" then word("detail.failed") else nil
	end
	if d == "link" and s.state == "waiting" then
		return word("detail.linkWaiting")
	end
	return word(`detail.{d}`, { tool = M.tool(s.root) })
end

type Mark = { icon: string, ink: string }
local MARKS: { [string]: Mark } = {
	synced = { icon = "check-circle", ink = "$text.tertiary" },
	uploading = { icon = "upload-minimalistic", ink = "$text.secondary" },
	downloading = { icon = "download", ink = "$text.secondary" },
	waiting = { icon = "clock-circle", ink = "$text.tertiary" },
	localOnly = { icon = "laptop", ink = "$text.tertiary" },
	skipped = { icon = "minus", ink = "$wavex.tone.warning.ink" },
	error = { icon = "danger-triangle", ink = "$wavex.tone.danger.ink" },
}
local function mark(state: string): Mark
	return MARKS[state] or MARKS.waiting
end

-- A skill's state as a glyph and a word, never a colour alone.
local function StateMark(skill: () -> skill_sync.Skill): Node
	return ui.row {
		gap = "$space.1",
		items = "center",
		shrink = 0,
		color = function(): string
			return mark(skill().state).ink
		end,
		Icon {
			name = function(): any
				return mark(skill().state).icon
			end,
			size = 14,
		},
		ui.text {
			function(): string
				return word(`state.{skill().state}`)
			end,
			text_size = "$font.size.sm",
			line_height = "$font.line.sm",
			literal = true,
		},
	}
end

local function size_text(bytes: number?): string?
	if type(bytes) ~= "number" then
		return nil
	end
	if bytes < 1024 then
		return `{bytes} B`
	elseif bytes < 1024 * 1024 then
		return `{math.max(1, math.floor(bytes / 1024 + 0.5))} KB`
	end
	return string.format("%.1f MB", bytes / (1024 * 1024))
end

local function open_versions(s: skill_sync.Skill)
	local key = s.key
	ui.batch(function()
		versions_for:set({ key = key, name = s.name })
		versions:set({ phase = "loading", list = {}, error = "" })
		versions_open:set(true)
	end)
	skill_sync.call("versions", { key = key }):after(function(found: any)
		local f = versions_for:peek()
		if not f or f.key ~= key then
			return
		end
		local list = if type(found) == "table" and type(found.versions) == "table" then found.versions else {}
		versions:set({ phase = "ready", list = list, error = "" })
	end, function(err: any)
		local f = versions_for:peek()
		if f and f.key == key then
			versions:set({ phase = "failed", list = {}, error = said(err) })
		end
	end)
end
M.open_versions = open_versions

-- Whether this computer syncs its skills: off, the rows say nothing of sync.
local function syncing(): boolean
	local s = M.status:get()
	return s ~= nil and s.enabled == true
end

local function skill_row(_s: skill_sync.Skill, _i: number, now: State<skill_sync.Skill>): Node
	local key = now:peek().key
	local menu_open = ui.use_state(false)
	local function skill(): skill_sync.Skill
		return now:get()
	end
	local local_only = ui.computed(function(): boolean
		return now:get().state == "localOnly"
	end)
	local more = ds.IconButton {
		icon = "more-horizontal",
		label = ui.t("settings.skills.menu.more_for", { name = now:peek().name }),
		size = "md",
		tone = "quiet",
		on_click = function()
			menu_open:set(not menu_open:peek())
		end,
	}
	local menu = ui.menu(Menu.panel {
		open = menu_open,
		anchor = more,
		placement = { side = "bottom", align = "end", offset = 4 },
		w = 248,
		Menu.Group {
			Menu.Row {
				icon = "laptop",
				label = locale.s("settings.skills.menu.local_only"),
				description = locale.s("settings.skills.menu.local_only_hint"),
				checked = local_only,
				on_click = function()
					menu_open:set(false)
					local want = not local_only:peek()
					act(`local:{key}`, "setLocalOnly", { key = key, localOnly = want })
				end,
			},
			Menu.Row {
				icon = "restart",
				label = locale.s("settings.skills.menu.versions"),
				on_click = function()
					menu_open:set(false)
					open_versions(now:peek())
				end,
			},
		},
	})
	return ds.Settings.Row {
		label = function(): string
			return skill().name
		end,
		-- A second line only for a problem, and then its reason; with sync off, no sync states at all.
		description = function(): string
			local s = skill()
			if not syncing() or s.state == "error" then
				return ""
			end
			return M.detail(s) or ""
		end,
		-- A failure's own sentence wraps under the row, never cut short.
		detail = function(): string?
			local s = skill()
			return if syncing() and s.state == "error" then M.detail(s) else nil
		end,
		truncate = true,
		control = ui.row {
			gap = "$space.3",
			items = "center",
			-- Where and when it last changed, quiet on the right.
			ui.text {
				function(): string
					local s = skill()
					return where_when("changed", s.changedAt, s.changedOn)
				end,
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				color = "$text.tertiary",
				literal = true,
			},
			-- Synced is the usual state: only the others are said.
			ui.show(function(): boolean
				return syncing() and skill().state ~= "synced"
			end, StateMark(skill)),
			menu,
		},
	}
end

-- A deleted skill comes back as it last was: its newest saved version, which the engine needs named.
function M.restore_removed(key: string, name: string)
	if working:peek() ~= "" then
		return
	end
	local what = `restore:{key}`
	working:set(what)
	local function failed(err: any)
		working:set("")
		toast.show { title = word("couldnt"), body = said(err), tone = "danger" }
	end
	skill_sync.call("versions", { key = key }):after(function(found: any)
		local newest: skill_sync.Version? = nil
		for _, v in if type(found) == "table" and type(found.versions) == "table" then found.versions else {} do
			if newest == nil or (v.savedAt or 0) > (newest.savedAt or 0) then
				newest = v
			end
		end
		if not newest then
			failed(word("removed.gone"))
			return
		end
		working:set("")
		act(what, "restore", { key = key, version = newest.id }, function()
			toast.show { title = word("restored", { name = name }) }
		end)
	end, failed)
end

local function removed_row(_r: skill_sync.Removed, _i: number, now: State<skill_sync.Removed>): Node
	local key = now:peek().key
	local function folder(): string
		local r = now:get()
		local s = M.status:get()
		for _, k in if s then s.skills else {} do
			if k.root == r.root then
				return k.rootPath
			end
		end
		return r.root
	end
	return ds.Settings.Row {
		label = function(): string
			return now:get().name
		end,
		description = function(): string
			local r = now:get()
			local when = where_when("removed", r.removedAt, r.removedOn)
			return if when ~= "" then `{when} · {folder()}` else folder()
		end,
		truncate = true,
		control = ds.Button {
			ui.t("settings.skills.removed.restore"),
			label = function(): string
				return word("removed.restore_for", { name = now:get().name })
			end,
			size = "sm",
			tone = "secondary",
			disabled = function(): boolean
				return working:get() ~= ""
			end,
			on_click = function()
				M.restore_removed(key, now:peek().name)
			end,
		},
	}
end

type Group = { root: string, rootPath: string, skills: { skill_sync.Skill } }

local function groups_of(s: skill_sync.Status?): { Group }
	local out: { Group } = {}
	local at: { [string]: number } = {}
	for _, k in if s then s.skills else {} do
		local id = `{k.root}\0{k.rootPath}`
		local i = at[id]
		if not i then
			table.insert(out, { root = k.root, rootPath = k.rootPath, skills = {} })
			i = #out
			at[id] = i
		end
		table.insert(out[i].skills, k)
	end
	return out
end

local function group_section(_g: Group, _i: number, now: State<Group>): Node
	local list = ui.computed(function(): { skill_sync.Skill }
		return now:get().skills
	end)
	return ds.Settings.Section {
		title = now:peek().rootPath,
		ds.Settings.Each(list, skill_row, {
			key = function(s: skill_sync.Skill): string
				return s.key
			end,
		}),
	}
end

-- The one line on how the sync stands, and the glyph beside it.
function M.summary(s: skill_sync.Status?, broken: string, busy: string): { icon: string, label: string, description: string }
	if not s then
		return { icon = "refresh", label = word("status.checking"), description = "" }
	end
	local last = if type(s.lastSyncAt) == "number" then word("status.last", { ago = ago(s.lastSyncAt) }) else word("status.never")
	if broken ~= "" then
		return { icon = "danger-triangle", label = word("status.unreachable"), description = broken }
	elseif busy == "syncNow" then
		return { icon = "refresh", label = word("status.syncing"), description = last }
	end
	local errors = 0
	for _, k in s.skills do
		if k.state == "error" then
			errors += 1
		end
	end
	if (s.pending or 0) > 0 then
		return { icon = "refresh", label = word("status.pending", { n = s.pending }), description = last }
	elseif errors > 0 then
		return { icon = "danger-triangle", label = word("status.errors", { n = errors }), description = last }
	end
	return { icon = "check-circle", label = word("status.synced"), description = last }
end

local function kind(): string
	local s = M.status:get()
	if not s then
		return if failure:get() ~= "" then "failed" else "loading"
	end
	if not s.available then
		return "unavailable"
	end
	return "ready"
end

local REASONS = { signedOut = true, team = true, cloud = true, ["local"] = true }

local function sync_group(): Node
	local function summary(): { icon: string, label: string, description: string }
		return M.summary(M.status:get(), failure:get(), working:get())
	end
	return ds.Settings.Group {
		search.anchor("skills-sync", ds.Settings.Row {
			label = ui.t("settings.skills.sync.label"),
			tip = ui.t("settings.skills.sync.description"),
			control = ds.Switch {
				value = on,
				label = ui.t("settings.skills.sync.label"),
				on_change = function(want: boolean)
					if working:peek() ~= "" then
						on:set(not want)
						return
					end
					act("setEnabled", "setEnabled", { enabled = want }, nil, function()
						on:set(not want)
					end)
				end,
			},
		}),
		ui.div {
			id = "skills-status",
			w_full = true,
			live = "polite",
			-- Off, the switch above says it all: no status, nothing to sync now.
			ui.show(function(): boolean
				local s = M.status:get()
				return not (s and not s.enabled and failure:get() == "")
			end, ds.Settings.Row {
				label = function(): string
					return summary().label
				end,
				description = function(): string
					return summary().description
				end,
				-- The glyph alone, as the rows' icons are: no tile behind it.
				lead = ui.row {
					shrink = 0,
					items = "center",
					justify = "center",
					color = function(): string
						return if summary().icon == "danger-triangle" then "$wavex.tone.danger.ink" else "$text.secondary"
					end,
					Icon {
						name = function(): any
							return summary().icon
						end,
						size = 16,
					},
				},
				truncate = true,
				control = ds.Button {
					function(): string
						return word(if working:get() == "syncNow" then "syncing" else "sync_now")
					end,
					size = "sm",
					tone = "secondary",
					disabled = function(): boolean
						local s = M.status:get()
						return working:get() ~= "" or not s or not s.enabled
					end,
					on_click = function()
						local s = M.status:peek()
						if s and s.enabled then
							act("syncNow", "syncNow")
						end
					end,
				},
			}),
		},
	}
end

local function skills_section(): Node
	local groups = ui.computed(function(): { Group }
		return groups_of(M.status:get())
	end)
	local function none(): boolean
		local s = M.status:get()
		return s ~= nil and #s.skills == 0
	end
	return search.anchor("skills-list", ui.column {
		id = "skills-list",
		w_full = true,
		gap = "$space.6",
		ds.Settings.Section {
			title = ui.t("settings.skills.list.title"),
			description = ui.t("settings.skills.list.hint"),
			ui.show(none, ds.EmptyState {
				icon = "magic-stick",
				title = ui.t("settings.skills.empty.title"),
				body = ui.t("settings.skills.empty.body"),
				size = "sm",
			}),
		},
		ui.each(groups, group_section, {
			key = function(g: Group): string
				return `{g.root}\0{g.rootPath}`
			end,
			w_full = true,
			gap = "$space.6",
		}),
	})
end

local function removed_section(): Node
	local list = ui.computed(function(): { skill_sync.Removed }
		local s = M.status:get()
		return if s and type(s.removed) == "table" then s.removed else {}
	end)
	return ui.show(function(): boolean
		return #list:get() > 0
	end, search.anchor("skills-removed", ui.column {
		id = "skills-removed",
		w_full = true,
		ds.Settings.Section {
			title = ui.t("settings.skills.removed.title"),
			description = ui.t("settings.skills.removed.hint"),
			ds.Settings.Each(list, removed_row, {
				key = function(r: skill_sync.Removed): string
					return r.key
				end,
			}),
		},
	}))
end

local function version_row(_v: skill_sync.Version, _i: number, now: State<skill_sync.Version>): Node
	local function where(): string
		local v = now:get()
		local parts: { string } = {}
		local device = v.savedOn
		if device and device.id == here_id() then
			table.insert(parts, word("versions.here"))
		elseif device and type(device.name) == "string" and device.name ~= "" then
			table.insert(parts, word("versions.on", { device = device.name }))
		end
		local size = size_text(v.size)
		if size then
			table.insert(parts, size)
		end
		if type(v.files) == "number" then
			table.insert(parts, word("versions.files", { n = v.files }))
		end
		return table.concat(parts, " · ")
	end
	return ds.Settings.Row {
		label = function(): string
			local v = now:get()
			return if type(v.savedAt) == "number" then `{locale.exact(v.savedAt / 1000)} · {ago(v.savedAt)}` else word("versions.unknown")
		end,
		description = where,
		badge = ui.show(function(): boolean
			return now:get().current == true
		end, ds.Badge { ui.t("settings.skills.versions.current"), size = "sm" }),
		truncate = true,
		control = ui.show(function(): boolean
			return now:get().current ~= true
		end, ds.Button {
			ui.t("settings.skills.versions.restore"),
			size = "sm",
			tone = "secondary",
			disabled = function(): boolean
				return working:get() ~= ""
			end,
			on_click = function()
				local f = versions_for:peek()
				local id = now:peek().id
				if not f then
					return
				end
				act(`version:{id}`, "restore", { key = f.key, version = id }, function()
					toast.show { title = word("restored", { name = f.name }) }
					local skill: any = { key = f.key, name = f.name }
					open_versions(skill)
				end)
			end,
		}),
	}
end

local function versions_body(): Node
	local list = ui.computed(function(): { skill_sync.Version }
		return versions:get().list
	end)
	return ui.column {
		id = "skills-versions",
		w_full = true,
		ui.presence(function(): string
			local v = versions:get()
			if v.phase == "ready" then
				return if #v.list > 0 then "list" else "none"
			end
			return v.phase
		end, function(shown: string): Node
			if shown == "loading" then
				return ui.column {
					w_full = true,
					label = ui.t("common.loading"),
					live = "polite",
					ds.Settings.Group { ds.SkeletonRow { title = 140, line = 180, trail = 64 }, ds.SkeletonRow { title = 140, line = 180, trail = 64 } },
				}
			elseif shown == "failed" then
				return ds.Callout {
					tone = "danger",
					title = ui.t("settings.skills.versions.failed") :: any,
					body = function(): string
						return versions:get().error
					end,
				}
			elseif shown == "none" then
				return ds.Text { ui.t("settings.skills.versions.none"), style = "caption", tone = "tertiary", wrap = true }
			end
			return ds.Settings.Each(list, version_row, {
				key = function(v: skill_sync.Version): string
					return tostring(v.id)
				end,
			})
		end, { w_full = true }),
	}
end

function M.view(): Node
	ui.on_mount(function()
		M.refresh()
	end)
	ui.every(M.POLL, function()
		M.refresh()
		return true
	end)
	-- The device ID comes from the engine a moment after launch: ask once it is known.
	ui.effect(function()
		if here_id() and M.status:peek() == nil then
			M.refresh()
		end
	end)
	return ui.column {
		w_full = true,
		items = "center",
		ds.Settings.Page {
			title = ui.t("settings.skills.title"),
			ui.presence(kind, function(shown: string): Node
				if shown == "loading" then
					return ui.column {
						w_full = true,
						label = ui.t("common.loading"),
						live = "polite",
						ds.Settings.Group { ds.SkeletonRow { trail = 40 }, ds.SkeletonRow { title = 110, line = 180, trail = 72 } },
					}
				elseif shown == "failed" then
					return ds.Callout {
						tone = "danger",
						title = ui.t("settings.skills.failed_title") :: any,
						body = function(): string
							return failure:get()
						end,
						action = { label = ui.t("common.retry") :: any, on_click = M.refresh },
					}
				elseif shown == "unavailable" then
					return ui.column {
						id = "skills-unavailable",
						w_full = true,
						ds.Callout {
							tone = "neutral",
							title = ui.t("settings.skills.unavailable.title") :: any,
							body = function(): string
								local s = M.status:get()
								local reason = if s and type(s.reason) == "string" and REASONS[s.reason] then s.reason else "other"
								return word(`unavailable.{reason}`)
							end,
						},
					}
				end
				return ui.column {
					w_full = true,
					gap = "$space.6",
					sync_group(),
					skills_section(),
					removed_section(),
				}
			end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" }),
		},
		ds.Dialog {
			open = versions_open,
			size = "md",
			title = function(): string
				local f = versions_for:get()
				return word("versions.title", { name = if f then f.name else "" })
			end,
			body = ui.t("settings.skills.versions.body"),
			cancel = ui.t("settings.skills.versions.done"),
			build = versions_body,
		},
	}
end

return M
