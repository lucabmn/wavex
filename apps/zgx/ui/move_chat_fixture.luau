-- The shell with "Move to…" in a chat's menus and the palette, and the dialog that moves it, on ui/move_chat_stub.luau's stand-in for the `move.*` host actions.
-- `move.open` opens the dialog for "Tidy the tests" (to Studio); `move.plan.<name>` picks what the plan says before (see the stub's PLANS); `move.slow`, `move.plan_fails`, `move.plan_offline` and `move.start_fails` make the next ask or start go wrong; `move.old_here` makes this Wavex one that doesn't move chats; `move.go` opens the chat.

local shell = require("@app/shell_fixture")
local stub = require("@app/move_chat_stub")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local move = require("@app/screens/chat/move")

local function devices(here_moves: boolean?)
	local now = table.clone(sessions.now:peek() :: any)
	now.devices = stub.devices(here_moves)
	sessions.now:set(now)
end
devices()

local function command(id: string, title: string, run: () -> ())
	ui.command { id = `move.{id}`, title = title, run = run }
end

for name in stub.PLANS do
	command(`plan.{name}`, `Move: the plan says {name}`, function()
		stub.say(name)
	end)
end
command("open", "Move: open the dialog for Tidy the tests", function()
	move.open(stub.CHAT)
end)
command("open_any", "Move: open the dialog without a device picked", function()
	move.open(stub.CHAT, nil)
end)
command("go", "Move: open Tidy the tests", function()
	route.open_session(stub.CHAT)
end)
command("slow", "Move: the next plan never comes", function()
	stub.plan_fails("slow")
end)
command("plan_fails", "Move: the next plan fails", function()
	stub.plan_fails("failed")
end)
command("plan_offline", "Move: the chat's device is offline", function()
	stub.plan_fails("offline")
end)
command("start_fails", "Move: the next start is refused", function()
	stub.start_fails()
end)
command("turn_began", "Move: a reply began since the plan; the next start is refused for it", function()
	stub.start_fails("turn")
end)
command("old_here", "Move: this Wavex doesn't move chats", function()
	devices(false)
end)
command("under_way", "Move: Tidy the tests is moving", function()
	stub.at("sending", 12 * 1024 * 1024, 40 * 1024 * 1024)
end)

return shell
