local state = require("@screens/onboarding/state")
local actions = require("@screens/onboarding/actions")
local team = require("@screens/onboarding/team")
local api = require("@account/api")
local roster = require("@account/roster")

local function nowhere(): any
	return { after = function() end }
end
api.onboarded = nowhere :: any
api.choose_org = nowhere :: any

-- The fixture is a system with a dock (Windows, macOS), where setup has a step for it; one test takes the dock away.
local dock = ui.shared("dock", { on = false, available = false } :: { on: boolean, available: boolean })
dock:set({ on = false, available = true })

local failures: { string } = {}
local current = ""

local function same(a: any, b: any): boolean
	if type(a) ~= "table" or type(b) ~= "table" then
		return a == b
	end
	if #a ~= #b then
		return false
	end
	for i = 1, #a do
		if a[i] ~= b[i] then
			return false
		end
	end
	return true
end

local function show(v: any): string
	if type(v) == "table" then
		return "{" .. table.concat(v, ", ") .. "}"
	end
	return tostring(v)
end

local function expect(actual: any)
	local function check(wanted: any)
		if not same(actual, wanted) then
			table.insert(failures, `{current}: got {show(actual)}, wanted {show(wanted)}`)
		end
	end
	return { to_be = check, to_equal = check }
end

local function test(name: string, body: () -> ())
	current = name
	local ok, err = pcall(body)
	if not ok then
		table.insert(failures, `{name}: {err}`)
	end
end

type Run = {
	path: string,
	name_done: boolean?,
	org_done: boolean?,
	org_admin: boolean?,
	passed: { string }?,
	-- What the person uses Wavex for; none is the question left unanswered.
	purpose: { string }?,
}

local function run(r: Run): string
	state.path:set(r.path :: any)
	state.name_done:set(r.name_done == true)
	state.org_done:set(r.org_done == true)
	state.org_admin:set(r.org_admin == true)
	state.claimed:set(false)
	state.device_done:set({})
	local purpose: { [string]: boolean } = {}
	for _, p in r.purpose or {} do
		purpose[p] = true
	end
	state.purpose:set(purpose)
	state.step:set("signin")
	actions.start_run(r.passed or {})
	return state.step:peek()
end

local function forward(from: string): { string }
	state.step:set(from :: any)
	local seen = { from }
	for _ = 1, 16 do
		if state.step:peek() == "done" then
			break
		end
		actions.next()
		table.insert(seen, state.step:peek())
	end
	return seen
end

local function backward(from: string): { string }
	state.step:set(from :: any)
	local seen = { from }
	for _ = 1, 16 do
		local before = state.step:peek()
		actions.back()
		if state.step:peek() == before then
			break
		end
		table.insert(seen, state.step:peek())
	end
	return seen
end

test("a new account opens on the look and goes through every step", function()
	expect(run { path = "signed_in" }).to_be("appearance")
	expect(forward("appearance")).to_equal({
		"appearance",
		"purpose",
		"username",
		"card",
		"org",
		"invite",
		"github",
		"providers",
		"voice",
		"integrations",
		"agents",
		"dock",
		"done",
	})
end)

test("a new account goes back past its username and organization, never to Sign in", function()
	run { path = "signed_in" }
	actions.org_made("org_test", "Halcyon Labs")
	expect(backward("done")).to_equal({
		"done",
		"dock",
		"agents",
		"integrations",
		"voice",
		"providers",
		"github",
		"invite",
		"card",
		"purpose",
		"appearance",
	})
end)

test("claiming a username goes to the card, making an organization to inviting", function()
	run { path = "signed_in" }
	state.step:set("username")
	actions.claimed_username({} :: any)
	expect(state.step:peek()).to_be("card")
	state.step:set("org")
	actions.org_made("org_test", "Halcyon Labs")
	expect(state.step:peek()).to_be("invite")
	actions.next()
	expect(state.step:peek()).to_be("github")
end)

test("an account with a username and its own organization still invites", function()
	expect(run { path = "signed_in", name_done = true, org_done = true, org_admin = true }).to_be("appearance")
	local way = { "appearance", "purpose", "card", "invite", "github", "providers", "voice", "integrations", "agents", "dock", "done" }
	expect(forward("appearance")).to_equal(way)
	expect(backward("done")).to_equal({ "done", "dock", "agents", "integrations", "voice", "providers", "github", "invite", "card", "purpose", "appearance" })
end)

test("a member of someone else's organization passes over inviting", function()
	run { path = "signed_in", name_done = true, org_done = true, org_admin = false }
	expect(forward("card")).to_equal({ "card", "github", "providers", "voice", "integrations", "agents", "dock", "done" })
	expect(backward("github")).to_equal({ "github", "card", "purpose", "appearance" })
end)

test("a returning account opens on its first page left, and Continue goes through every step from there", function()
	local first = run {
		path = "signed_in",
		name_done = true,
		org_done = true,
		org_admin = true,
		passed = { "appearance", "purpose", "card", "invite" },
	}
	expect(first).to_be("github")
	expect(backward("github")).to_equal({ "github", "invite", "card", "purpose", "appearance" })
	expect(forward("appearance")).to_equal({
		"appearance",
		"purpose",
		"card",
		"invite",
		"github",
		"providers",
		"voice",
		"integrations",
		"agents",
		"dock",
		"done",
	})
end)

test("a page finished on this computer counts at the start too", function()
	state.path:set("signed_in")
	state.name_done:set(true)
	state.org_done:set(true)
	state.org_admin:set(true)
	state.purpose:set({})
	state.device_done:set({ appearance = true })
	state.step:set("signin")
	actions.start_run({})
	-- What it is for is asked on every computer, whatever the account passed elsewhere.
	expect(state.step:peek()).to_be("purpose")
	state.device_done:set({ appearance = true, purpose = true })
	state.step:set("signin")
	actions.start_run({})
	expect(state.step:peek()).to_be("card")
	expect(backward("card")).to_equal({ "card", "purpose", "appearance" })
end)

test("the username turning out to be had moves on to the card", function()
	run { path = "signed_in" }
	state.step:set("username")
	actions.has_username()
	expect(state.step:peek()).to_be("card")
end)

test("the organization turning out to be had moves on by its role", function()
	run { path = "signed_in", name_done = true }
	state.step:set("org")
	actions.work_in({ id = "o", organization_id = "o", name = "Halcyon Labs", role = "admin" })
	actions.next()
	expect(state.step:peek()).to_be("invite")
	run { path = "signed_in", name_done = true }
	state.step:set("org")
	actions.work_in({ id = "o", organization_id = "o", name = "Halcyon Labs", role = "member" })
	actions.next()
	expect(state.step:peek()).to_be("github")
end)

test("without an account: the look, what it is for, the agents, done, and back to Sign in", function()
	expect(run { path = "skipped" }).to_be("appearance")
	expect(forward("appearance")).to_equal({ "appearance", "purpose", "providers", "voice", "integrations", "agents", "dock", "done" })
	expect(backward("done")).to_equal({ "done", "dock", "agents", "integrations", "voice", "providers", "purpose", "appearance", "signin" })
end)

test("an account that finished every page opens on done, and Back still works", function()
	local first = run {
		path = "signed_in",
		name_done = true,
		org_done = true,
		org_admin = true,
		passed = { "appearance", "purpose", "card", "invite", "github", "providers", "voice", "integrations", "agents", "dock" },
	}
	expect(first).to_be("done")
	expect(backward("done")).to_equal({ "done", "dock", "agents", "integrations", "voice", "providers", "github", "invite", "card", "purpose", "appearance" })
end)

test("the dots count every step and never move", function()
	run { path = "signed_in" }
	local _, all = state.position("appearance")
	expect(all).to_be(13)
	run { path = "signed_in", name_done = true, org_done = true, org_admin = false, passed = { "appearance", "card" } }
	local n, count = state.position("github")
	expect(count).to_be(13)
	expect(n).to_be(7)
	run { path = "skipped" }
	local _, few = state.position("providers")
	expect(few).to_be(8)
	local last = state.position("done")
	expect(last).to_be(8)
end)

test("every new step is passed with Continue or Skip alike, and none holds setup up", function()
	-- Skip for now is Continue's own action on these steps: both go on and neither asks anything of the step.
	run { path = "signed_in", name_done = true, org_done = true, org_admin = true }
	for _, step in { "purpose", "voice", "integrations", "agents", "dock" } do
		state.step:set(step :: any)
		actions.next()
		expect(state.step:peek() ~= step).to_be(true)
	end
	expect(state.step:peek()).to_be("done")
	-- Passing what it is for unanswered leaves every step in.
	expect(next(state.purpose:peek())).to_be(nil)
	expect(table.find(state.order(), "invite") ~= nil and table.find(state.order(), "github") ~= nil).to_be(true)
end)

test("building software leaves out teammates and integrations", function()
	expect(run { path = "signed_in", purpose = { "develop" } }).to_be("appearance")
	expect(forward("appearance")).to_equal({ "appearance", "purpose", "username", "card", "org", "github", "providers", "voice", "agents", "dock", "done" })
	-- A new organization has no one to invite then: making it goes on past inviting.
	state.step:set("org")
	actions.org_made("org_test", "Halcyon Labs")
	expect(state.step:peek()).to_be("github")
	expect(backward("done")).to_equal({ "done", "dock", "agents", "voice", "providers", "github", "card", "purpose", "appearance" })
	run { path = "skipped", purpose = { "develop" } }
	expect(forward("appearance")).to_equal({ "appearance", "purpose", "providers", "voice", "agents", "dock", "done" })
end)

test("assistants leave out teammates and GitHub, a team only GitHub", function()
	run { path = "signed_in", purpose = { "assistants" } }
	expect(forward("appearance")).to_equal({ "appearance", "purpose", "username", "card", "org", "providers", "voice", "integrations", "agents", "dock", "done" })
	run { path = "signed_in", purpose = { "team" } }
	expect(forward("appearance")).to_equal({
		"appearance",
		"purpose",
		"username",
		"card",
		"org",
		"invite",
		"providers",
		"voice",
		"integrations",
		"agents",
		"dock",
		"done",
	})
	run { path = "signed_in", purpose = { "develop", "team" } }
	expect(#forward("appearance")).to_be(13)
end)

test("what it is for is answered one switch at a time, and taking every answer back hides nothing", function()
	run { path = "signed_in" }
	state.set_purpose("develop", true)
	expect(state.wanted("github")).to_be(true)
	expect(state.wanted("invite")).to_be(false)
	expect(state.wanted("integrations")).to_be(false)
	state.set_purpose("assistants", true)
	expect(state.wanted("integrations")).to_be(true)
	expect(state.wanted("invite")).to_be(false)
	state.set_purpose("develop", false)
	expect(state.wanted("github")).to_be(false)
	state.set_purpose("assistants", false)
	expect(state.wanted("github") and state.wanted("invite") and state.wanted("integrations")).to_be(true)
	-- No purpose ever hides a step every setup has.
	state.set_purpose("develop", true)
	for _, step in { "appearance", "purpose", "username", "card", "org", "providers", "voice", "agents", "dock", "done" } do
		expect(state.wanted(step :: any)).to_be(true)
	end
	state.set_purpose("develop", false)
end)

-- The roster as the engine would say it, and every agent a page asked it to make.
local saved: { any } = {}
local fail_at: string? = nil
local function roster_with(roster_state: string, agents: { any })
	roster.now:set({ state = roster_state, agents = agents, groups = {} } :: any)
	saved = {}
	fail_at = nil
	team.switched:set({})
	team.made:set({})
	team.busy:set(false)
	team.failed:set(nil)
end
roster.save = function(id: string?, agent: any): any
	return {
		after = function(_: any, done: (any) -> (), failed: (any) -> ())
			if agent.name == fail_at then
				failed("offline")
				return
			end
			table.insert(saved, { id = id, agent = agent })
			done({ id = `made-{#saved}`, name = agent.name })
		end,
	}
end :: any

-- A template's agent by the name it is given, in whatever language the fixture runs in.
local function called(...: string): { string }
	local out: { string } = {}
	for _, template in { ... } do
		table.insert(out, ui.t(`agents.templates.{template}.name`):get())
	end
	return out
end

local function names(): { string }
	local out: { string } = {}
	for _, s in saved do
		table.insert(out, s.agent.name)
	end
	return out
end

test("the team offered follows what Wavex is for", function()
	run { path = "signed_in" }
	roster_with("ready", {})
	expect(team.picks()).to_equal({ "chief", "research", "developer" })
	state.set_purpose("develop", true)
	expect(team.picks()).to_equal({ "chief", "research", "developer" })
	state.set_purpose("develop", false)
	state.set_purpose("assistants", true)
	expect(team.picks()).to_equal({ "chief", "research", "office" })
	state.set_purpose("assistants", false)
	state.set_purpose("team", true)
	expect(team.picks()).to_equal({ "chief", "research", "office" })
	state.set_purpose("develop", true)
	expect(team.picks()).to_equal({ "chief", "research", "developer", "office" })
	-- What the person switched by hand stays as they left it, whatever they say Wavex is for afterwards.
	team.pick("chief", false)
	team.pick("office", false)
	state.set_purpose("develop", false)
	expect(team.picks()).to_equal({ "research" })
	state.purpose:set({})
end)

test("the chief is optional, and a chief alone is no team", function()
	run { path = "signed_in" }
	roster_with("ready", {})
	team.pick("chief", false)
	expect(team.complete()).to_be(true)
	team.pick("chief", true)
	team.pick("research", false)
	team.pick("developer", false)
	expect(team.picks()).to_equal({ "chief" })
	expect(team.complete()).to_be(false)
	team.create()
	expect(#saved).to_be(0)
end)

test("nothing is made before the person says so, then exactly who is switched on, once", function()
	run { path = "signed_in", purpose = { "assistants" } }
	roster_with("ready", {})
	team.pick("research", false)
	expect(#saved).to_be(0)
	expect(team.done()).to_be(false)
	team.create()
	expect(names()).to_equal(called("chief", "office"))
	expect(saved[1].id).to_be(nil)
	expect(saved[1].agent.chief).to_be(true)
	expect(saved[2].agent.chief).to_be(false)
	expect(saved[2].agent.role ~= "" and saved[2].agent.instructions ~= "").to_be(true)
	expect(team.done()).to_be(true)
	expect(team.busy:peek()).to_be(false)
	-- Asked again, and with the roster having heard of them: no second set.
	team.create()
	roster.now:set({ state = "ready", agents = { { id = "made-1", name = "Chief" }, { id = "made-2", name = "Office" } }, groups = {} } :: any)
	team.create()
	expect(#saved).to_be(2)
	expect(#team.had()).to_be(0)
	state.purpose:set({})
end)

test("without a chief, no agent is made one", function()
	run { path = "signed_in" }
	roster_with("ready", {})
	team.pick("chief", false)
	team.create()
	expect(names()).to_equal(called("research", "developer"))
	expect(saved[1].agent.chief or saved[2].agent.chief).to_be(false)
end)

test("someone who has agents is offered no second set, and nothing is made while the roster is unknown", function()
	run { path = "signed_in" }
	roster_with("ready", { { id = "ada", name = "Ada", chief = true } })
	expect(#team.had()).to_be(1)
	team.create()
	expect(#saved).to_be(0)
	-- One that was put away counts: the person has had agents.
	roster_with("ready", { { id = "old", name = "Retired", archived = true } })
	team.create()
	expect(#saved).to_be(0)
	roster_with("loading", {})
	team.create()
	expect(#saved).to_be(0)
end)

test("an agent that couldn't be made stops there, and trying again makes only the rest", function()
	run { path = "signed_in" }
	roster_with("ready", {})
	fail_at = called("research")[1]
	team.create()
	expect(names()).to_equal(called("chief"))
	expect(team.failed:peek().template).to_be("research")
	expect(team.done()).to_be(false)
	expect(team.busy:peek()).to_be(false)
	fail_at = nil
	team.create()
	expect(names()).to_equal(called("chief", "research", "developer"))
	expect(team.failed:peek()).to_be(nil)
	expect(team.done()).to_be(true)
end)

test("someone who already had Wavex is welcomed with their username and card, then what is new", function()
	state.welcome = true
	expect(run { path = "signed_in", passed = { "appearance", "org", "invite", "github", "providers" } }).to_be("username")
	expect(forward("username")).to_equal({ "username", "card", "purpose", "voice", "integrations", "agents", "dock", "done" })
	expect(backward("card")).to_equal({ "card" })
	local _, count = state.position("username")
	expect(count).to_be(8)
	state.step:set("username")
	actions.claimed_username({} :: any)
	expect(state.step:peek()).to_be("card")
	expect(run { path = "signed_in", name_done = true }).to_be("card")
	expect(run { path = "signed_in", name_done = true, passed = { "card" } }).to_be("purpose")
	expect(run { path = "signed_in", name_done = true, passed = { "card", "purpose", "voice", "integrations", "agents", "dock" } }).to_be("done")
	expect(run { path = "skipped" }).to_be("appearance")
	state.welcome = false
end)

test("someone who finished setup before 3.0 is shown only what is new", function()
	state.news = true
	-- Signed in, with every page of 2.x passed on the account.
	local had = { "username", "card", "org", "invite", "github" }
	expect(run { path = "signed_in", name_done = true, org_done = true, org_admin = true, passed = had }).to_be("purpose")
	expect(forward("purpose")).to_equal({ "purpose", "voice", "integrations", "agents", "dock", "done" })
	-- It starts at what is new: there is no step behind it to go back to.
	expect(backward("done")).to_equal({ "done", "dock", "agents", "integrations", "voice", "purpose" })
	expect(actions.behind("purpose")).to_be(nil)
	local _, count = state.position("purpose")
	expect(count).to_be(6)
	-- What it is for leaves steps out here too.
	run { path = "signed_in", name_done = true, org_done = true, passed = had, purpose = { "develop" } }
	expect(forward("purpose")).to_equal({ "purpose", "voice", "agents", "dock", "done" })
	-- Without an account it is the same way, and Back still reaches Sign in.
	expect(run { path = "skipped" }).to_be("purpose")
	expect(forward("purpose")).to_equal({ "purpose", "voice", "integrations", "agents", "dock", "done" })
	expect(backward("purpose")).to_equal({ "purpose", "signin" })
	-- What was seen on another computer isn't asked again; this computer's own steps are.
	expect(run { path = "signed_in", name_done = true, org_done = true, passed = { "integrations", "agents" } }).to_be("purpose")
	state.device_done:set({ purpose = true, voice = true })
	state.step:set("signin")
	actions.start_run({ "integrations", "agents" })
	-- The dock is this computer's: seen elsewhere, it is still shown here.
	expect(state.step:peek()).to_be("dock")
	state.device_done:set({ purpose = true, voice = true, dock = true })
	state.step:set("signin")
	actions.start_run({ "integrations", "agents" })
	expect(state.step:peek()).to_be("done")
	state.news = false
end)

test("the dock's step comes after the team, on this computer, and only where there is a dock", function()
	run { path = "signed_in" }
	local order = state.order()
	expect(order[#order - 1]).to_be("dock")
	expect(order[#order - 2]).to_be("agents")
	expect(state.PAGES.dock).to_be("device")
	-- Continue marks it seen on this computer and tells the account nothing.
	local told = 0
	api.onboarded = function(): any
		told += 1
		return nowhere()
	end :: any
	state.step:set("dock")
	actions.next()
	expect(state.step:peek()).to_be("done")
	expect(state.device_done:peek().dock).to_be(true)
	expect(told).to_be(0)
	api.onboarded = nowhere :: any
	-- No purpose leaves it out.
	for _, purpose in state.PURPOSES do
		run { path = "skipped", purpose = { purpose } }
		expect(table.find(state.order(), "dock") ~= nil).to_be(true)
	end

	-- Linux has no dock: no way has the step, nothing counts it, and nothing walks to it.
	dock:set({ on = false, available = false })
	expect(run { path = "signed_in" }).to_be("appearance")
	expect(table.find(forward("appearance"), "dock")).to_be(nil)
	expect(backward("done")[2]).to_be("agents")
	local _, all = state.position("appearance")
	expect(all).to_be(12)
	run { path = "skipped" }
	expect(forward("agents")).to_equal({ "agents", "done" })
	local _, few = state.position("done")
	expect(few).to_be(7)
	state.news = true
	expect(run { path = "skipped" }).to_be("purpose")
	expect(forward("purpose")).to_equal({ "purpose", "voice", "integrations", "agents", "done" })
	state.news = false
	state.welcome = true
	run { path = "signed_in" }
	expect(forward("card")).to_equal({ "card", "purpose", "voice", "integrations", "agents", "done" })
	state.welcome = false
	dock:set({ on = false, available = true })
	run { path = "signed_in" }
	expect(table.find(state.order(), "dock") ~= nil).to_be(true)
end)

test("finishing tells the account what was new, and not what is this computer's", function()
	local told: { string } = {}
	api.onboarded = function(ids: { string }): any
		for _, id in ids do
			table.insert(told, id)
		end
		return nowhere()
	end :: any
	run { path = "signed_in", purpose = { "develop" } }
	-- Opening the main window is the host's, which this fixture has none of.
	pcall(actions.finish)
	expect(told).to_equal({ "integrations", "agents" })
	told = {}
	run { path = "skipped" }
	pcall(actions.finish)
	expect(told).to_equal({})
	api.onboarded = nowhere :: any
end)

return ui.text {
	id = "result",
	if #failures == 0 then "ok" else table.concat(failures, "\n"),
}
