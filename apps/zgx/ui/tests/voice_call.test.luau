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
