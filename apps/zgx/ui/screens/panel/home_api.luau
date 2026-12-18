-- The panel home's host calls (src/session_home.rs), one place, so a fixture stands in for them.

local M = {}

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

-- `device` is the computer that keeps the project, `box` the Box of the chat that asks, if it is in one.
function M.actions(space: string, device: string?, box: string?): any
	return call("home.actions", { space = space, device = device, box = box })
end

function M.save_action(space: string, device: string?, draft: { [string]: any }, box: string?): any
	local arg = table.clone(draft)
	arg.space, arg.device, arg.box = space, device, box
	return call("home.save_action", arg)
end

function M.delete_action(space: string, device: string?, id: string, box: string?): any
	return call("home.delete_action", { space = space, device = device, id = id, box = box })
end

-- Settles with the terminal it runs in, which is in the Box where there is one.
function M.run_action(space: string, chat: string, device: string?, id: string, box: string?): any
	return call("home.run_action", { space = space, chat = chat, device = device, id = id, box = box })
end

return M
