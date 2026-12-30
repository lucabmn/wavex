-- The shell with a comparison of one task on three models (screens/compare, shell/compare_rows), on ui/compare_stub.luau's stand-in for the `compare.*` host actions. Names and words are made up.
-- `compare.go` opens its page; `compare.state.<name>` sets how it stands (the stub's STATES, after "ready"); `compare.fail.<action>` makes the next diff, judge or pick fail; `compare.cut` has the engine cut the changes short; `compare.none` takes it away; `compare.old_here` makes this Wavex one that doesn't compare.

local shell = require("@app/shell_fixture")
local stub = require("@app/compare_stub")
local compare = require("@account/compare")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local page = require("@app/screens/compare")

page.catalog = function(): any
	return { harnesses = stub.HARNESSES, models = stub.MODELS }
end
local opened = ui.state("compare_opened_chat", "")
page.open_chat = function(chat: string)
	opened:set(chat)
	route.open_session(chat)
end

local HOUR = 3600
local function fill(here_compares: boolean?)
	local now = table.clone(sessions.now:peek() :: any)
	now.devices = stub.devices(here_compares)
	local kept = {}
	for _, c in now.chats do
		if c.id ~= "c1" and c.id ~= "c2" and c.id ~= "c3" then
			table.insert(kept, c)
		end
	end
	now.chats = kept
	local t = os.time() - 10 * 60
	for _, c in {
		{ id = "c1", title = "Make the date helpers pass the slow suite", agent = "claude" },
		{ id = "c2", title = "Make the date helpers pass the slow suite", agent = "openai", harness = "codex" },
		{ id = "c3", title = "Make the date helpers pass the slow suite", agent = "cursor", harness = "cursor" },
	} do
		table.insert(now.chats, { id = c.id, title = c.title, project = "atlas", device = "mac", branch = `compare/{c.id}`, updated = t, created = t - HOUR, agent = c.agent, harness = c.harness })
	end
	sessions.now:set(now)
end
fill()
stub.say("ready")
compare.refresh()

local function command(id: string, title: string, run: () -> ())
	ui.command { id = `compare.{id}`, title = title, run = run }
end
command("go", "Compare: open the comparison", function()
	route.compare(stub.ID)
end)
for name in stub.STATES do
	command(`state.{name}`, `Compare: it stands {name}`, function()
		stub.say(name)
		compare.refresh()
	end)
end
command("state.verdict_done_picked", "Compare: recommended, then one continued", function()
	stub.say("verdict_done", "picked")
	compare.refresh()
end)
command("state.running_four", "Compare: four models at work", function()
	stub.say("four", "running")
	compare.refresh()
end)
for _, action in { "diff", "judge", "pick" } do
	command(`fail.{action}`, `Compare: the next {action} fails`, function()
		stub.fail(action)
	end)
end
command("cut", "Compare: the engine cuts the changes short", function()
	stub.cut(true)
end)
command("none", "Compare: there is none", function()
	stub.say("none")
	compare.refresh()
end)
command("old_here", "Compare: this Wavex doesn't compare", function()
	fill(false)
	compare.refresh()
end)
command("unfold", "Compare: its chats unfolded in the sidebar", function()
	require("@app/screens/shell/compare_rows").toggle(stub.ID, true)
end)

return shell
