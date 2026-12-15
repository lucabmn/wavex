-- The dock's Subagents tray with screens/chat/subagents unfolding its rows, fed by test states instead of the host: ui/tests/subagent_detail.test.luau drives it.
ui.theme.strict("warn")
local ds = require("@ds")
local Dock = require("@ds/composer_dock")
local Subagents = require("@app/screens/chat/subagents")
ds.setup()

local calls = ui.state("calls", {} :: { string })
local function call(what: string)
	calls:push(what)
end

local children = ui.state("test_subagent_children", {} :: { any })
local nested = ui.state("test_subagent_nested", {} :: { [string]: { any } })
local natives = ui.state("test_subagent_natives", {} :: { any })
local messages = ui.state("test_subagent_messages", {} :: { any })
local refuse = ui.state("test_subagent_refuse", false)

local function settled(): Subagents.Promise
	return {
		after = function(_self: any, done: (any) -> (), failed: ((any) -> ())?)
			if refuse:peek() then
				if failed then
					failed("offline")
				end
			else
				done(nil)
			end
		end,
	}
end

local source: Subagents.Source = {
	item = function(id: string, row: any): Subagents.Item?
		return Subagents.describe(id, {
			children = children:get(),
			of = function(c: string): { any }
				return nested:get()[c] or {}
			end,
			subagents = natives:get(),
			messages = messages:get(),
			row = if row then row:get() else nil,
		})
	end,
	open = function(id: string)
		call(`open:{id}`)
	end,
	send = function(item: Subagents.Item, text: string): Subagents.Promise
		call(`send:{item.target}:{text}`)
		return settled()
	end,
	retry = function(item: Subagents.Item): Subagents.Promise
		call(`retry:{item.target}`)
		return settled()
	end,
	copy = function(text: string)
		call(`copy:{text}`)
	end,
}

local tray = ui.state("test_subagent_tray", "agents" :: Dock.Tray?)
local tasks = ui.state("test_subagent_tasks", {} :: { Dock.Task })
ui.command {
	id = "subagent.preview", title = "subagent.preview",
	run = function()
		children:set({ { id = "k1", title = "Check file uploads", status = "working", preview = "Retrying the upload with a 10 MB file on a slow connection.", child_kind = "subagent" } })
		nested:set({ k1 = { { id = "g1", child_kind = "subagent", status = "working" }, { id = "g2", child_kind = "subagent", status = "done" } } })
		tasks:set({ { id = "chat:k1", kind = "agent", name = "Check file uploads", since = os.time() - 30, stops = true } })
		tray:set("agents")
	end,
}

return ui.column {
	w_full = true,
	h_full = true,
	p = "$space.4",
	justify = "end",
	Dock.Dock {
		tasks = tasks,
		open = tray,
		on_open_task = function(id: string)
			call(`row_open:{id}`)
		end,
		on_stop_task = function(id: string)
			call(`stop:{id}`)
		end,
		task_detail = function(id: string, row: State<Dock.Task>): Node
			return Subagents.Detail { id = id, row = row, source = source }
		end,
	},
	ds.toast.Host(),
}
