-- Settings → General → Pull requests: what a chat on this computer does with its pull request
-- unless it was told otherwise (pr_care.get_settings / set_settings), and whether an agent reviews
-- a project's pull requests by itself (reviews.get_settings / set_settings), VERTRAG-PR.md.
-- Shown only where this computer's Wavex has them (`pr-care-v1`); a chat's own choice stays in
-- its pull request line, and the same review choice stands on a pull request's page.

local ds = require("@ds")
local toast = require("@ds/toast")
local sessions = require("@account/sessions")
local search = require("@app/screens/settings/search")

local M = {}

-- The host actions, through one place so a fixture can answer them (ui/pr_care_stub.luau).
function M.call(name: string, arg: any?): any
	return ui.call(name, arg)
end

export type Reaction = "react" | "context" | "ignore"
export type Values = {
	default: string, -- "ask" | "always" | "off"
	reactions: { checks: string, reviews: string, conflicts: string },
	wake_limit: number,
}

-- "idle" until General was opened, then "loading", "ready", "failed", or "absent": this computer has none of it.
M.phase = ui.state("settings_pr_phase", "idle")
M.values = ui.state("settings_pr_values", nil :: Values?)
-- Each GitHub project's automatic review by id: "off" | "once" | "everyPush", or "loading" / "failed".
M.autos = ui.state("settings_pr_autos", {} :: { [string]: string })

local EVENTS = { "checks", "reviews", "conflicts" }
local REACTIONS = { react = true, context = true, ignore = true }
local DEFAULTS = { ask = true, always = true, off = true }
local AUTOS = { off = true, once = true, everyPush = true }
M.MAX_WAKES = 100

-- A refusal that says the host or its engine doesn't know these calls at all.
local function absent(why: any): boolean
	local text = string.lower(tostring(if type(why) == "table" and why.message then why.message else why))
	for _, word in { "no host action", "unknown", "not supported", "old_engine" } do
		if string.find(text, word, 1, true) then
			return true
		end
	end
	return false
end

local function here(): any
	for _, d in sessions.devices:get() do
		if d.here then
			return d
		end
	end
	return nil
end

-- What this computer said of itself: true, false, or nil while it didn't say.
local function advertised(): boolean?
	local d = here()
	if d == nil then
		return nil
	end
	local v = (d :: any).pr_care
	return if type(v) == "boolean" then v else nil
end

-- Whether the section stands: not where this computer lacks it, and not while it is unknown whether it has it.
function M.shown(): boolean
	if advertised() == false then
		return false
	end
	local p = M.phase:get()
	if p == "ready" or p == "failed" then
		return true
	end
	return p == "loading" and advertised() == true
end

-- Whether settings search finds its rows: once this computer said it has it, or it answered.
function M.searchable(): boolean
	if advertised() == false or M.phase:get() == "absent" then
		return false
	end
	return advertised() == true or M.phase:get() == "ready"
end

local function normal(v: any): Values?
	if type(v) ~= "table" then
		return nil
	end
	local reactions = if type(v.reactions) == "table" then v.reactions else {}
	local out = {
		default = if DEFAULTS[v.default] then v.default else "ask",
		reactions = {} :: any,
		wake_limit = if type(v.wake_limit) == "number" then math.clamp(math.floor(v.wake_limit), 1, M.MAX_WAKES) else 5,
	}
	for _, e in EVENTS do
		out.reactions[e] = if REACTIONS[reactions[e]] then reactions[e] else "react"
	end
	return out :: Values
end

local function couldnt_save()
	toast.show { title = ui.t("settings.engine.couldnt_save"):get(), body = ui.t("common.something_went_wrong"):get(), tone = "danger" }
end

function M.load()
	if advertised() == false then
		M.phase:set("absent")
		return
	end
	M.phase:set("loading")
	local asked, task = pcall(M.call, "pr_care.get_settings", {})
	if not asked then
		M.phase:set(if absent(task) then "absent" else "failed")
		return
	end
	task:after(function(v: any)
		local values = normal(v)
		if values then
			M.values:set(values)
			M.phase:set("ready")
		else
			M.phase:set("failed")
		end
	end, function(why: any)
		M.phase:set(if absent(why) then "absent" else "failed")
	end)
end

-- Writes `fields`, showing `next` at once; what was there (or `was`) comes back when it fails.
local function save(fields: { [string]: any }, next: Values, was: Values?)
	local before = was or M.values:peek()
	M.values:set(next)
	local asked, task = pcall(M.call, "pr_care.set_settings", fields)
	if not asked then
		M.values:set(before)
		couldnt_save()
		return
	end
	task:after(function(v: any)
		local said = normal(v)
		if said and type(v) == "table" and v.default ~= nil then
			M.values:set(said)
		end
	end, function()
		M.values:set(before)
		couldnt_save()
	end)
end

function M.set_default(value: string)
	local v = M.values:peek()
	if not v or v.default == value or not DEFAULTS[value] then
		return
	end
	local next = table.clone(v)
	next.default = value
	save({ default = value }, next)
end

function M.set_reaction(event: string, value: string)
	local v = M.values:peek()
	if not v or v.reactions[event] == value or not REACTIONS[value] then
		return
	end
	local next = table.clone(v)
	next.reactions = table.clone(v.reactions) :: any;
	(next.reactions :: any)[event] = value
	save({ reactions = { [event] = value } }, next)
end

local wake_timer: (() -> ())? = nil
local wake_was: Values? = nil
-- Each step of the stepper shows at once; what is written is where it came to rest.
function M.set_wake_limit(n: number)
	local v = M.values:peek()
	if not v then
		return
	end
	n = math.clamp(math.floor(n), 1, M.MAX_WAKES)
	wake_was = wake_was or v
	local shown = table.clone(v)
	shown.wake_limit = n
	M.values:set(shown)
	if wake_timer then
		wake_timer()
	end
	wake_timer = ui.after(400, function()
		wake_timer = nil
		local was = wake_was
		wake_was = nil
		local now = M.values:peek()
		if was and now and now.wake_limit == n and was.wake_limit ~= n then
			save({ wake_limit = n }, now, was)
		end
	end)
end

-- This computer's projects with a GitHub repository, by name.
function M.projects(): { sessions.Project }
	local me = sessions.here:get()
	local out: { sessions.Project } = {}
	for _, p in sessions.projects:get() do
		if p.device == me and type(p.github) == "string" and p.github ~= "" then
			table.insert(out, p)
		end
	end
	table.sort(out, function(a, b)
		return string.lower(a.name) < string.lower(b.name)
	end)
	return out
end

local function set_auto(id: string, value: string)
	M.autos:set_key(id, value)
end

function M.load_auto(id: string)
	set_auto(id, "loading")
	local asked, task = pcall(M.call, "reviews.get_settings", { project_id = id })
	if not asked then
		set_auto(id, "failed")
		return
	end
	task:after(function(v: any)
		set_auto(id, if type(v) == "table" and AUTOS[v.auto] then v.auto else "off")
	end, function()
		set_auto(id, "failed")
	end)
end

function M.set_auto(id: string, value: string)
	local before = M.autos:peek()[id]
	if before == value or not AUTOS[value] then
		return
	end
	set_auto(id, value)
	local asked, task = pcall(M.call, "reviews.set_settings", { project_id = id, auto = value })
	local function back()
		if M.autos:peek()[id] == value then
			set_auto(id, before or "off")
		end
		couldnt_save()
	end
	if not asked then
		back()
		return
	end
	task:after(function() end, back)
end

-- The search rows of the section, under General.
function M.rows(): { any }
	local section = ui.t("settings.pull_requests.title")
	return {
		{ key = "pr_new_chats", title = ui.t("settings.pull_requests.new_chats.label"), section = section, terms = ui.t("settings.pull_requests.new_chats.terms") },
		{ key = "pr_checks", title = ui.t("settings.pull_requests.event.checks"), section = section, terms = ui.t("settings.pull_requests.event.terms") },
		{ key = "pr_reviews", title = ui.t("settings.pull_requests.event.reviews"), section = section, terms = ui.t("settings.pull_requests.event.terms") },
		{ key = "pr_conflicts", title = ui.t("settings.pull_requests.event.conflicts"), section = section, terms = ui.t("settings.pull_requests.event.terms") },
		{ key = "pr_wakes", title = ui.t("settings.pull_requests.wakes.label"), section = section, terms = ui.t("settings.pull_requests.wakes.terms") },
		{ key = "pr_auto_review", title = ui.t("settings.pull_requests.auto.title"), section = section, terms = ui.t("settings.pull_requests.auto.terms") },
	}
end

-- A row, found by settings search under `key` when given.
local function row(key: string?, props: any): Node
	local r = ds.Settings.Row(props)
	return if key then search.anchor(key, r) else r
end

local function options(words: { { string } }): { any }
	local out: { any } = {}
	for _, w in words do
		table.insert(out, { value = w[1], label = ui.t(w[2]):get() })
	end
	return out
end

local function default_options(): { any }
	return options({
		{ "ask", "settings.pull_requests.new_chats.ask" },
		{ "always", "settings.pull_requests.new_chats.always" },
		{ "off", "settings.pull_requests.new_chats.off" },
	})
end

local function reaction_options(): { any }
	return options({
		{ "react", "settings.pull_requests.reaction.react" },
		{ "context", "settings.pull_requests.reaction.context" },
		{ "ignore", "settings.pull_requests.reaction.ignore" },
	})
end

local function auto_options(): { any }
	return options({
		{ "off", "settings.pull_requests.auto.off" },
		{ "once", "settings.pull_requests.auto.once" },
		{ "everyPush", "settings.pull_requests.auto.every_push" },
	})
end

-- A Select that follows a value the engine may change, and writes through `write`.
local function choice(name: Message, w: number, read: () -> string?, opts: () -> { any }, write: (v: string) -> ()): Node
	return ui.component(function(): Node
		local chosen = ui.use_state(read() or "")
		ui.effect(function()
			local v = read()
			if v and v ~= chosen:peek() then
				chosen:set(v)
			end
		end)
		return ds.Select {
			value = chosen,
			name = name,
			w = w,
			options = opts,
			on_change = write,
		}
	end)({})
end

local Wakes = ui.component(function(): Node
	local n = ui.use_state((M.values:peek() or { wake_limit = 5 }).wake_limit)
	ui.effect(function()
		local v = M.values:get()
		if v and v.wake_limit ~= n:peek() then
			n:set(v.wake_limit)
		end
	end)
	return ds.NumberStepper {
		value = n,
		min = 1,
		max = M.MAX_WAKES,
		name = ui.t("settings.pull_requests.wakes.label"),
		on_change = M.set_wake_limit,
	}
end)

local AutoRow = ui.component(function(props: { p: sessions.Project }): Node
	local p = props.p
	return ui.presence(function(): string
		local a = M.autos:get()[p.id]
		return if a == nil or a == "loading" then "loading" elseif a == "failed" then "failed" else "ready"
	end, function(key: string): Node
		local base = {
			label = p.name,
			description = p.github,
			private_description = true,
		}
		if key == "loading" then
			base.control = ds.ProgressRing { size = 16, tone = "neutral", label = ui.t("settings.pull_requests.auto.loading", { name = p.name }) }
		elseif key == "failed" then
			base.description = ui.t("settings.pull_requests.auto.failed"):get()
			base.private_description = false
			base.control = ds.Button {
				ui.t("settings.pull_requests.try_again"),
				tone = "secondary",
				size = "sm",
				label = ui.t("settings.pull_requests.auto.try_again_label", { name = p.name }),
				on_click = function()
					M.load_auto(p.id)
				end,
			}
		else
			base.control = choice(ui.t("settings.pull_requests.auto.name", { name = p.name }), 140, function(): string?
				local a = M.autos:get()[p.id]
				return if AUTOS[a] then a else nil
			end, auto_options, function(v: string)
				M.set_auto(p.id, v)
			end)
		end
		return row(nil, base)
	end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
end)

-- The projects' automatic review: each asked once it is listed.
local Autos = ui.component(function(): Node
	ui.effect(function()
		if M.phase:get() ~= "ready" then
			return
		end
		local known = M.autos:peek()
		for _, p in M.projects() do
			if known[p.id] == nil then
				M.load_auto(p.id)
			end
		end
	end)
	return ui.presence(function(): string
		local ids: { string } = {}
		for _, p in M.projects() do
			table.insert(ids, p.id)
		end
		return table.concat(ids, "|")
	end, function(key: string): Node
		if key == "" then
			return ds.Settings.Group {
				row(nil, {
					label = ui.t("settings.pull_requests.auto.none"),
					description = ui.t("settings.pull_requests.auto.none_body"),
				}),
			}
		end
		local rows: { Node } = {}
		for _, p in M.projects() do
			table.insert(rows, AutoRow { p = p })
		end
		return ds.Settings.Group(rows :: any)
	end, { w_full = true })
end)

-- The section, for General.
function M.Section(): Node
	local body = ui.presence(function(): string
		local p = M.phase:get()
		return if p == "ready" then "ready" elseif p == "failed" then "failed" else "loading"
	end, function(key: string): Node
		-- Pull requests' first part: its title and words, over `group`.
		local function first(group: Node): Node
			return ds.Settings.Section {
				title = ui.t("settings.pull_requests.title"),
				description = ui.t("settings.pull_requests.description"),
				group,
			}
		end
		if key == "loading" then
			return first(ds.Settings.Group {
				row(nil, {
					label = ui.t("settings.pull_requests.loading"),
					control = ds.ProgressRing { size = 16, tone = "neutral", label = ui.t("settings.pull_requests.loading") },
				}),
			})
		elseif key == "failed" then
			return first(ds.Settings.Group {
				row(nil, {
					label = ui.t("settings.pull_requests.failed"),
					description = ui.t("settings.pull_requests.failed_body"),
					control = ds.Button {
						ui.t("settings.pull_requests.try_again"),
						id = "settings-pr-retry",
						tone = "secondary",
						size = "sm",
						on_click = M.load,
					},
				}),
			})
		end
		local function reaction(event: string): Node
			return row(`pr_{event}`, {
				label = ui.t(`settings.pull_requests.event.{event}`),
				description = ui.t(`settings.pull_requests.event.{event}_when`),
				control = choice(ui.t(`settings.pull_requests.event.{event}`), 160, function(): string?
					local v = M.values:get()
					return if v then (v.reactions :: any)[event] else nil
				end, reaction_options, function(v: string)
					M.set_reaction(event, v)
				end),
			})
		end
		return ui.column {
			w_full = true,
			gap = "$space.6",
			first(ds.Settings.Group {
				row("pr_new_chats", {
					label = ui.t("settings.pull_requests.new_chats.label"),
					description = function(): string
						local v = M.values:get()
						return ui.t(`settings.pull_requests.new_chats.{if v then v.default else "ask"}_said`):get()
					end,
					control = choice(ui.t("settings.pull_requests.new_chats.label"), 120, function(): string?
						local v = M.values:get()
						return if v then v.default else nil
					end, default_options, M.set_default),
				}),
			}),
			ds.Settings.Section {
				title = ui.t("settings.pull_requests.wake_title"),
				description = ui.t("settings.pull_requests.wake_body"),
				ds.Settings.Group {
					reaction("checks"),
					reaction("reviews"),
					reaction("conflicts"),
					row("pr_wakes", {
						label = ui.t("settings.pull_requests.wakes.label"),
						description = ui.t("settings.pull_requests.wakes.description"),
						control = Wakes {},
					}),
				},
			},
			search.anchor("pr_auto_review", ds.Settings.Section {
				title = ui.t("settings.pull_requests.auto.title"),
				description = ui.t("settings.pull_requests.auto.body"),
				Autos {},
			}),
		}
	end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 160 }, exit = { opacity = 0, duration = 80 }, mode = "wait" })
	return ui.show(M.shown, ui.column { id = "settings-pull-requests", w_full = true, body })
end

return M
