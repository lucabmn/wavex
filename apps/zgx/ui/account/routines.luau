-- Routines that GitHub starts, and every routine's history (src/roster.rs; contract
-- target/polish/VERTRAG-ROUTINEN.md, part A). A fixture stands in for the calls by
-- replacing the functions here.

local locale = require("@ds/locale")
local roster = require("@account/roster")
local sessions = require("@account/sessions")

local M = {}

export type Trigger = {
	kind: "github",
	repo: string,
	events: { string },
	branch: string?,
	labels: { string }?,
	from: "collaborators" | "anyone",
}
export type Event = { kind: string?, title: string?, url: string?, count: number? }
export type Run = {
	id: string,
	routineId: string?,
	at: number?,
	endedAt: number?,
	cause: string, -- "schedule" | "manual" | "github"
	event: Event?,
	status: string, -- "running" | "done" | "failed" | "skipped"
	reason: string?, -- "cap" | "overlap" | "offline" | "error"
	error: string?,
	chatId: string?,
}
export type Runs = { routine: string?, state: string, runs: { Run }, error: string? }
export type Check = { ok: boolean, problem: string?, recent: number? }

-- The events, pull requests first: the order the editor offers them in.
M.EVENTS = { "prOpened", "prReady", "reviewRequested", "prMerged", "checksFailed", "issueOpened", "issueLabeled", "comment", "releasePublished" }
-- Events a branch narrows (pull requests and their checks), and those labels narrow.
M.BRANCHED = { prOpened = true, prReady = true, reviewRequested = true, prMerged = true, checksFailed = true }
M.LABELLED = { prOpened = true, prReady = true, reviewRequested = true, prMerged = true, issueOpened = true, issueLabeled = true }
-- The order a trigger is said in, and what each event is about, so neighbours can share it.
local SAID_ORDER = { "prOpened", "prReady", "prMerged", "reviewRequested", "checksFailed", "issueOpened", "issueLabeled", "comment", "releasePublished" }
local ABOUT: { [string]: string } = { prOpened = "pr", prReady = "pr", prMerged = "pr", issueOpened = "issue", issueLabeled = "issue" }

-- With a trigger, the engine runs at most this many a day unless told otherwise.
M.DEFAULT_CAP = 20
M.MAX_CAP = 200
-- How often the device looks, at the least.
M.MIN_LOOK = 5

-- The open history's runs, as the device that keeps the routine sends them.
M.runs_now = ui.shared("routines.runs", { state = "idle", runs = {} } :: Runs)

-- A call that settles even where the host has no such action: as "unsupported".
local function call(name: string, arg: any): any
	local ok, promise = pcall(ui.call, name, arg)
	if ok then
		return promise
	end
	return {
		after = function(_self: any, _done: any, failed: ((any) -> ())?)
			if failed then
				failed({ message = "unsupported" })
			end
		end,
	}
end

function M.check_trigger(trigger: Trigger, agent: string): any
	return call("routines.check_trigger", { trigger = trigger, agent = agent })
end

-- Runs older than `before` (seconds), newest first.
function M.older(routine: string, before: number?, agent: string): any
	return call("routines.runs", { routine = routine, agent = agent, before = before })
end

-- The newest run of `routine`, or nil where it has none or its computer keeps no history.
function M.last_run(routine: string, agent: string): any
	return call("routines.runs", { routine = routine, agent = agent, limit = 1 })
end

function M.watch_runs(routine: string, agent: string, stop: boolean?)
	pcall(ui.invoke, "routines.watch_runs", { routine = routine, agent = agent, stop = stop })
end

-- The computer that keeps `agent`'s routines.
local function keeper(agent: string): any?
	local a = roster.agent(agent)
	if not a then
		return nil
	end
	local at = a.runDeviceId or a.homeDeviceId
	for _, d in sessions.devices:get() do
		if d.id == at then
			return d
		end
	end
	return nil
end

-- Whether GitHub can start `agent`'s routines and they keep a history: its computer says so.
function M.can_trigger(agent: string): boolean
	local d = keeper(agent)
	return d ~= nil and (d :: any).routines_v2 == true
end

-- The name of the computer that looks at GitHub for `agent`.
function M.keeper_name(agent: string): string
	local d = keeper(agent)
	return if d and d.name and d.name ~= "" then d.name else locale.s("agents.routines.its_computer")
end

-- Whether `repo` reads as owner/name.
function M.repo_ok(repo: string): boolean
	return string.match(repo, "^[%w%-_%.]+/[%w%-_%.]+$") ~= nil
end

-- "a, b or c" in the language shown.
local function joined(parts: { string }): string
	if #parts <= 1 then
		return parts[1] or ""
	end
	local rest = table.clone(parts)
	local last = table.remove(rest) :: string
	return locale.s("agents.routines.trigger.list_or", { rest = table.concat(rest, locale.s("agents.routines.trigger.comma")), last = last })
end

-- A trigger in one sentence: "When a pull request is opened or merged in example/atlas, on main".
function M.trigger_words(t: Trigger): string
	local said: { string } = {}
	-- Events about the same thing share it once: "a pull request is opened, ready for review or merged".
	local last: string? = nil
	for _, e in SAID_ORDER do
		if table.find(t.events or {}, e) then
			local about = ABOUT[e]
			if about and about == last then
				table.insert(said, locale.s(`agents.routines.trigger.when_again.{e}`))
			else
				table.insert(said, locale.s(`agents.routines.trigger.when.{e}`))
			end
			last = about
		end
	end
	local events = joined(said)
	local out = if t.branch and t.branch ~= ""
		then locale.s("agents.routines.trigger.sentence_branch", { events = events, repo = t.repo, branch = t.branch })
		else locale.s("agents.routines.trigger.sentence", { events = events, repo = t.repo })
	if t.labels and #t.labels > 0 then
		out ..= locale.s("agents.routines.trigger.with_labels", { labels = table.concat(t.labels, locale.s("agents.routines.trigger.comma")) })
	end
	if t.from == "anyone" then
		out ..= locale.s("agents.routines.trigger.from_anyone")
	end
	return out
end

-- What the check of a trigger says, and whether it is a problem: nil while nothing is known.
function M.check_words(check: Check?, repo: string, device: string): (string?, boolean)
	if not check then
		return nil, false
	end
	if check.problem then
		return locale.s(`agents.routines.check.{check.problem}`, { repo = repo, device = device }), true
	end
	if check.recent == nil then
		return locale.s("agents.routines.check.ok"), false
	end
	if check.recent == 0 then
		return locale.s("agents.routines.check.none"), false
	end
	return locale.s("agents.routines.check.recent", { n = check.recent }), false
end

-- What started a run, in words: "Pull request opened: Fix the login loop · and 2 more".
function M.cause_words(r: Run): string
	if r.cause == "manual" then
		return locale.s("agents.routines.runs.cause.manual")
	elseif r.cause ~= "github" then
		return locale.s("agents.routines.runs.cause.schedule")
	end
	local e = r.event or {}
	local what = if e.kind then locale.s(`agents.routines.runs.event.{e.kind}`) else locale.s("agents.routines.runs.cause.github")
	local out = if e.title and e.title ~= "" then locale.s("agents.routines.runs.titled", { what = what, title = e.title }) else what
	if (e.count or 1) > 1 then
		out ..= locale.s("agents.routines.runs.more", { n = (e.count :: number) - 1 })
	end
	return out
end

local function took(r: Run, now: number): string?
	if not r.at then
		return nil
	end
	local secs = math.max(0, (r.endedAt or now) - r.at)
	if secs < 60 then
		return locale.s("agents.routines.runs.secs", { n = math.max(1, math.floor(secs)) })
	end
	return locale.s("agents.routines.runs.mins", { n = math.floor(secs / 60 + 0.5) })
end

-- How a run went, in words; skipped ones say why.
function M.result_words(r: Run, now: number?): string
	local at = now or os.time()
	if r.status == "running" then
		local long = took(r, at)
		return if long then locale.s("agents.routines.runs.running_for", { took = long }) else locale.s("agents.routines.runs.running")
	elseif r.status == "done" then
		local long = took(r, at)
		return if long and r.endedAt then locale.s("agents.routines.runs.done_in", { took = long }) else locale.s("agents.routines.runs.done")
	elseif r.status == "failed" then
		return if r.error and r.error ~= "" then locale.s("agents.routines.runs.failed_why", { why = r.error }) else locale.s("agents.routines.runs.failed")
	end
	local why = locale.s(`agents.routines.runs.skipped.{r.reason or "error"}`)
	local n = if r.event then r.event.count or 1 else 1
	return if n > 1 then locale.s("agents.routines.runs.skipped_n", { n = n, why = why }) else locale.s("agents.routines.runs.skipped_one", { why = why })
end

return M
