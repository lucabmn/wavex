-- The limit card (screens/chat/limit_card) above a composer, on a stand-in for the `limits.*` host actions (account/limits): a chat whose account hit its plan limit.
-- Commands set what the device says: `limit.asking` (the next account named), `limit.no_next`, `limit.unsent`, `limit.far` (resets in two days), `limit.unknown` (no reset time), `limit.waiting`, `limit.switched` (went on by itself: the transcript's line), `limit.other` (the composer moved to another agent), `limit.none`, `limit.refuse` (the next answer refused), `limit.two_accounts` (the agent has two accounts here: the card offers their order).
-- Every call is noted in the state `limit_calls`; the composer's keys go to the card as screens/chat/composer.luau sends them.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local Composer = require("@ds/composer")
local limits = require("@account/limits") :: any
local limit_card = require("@app/screens/chat/limit_card")

local CHAT = "chat-1"
-- A fixed clock: "in 1 h 12 min" reads the same every run.
local NOW = 1798797600
limit_card.clock:set(NOW)

local said: { string } = {}
local calls = ui.state("limit_calls", "")
local function note(what: string)
	table.insert(said, what)
	calls:set(table.concat(said, ","))
end

local all = ui.state("limit_fixture_limits", {} :: { [string]: any })
local refuse_next = false
local harness = ui.state("limit_fixture_harness", "claude-code")

local function base(): any
	return {
		chat = CHAT,
		harness = "claude-code",
		account = "cl-work",
		account_label = "Work",
		resets_at = (NOW + 72 * 60) * 1000,
		next = { account = "cl-home", label = "Home", model = "claude-opus-5-5" },
		state = "asking",
		unsent = false,
	}
end

local function say(l: any?)
	all:set(if l then { [CHAT] = l } else {})
end

limits.read = function(): any
	return all:get()
end
limits.tell = function(action: string, params: any)
	note(`{if action == "limits.watch" then "watch" else "unwatch"}:{params.chat}:{params.device or ""}`)
end

local function answer(ok: boolean, value: any): any
	return {
		after = function(_self: any, on_ok: ((any) -> ())?, on_failed: ((any) -> ())?)
			if ok and on_ok then
				on_ok(value)
			elseif not ok and on_failed then
				on_failed({ message = value })
			end
		end,
	}
end

limits.call = function(action: string, params: any): any
	if action ~= "limits.resolve" then
		return nil
	end
	note(`resolve:{params.chat}:{params.action}:{params.account or "-"}`)
	if refuse_next then
		refuse_next = false
		return answer(false, "refused")
	end
	local l = table.clone(all:peek()[CHAT] or base())
	if params.action == "switch" then
		say(nil)
	elseif params.action == "wait" then
		l.state = "waiting"
		l.wait_until = l.resets_at
		say(l)
	else
		l.state = "asking"
		l.wait_until = nil
		say(l)
	end
	return answer(true, true)
end

local function command(id: string, run: () -> ())
	ui.command { id = `limit.{id}`, title = `limit.{id}`, run = run }
end
command("asking", function()
	say(base())
end)
command("no_next", function()
	local l = base()
	l.next = nil
	say(l)
end)
command("unsent", function()
	local l = base()
	l.unsent = true
	say(l)
end)
command("far", function()
	local l = base()
	l.resets_at = (NOW + 2 * 86400 + 3600) * 1000
	say(l)
end)
command("unknown", function()
	local l = base()
	l.resets_at = nil
	say(l)
end)
command("waiting", function()
	local l = base()
	l.state = "waiting"
	l.wait_until = l.resets_at
	say(l)
end)
command("switched", function()
	local l = base()
	l.state = "switched"
	say(l)
end)
command("other", function()
	harness:set("codex")
end)
command("none", function()
	say(nil)
end)
command("refuse", function()
	refuse_next = true
end)
-- The agent's accounts on this device, as account/agents lists them; opening their order is noted instead of done.
local agents = require("@account/agents") :: any
local route = require("@app/screens/shell/route") :: any
agents.target = function(device: string?)
	note(`target:{device or ""}`)
end
route.settings = function(page: string?)
	note(`settings:{page or ""}`)
end
command("two_accounts", function()
	agents.on_device:set({ [""] = { ["claude-code"] = { { id = "cl-work" }, { id = "cl-home" } } } })
end)
ui.command { id = "theme_light", title = "Light", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end }

local picker_opened = ui.state("limit_fixture_picker", 0)
local props: limit_card.Props = {
	chat = function(): string?
		return CHAT
	end,
	harness = function(): string?
		return harness:get()
	end,
	on_switch_model = function()
		note("switch_model")
		picker_opened:set(picker_opened:peek() + 1)
	end,
}

local HARNESSES: { ds.Harness } = { { id = "claude-code", label = "Claude Code", mark = "claude" } }
local MODELS: { ds.Model } = { { value = "claude-opus-5-5", label = "Claude Opus 5.5", harness = "claude-code" } }

return ui.column {
	id = "page",
	w_full = true,
	h_full = true,
	bg = "$wavex.window",
	items = "center",
	justify = "end",
	px = "$space.8",
	pb = "$space.2",
	-- As the composer sends its keys while nothing is typed.
	on_key = function(e: any): boolean
		return limit_card.keys(e, false)
	end,
	ui.column {
		w_full = true,
		max_w = 760,
		gap = "$space.4",
		ui.show(function(): boolean
			local l = all:get()[CHAT]
			return l ~= nil and l.state == "switched"
		end, function(): Node
			return limit_card.Line(all:peek()[CHAT])
		end),
		ui.column {
			w_full = true,
			limit_card.Card(props),
			ds.Composer {
				value = ui.state("limit_fixture_draft", ""),
				model = ui.state("limit_fixture_model", "claude-opus-5-5" :: string?),
				effort = ui.state("limit_fixture_effort", "high" :: string?),
				harnesses = HARNESSES,
				models = MODELS,
				notice = ui.state("limit_fixture_notice", nil :: Composer.Notice?),
			},
		},
	},
}
