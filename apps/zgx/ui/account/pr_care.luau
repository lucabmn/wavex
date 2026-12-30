--!strict
-- Pull requests the chats look after (target/polish/VERTRAG-PR.md, host actions of apps/zgx/src/pr_care.rs), as the
-- shell reads them outside the GitHub plugin: every pull request of a device's chats, a chat's care, and a review.
-- A device without them (no `pr-care-v1`, or an older Wavex) answers with an error, which callers take as nothing.

local M = {}

-- What every call returns: the host's promise, or one that fails at once where the host has no such action.
local function call(name: string, args: { [string]: any }): any
	local ok, promise = pcall(ui.call, name, args)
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

local function on(device: string?): any
	return if device then device else ui.null
end

-- Every pull request of the chats of `device` (nil: this one), as a list of PrCare.
function M.list(device: string?): any
	return call("pr_care.list", { target_device_id = on(device) })
end

-- Turns a chat's care for its pull request on or off.
function M.set(chat: string, care: string, device: string?): any
	return call("pr_care.set", { chat_id = chat, care = care, target_device_id = on(device) })
end

-- An agent reviews the pull request `repo`#`number`.
function M.review(repo: string, number: number, project: string?, device: string?): any
	return call("reviews.start", {
		target = { kind = "pr", repo = repo, number = number },
		project_id = if project then project else ui.null,
		target_device_id = on(device),
	})
end

return M
