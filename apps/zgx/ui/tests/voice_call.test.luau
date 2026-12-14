local CARD = "#voice-card"

local function shell(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	return app
end

local function call(app: any, state: any)
	app:set_state("voice_call", state)
	app:frames(10)
end

local function shows(app: any, text: string): boolean
	return app:tree(CARD):find(text, 1, true) ~= nil
end

local ACTIVE = { phase = "active", orb = "listening", work = "idle", muted = false, speaking = false, caption = "", speaker = "assistant", chat = "voice-orchestrator-1", serial = 2 }

test("voice call: no card without a call, and the sidebar's foot offers one", function()
	local app = shell()
	expect(app:has("#sidebar-voice")).to_be(true)
	expect(app:tree("#sidebar-voice"):find("Talk to Codex", 1, true) ~= nil).to_be(true)
	expect(app:has("#voice-pill")).to_be(false)
	expect(app:has(CARD)).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("voice call: a call's card says its state and the last words", function()
	local app = shell()
	call(app, { phase = "connecting", orb = "connecting", work = "idle", serial = 1 })
	app:set_state("shell_voice_open", true)
	app:frames(10)
	expect(app:has(CARD)).to_be(true)
	expect(shows(app, "Connecting…")).to_be(true)
	expect(shows(app, "Your microphone opens once Codex answers.")).to_be(true)

	call(app, ACTIVE)
	expect(shows(app, "Listening")).to_be(true)
	expect(shows(app, "Ask about your sessions")).to_be(true)

	local speaking = table.clone(ACTIVE)
	speaking.orb, speaking.speaking, speaking.caption, speaking.serial = "speaking", true, "Two sessions are still running.", 3
	call(app, speaking)
	expect(shows(app, "Speaking")).to_be(true)
	expect(shows(app, "Two sessions are still running.")).to_be(true)
	expect(shows(app, "Codex")).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("voice call: muted and waiting for an answer read as such", function()
	local app = shell()
	local waiting = table.clone(ACTIVE)
	waiting.orb, waiting.work, waiting.muted = "muted", "awaiting", true
	call(app, waiting)
	app:set_state("shell_voice_open", true)
	app:frames(10)
	expect(shows(app, "Muted")).to_be(true)
	expect(shows(app, "Unmute")).to_be(true)
	expect(shows(app, "Answer Codex")).to_be(true)
	expect(app:has("#voice-awaiting")).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("voice call: the sidebar's row puts the card away and its orb brings it back, the call going on", function()
	local app = shell()
	call(app, ACTIVE)
	expect(app:tree("#sidebar-voice"):find("Listening", 1, true) ~= nil).to_be(true)
	app:click("#sidebar-voice")
	app:frames(10)
	expect(app:has(CARD)).to_be(true)
	expect(app:has("#voice-pill")).to_be(false)
	app:click("#sidebar-voice")
	app:frames(10)
	expect(app:has(CARD)).to_be(false)
	app:click("#voice-pill")
	app:frames(10)
	expect(app:has(CARD)).to_be(true)
	app:click("#sidebar-voice")
	app:frames(10)
	expect(app:has(CARD)).to_be(false)
	expect(app:state("voice_call").phase).to_be("active")
	expect(app:error()).to_be(nil)
end)

test("voice call: a call that ends closes the card and says why", function()
	local app = shell()
	call(app, ACTIVE)
	app:set_state("shell_voice_open", true)
	app:frames(10)
	call(app, { phase = "idle", ended = "busy", serial = 4 })
	expect(app:has(CARD)).to_be(false)
	expect(app:state("shell_voice_open")).to_be(false)
	expect(app:tree():find("Another voice call is already running on that device.", 1, true) ~= nil).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("voice call: a call hung up here ends without a notice", function()
	local app = shell()
	call(app, ACTIVE)
	call(app, { phase = "idle", serial = 5 })
	expect(app:tree():find("Voice ended", 1, true) ~= nil).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("voice call: settings choose the voice device and the voice", function()
	local app = shell()
	app:command("shell.settings")
	app:frames(20)
	app:click('#settings-nav >> role:tab "Voice"')
	app:frames(30)
	local page = app:tree("#settings-page")
	expect(page:find("Voice agent", 1, true) ~= nil).to_be(true)
	expect(page:find("This computer", 1, true) ~= nil).to_be(true)
	expect(page:find("Codex voice device", 1, true) ~= nil).to_be(true)
	expect(app:error()).to_be(nil)
end)

-- A team to call: Ada is the chief, so a call that names nobody is one with her.
local TEAM = {
	state = "ready",
	groups = {},
	agents = {
		{ id = "ada", name = "Ada", chief = true, homeDeviceId = "mac", mainChatId = "ada-main", createdAt = "2026-01-01T00:00:00Z" },
		{ id = "scout", name = "Scout", homeDeviceId = "mac", mainChatId = "scout-main", createdAt = "2026-01-02T00:00:00Z" },
	},
}

local function team(app: any)
	app:set_state("roster", TEAM)
	app:frames(10)
end

local function with(agent: string, serial: number, more: { [string]: any }?): any
	local state = table.clone(ACTIVE)
	state.agent, state.serial = agent, serial
	for key, value in more or {} do
		state[key] = value
	end
	return state
end

local function dialling(agent: string, serial: number): any
	return { phase = "connecting", orb = "connecting", work = "idle", agent = agent, serial = serial }
end

test("voice call: a call with an agent is that agent's, from the sidebar's foot to the card", function()
	local app = shell()
	team(app)
	expect(app:tree("#sidebar-voice"):find("Talk to Ada", 1, true) ~= nil).to_be(true)
	expect(app:tree("#sidebar-voice"):find("Talk to Codex", 1, true) ~= nil).to_be(false)

	call(app, dialling("ada", 1))
	app:set_state("shell_voice_open", true)
	app:frames(10)
	expect(app:tree("#voice-callee"):find("Ada", 1, true) ~= nil).to_be(true)
	expect(shows(app, "Your microphone opens once Ada answers.")).to_be(true)
	expect(shows(app, "Your microphone opens once Codex answers.")).to_be(false)

	call(app, with("ada", 2))
	expect(shows(app, "Ask Ada how its work stands, or hand it something new.")).to_be(true)
	expect(shows(app, "Ask about your sessions")).to_be(false)

	-- What is said is hers, and so is the answer she waits for.
	call(app, with("ada", 3, { orb = "speaking", speaking = true, caption = "Scout is still reading the report." }))
	expect(shows(app, "Scout is still reading the report.")).to_be(true)
	expect(shows(app, "Codex")).to_be(false)
	call(app, with("ada", 4, { orb = "muted", work = "awaiting", muted = true }))
	expect(shows(app, "Answer Ada")).to_be(true)
	expect(shows(app, "Answer Codex")).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("voice call: asking for somebody else hangs up and dials again: the card stays and becomes theirs, and no call is said to have ended", function()
	local app = shell()
	team(app)
	call(app, with("ada", 2))
	app:set_state("shell_voice_open", true)
	app:frames(10)
	expect(app:tree("#voice-callee"):find("Ada", 1, true) ~= nil).to_be(true)

	-- What the call says as it goes from one agent to the next (src/voice_call.rs): dialling the new one, with nothing idle between.
	call(app, dialling("scout", 3))
	expect(app:has(CARD)).to_be(true)
	expect(app:state("shell_voice_open")).to_be(true)
	expect(app:tree("#voice-callee"):find("Scout", 1, true) ~= nil).to_be(true)
	expect(app:tree("#voice-callee"):find("Ada", 1, true) ~= nil).to_be(false)
	expect(shows(app, "Connecting…")).to_be(true)
	expect(shows(app, "Your microphone opens once Scout answers.")).to_be(true)
	expect(app:tree():find("Voice ended", 1, true) ~= nil).to_be(false)

	call(app, with("scout", 4))
	expect(shows(app, "Listening")).to_be(true)
	expect(shows(app, "Ask Scout how its work stands, or hand it something new.")).to_be(true)
	expect(app:tree("#sidebar-voice"):find("Listening", 1, true) ~= nil).to_be(true)

	-- Back to a call that names nobody: the chief's, as the foot of the sidebar offers it.
	call(app, dialling("ada", 5))
	expect(app:has(CARD)).to_be(true)
	expect(shows(app, "Your microphone opens once Ada answers.")).to_be(true)
	expect(app:tree():find("Voice ended", 1, true) ~= nil).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("voice call: a call that can't reach its agent closes the card and says what to do", function()
	local reasons = {
		{ ended = "updateHost", words = "Calling an agent needs a newer Wavex on the voice device. Update Wavex there." },
		{ ended = "calleeUnavailable", words = "That agent can't be called right now." },
	}
	for _, reason in reasons do
		local app = shell()
		team(app)
		call(app, dialling("scout", 1))
		app:set_state("shell_voice_open", true)
		app:frames(10)
		expect(app:has(CARD)).to_be(true)
		call(app, { phase = "idle", ended = reason.ended, serial = 2 })
		expect(app:has(CARD)).to_be(false)
		expect(app:state("shell_voice_open")).to_be(false)
		expect(app:tree():find("Voice ended", 1, true) ~= nil).to_be(true)
		expect(app:has(`"{reason.words}"`)).to_be(true)
		expect(app:error()).to_be(nil)
	end
end)

test("voice call: a reason this Wavex doesn't know still ends the call with words", function()
	local app = shell()
	call(app, ACTIVE)
	call(app, { phase = "idle", ended = "somethingNewer", serial = 6 })
	expect(app:has(CARD)).to_be(false)
	expect(app:tree():find("Voice ended", 1, true) ~= nil).to_be(true)
	expect(app:error()).to_be(nil)
end)
