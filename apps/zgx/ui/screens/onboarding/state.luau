local api = require("@account/api")

export type Step =
	"signin"
	| "appearance"
	| "purpose"
	| "username"
	| "card"
	| "org"
	| "invite"
	| "github"
	| "providers"
	| "voice"
	| "integrations"
	| "agents"
	| "dock"
	| "done"
export type Purpose = "develop" | "assistants" | "team"
export type Path = "signed_in" | "skipped"
export type Appearance = "system" | "dark" | "light"
export type Account = "create" | "existing"
export type SignIn = "ready" | "waiting" | "failed"

local M = {}

M.PATHS = {
	signed_in = {
		"signin",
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
	},
	skipped = { "signin", "appearance", "purpose", "providers", "voice", "integrations", "agents", "dock", "done" },
} :: { [Path]: { Step } }

-- What 3.0 added to setup.
M.NEWS = { "purpose", "voice", "integrations", "agents", "dock" } :: { string }
-- Someone who finished the old app's setup: their username and card, then what is new.
M.WELCOME = { "signin", "username", "card", "purpose", "voice", "integrations", "agents", "dock", "done" } :: { Step }
M.welcome = ui.shared("onboarding.welcome", false):peek() == true
-- Someone who finished setup before 3.0, signed in or not: only what is new.
M.CATCH_UP = { "signin", "purpose", "voice", "integrations", "agents", "dock", "done" } :: { Step }
M.news = ui.shared("onboarding.news", false):peek() == true

-- The agent dock (src/dock.rs). A system without one (Linux) has no step for it either: the step is in none of its
-- ways, so nothing counts it or walks to it.
local dock = ui.shared("dock", { on = false, available = false } :: { on: boolean, available: boolean })
function M.has_dock(): boolean
	return dock:get().available == true
end

local DOCKLESS: { [{ Step }]: { Step } } = {}
local function here(steps: { Step }): { Step }
	if M.has_dock() then
		return steps
	end
	local kept = DOCKLESS[steps]
	if not kept then
		kept = {}
		for _, s in steps do
			if s ~= "dock" then
				table.insert(kept, s)
			end
		end
		DOCKLESS[steps] = kept
	end
	return kept
end

export type Scope = "account" | "device"
M.PAGES = {
	appearance = "device",
	-- Asked on each computer: its answer is kept here and shapes this computer's setup.
	purpose = "device",
	username = "account",
	card = "account",
	org = "account",
	invite = "account",
	github = "account",
	providers = "device",
	-- Codex and its sign-in are this computer's.
	voice = "device",
	integrations = "account",
	agents = "account",
	-- The dock is this computer's, and so is whether Wavex starts with it.
	dock = "device",
} :: { [string]: Scope }

M.device_done = ui.persist("onboarding_done", {} :: { [string]: boolean })
M.passed = ui.state("passed", {} :: { [string]: boolean })
M.replay = ui.shared("onboarding.replay", false):peek() == true

local start = ui.shared("onboarding.start", "signin"):peek() :: Step
M.step = ui.state("step", start)
M.path = ui.state("path", "skipped" :: Path)
M.name_done = ui.state("name_done", false)
M.claimed = ui.state("claimed", false)
M.card = ui.state("card", nil :: api.Card?)
M.card_dealt = ui.state("card_dealt", false)

local visits = require("@app/screens/visits").new("onboarding", function(): string?
	return M.step:get()
end)
M.visit = visits.visit
M.once_a_visit = visits.once
M.ask_until_answered = visits.ask_until_answered
M.answered = visits.answered
M.answer = visits.answer
M.org_done = ui.state("org_done", false)
M.org_admin = ui.state("org_admin", false)
M.org_name = ui.state("org_name", "")
M.invited = ui.state("invited", {} :: { string })
M.account = ui.state("account", "create" :: Account)
M.signin = ui.state("signin", "ready" :: SignIn)
M.appearance = ui.persist("appearance", "system" :: Appearance)
M.last_org = ui.persist("last_org", "")

M.PURPOSES = { "develop", "assistants", "team" } :: { Purpose }
-- What the person uses Wavex for: only what they chose is in here. Nothing chosen is no answer.
M.purpose = ui.persist("onboarding_purpose", {} :: { [string]: boolean })

function M.set_purpose(purpose: Purpose, on: boolean)
	M.purpose:set_key(purpose, if on then true else nil)
end

-- The steps only some purposes need.
local FOR: { [string]: { Purpose } } = {
	invite = { "team" },
	github = { "develop" },
	integrations = { "assistants", "team" },
}

-- Whether the answer leaves a step in. No answer hides nothing.
function M.wanted(step: Step): boolean
	local needs = FOR[step]
	local chosen = M.purpose:get()
	if not needs or next(chosen) == nil then
		return true
	end
	for _, p in needs do
		if chosen[p] then
			return true
		end
	end
	return false
end

-- Every step of the run under way, the ones it passes over too: Continue walks it, so a step that just left the order still knows what follows it.
function M.way(): { Step }
	local path = M.path:get()
	if M.welcome and path == "signed_in" then
		return here(M.WELCOME)
	end
	return here(if M.news then M.CATCH_UP else M.PATHS[path])
end

function M.order(): { Step }
	local order = M.way()
	local name_done, org_done = M.name_done:get(), M.org_done:get()
	local out: { Step } = {}
	for _, s in order do
		local passed = (name_done and s == "username")
			or (org_done and (s == "org" or (s == "invite" and not M.org_admin:get())))
		if not passed and M.wanted(s) then
			table.insert(out, s)
		end
	end
	return out
end

function M.position(step: Step): (number?, number)
	local n: number? = nil
	local count = 0
	for _, s in M.way() do
		if s ~= "signin" then
			count += 1
			if s == step then
				n = count
			end
		end
	end
	return n, count
end

return M
