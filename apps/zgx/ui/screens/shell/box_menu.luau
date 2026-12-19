-- What a chat's menu offers for its Box: start, stop, and its branch copied into the project on the computer that keeps it. Deleting goes with the chat (screens/shell/sidebar).

local ds = require("@ds")
local locale = require("@ds/locale")
local boxes = require("@account/boxes")

local M = {}

local function failed(key: string, name: string): (why: string) -> ()
	return function(why: string)
		ds.toast.show { title = locale.s(key :: any, { name = name }), body = why, tone = "danger" }
	end
end

function M.start(box: boxes.Box)
	boxes.act(box.deviceId, if box.state == "failed" then "retry" else "start", nil, failed("boxes.toast.start_failed", boxes.name(box.provider)))
end

function M.stop(box: boxes.Box)
	boxes.act(box.deviceId, "stop", nil, failed("boxes.toast.stop_failed", boxes.name(box.provider)))
end

-- The words for this computer, or the same ones with the name of the other that keeps the Box.
local function there(key: string, on: string?, args: { [string]: any }?): string
	if not on then
		return locale.s(key :: any, args)
	end
	local all = table.clone(args or {})
	all.device = boxes.computer_name(on)
	return locale.s(`{key}_on` :: any, all)
end

function M.copy(chat: string)
	local box = boxes.of_chat(chat)
	local on = if box then boxes.keeper(box.deviceId) else nil
	local toast = ds.toast.show { title = there("boxes.toast.copying", on), tone = "neutral" }
	boxes.copy(chat):after(function(copied: any)
		if toast then
			ds.toast.dismiss(toast)
		end
		ds.toast.show {
			title = there("boxes.toast.copied", on),
			body = locale.s("boxes.toast.copied_body", { branch = copied.branch or "", n = tonumber(copied.commits) or 0 }),
			tone = "success",
		}
	end, function(error: any)
		if toast then
			ds.toast.dismiss(toast)
		end
		ds.toast.show { title = there("boxes.toast.copy_failed", on), body = boxes.failure(error, on), tone = "danger" }
	end)
end

-- `device` finds it for a side chat, which runs in its chat's Box.
function M.entries(chat: string, device: string?): { any }
	local box = boxes.of_chat(chat) or boxes.on_device(device)
	if not box or box.state == "creating" then
		return {}
	end
	local on = boxes.keeper(box.deviceId)
	-- Only the computer that keeps it can do any of this.
	if box.state == "away" or box.state == "asking" or boxes.unreached(on) then
		return {}
	end
	local out: { any } = {}
	local name = boxes.name(box.provider)
	local doing = boxes.doing:peek()[box.deviceId]
	if box.state == "running" then
		table.insert(out, {
			label = locale.s("boxes.menu.stop", { name = name }),
			icon = "stop",
			disabled = if doing and doing.busy then locale.s("boxes.menu.busy") else nil,
			on_select = function()
				M.stop(box)
			end,
		})
	else
		table.insert(out, {
			label = locale.s("boxes.menu.start", { name = name }),
			icon = "action-play",
			disabled = if doing and doing.busy then locale.s("boxes.menu.busy") else nil,
			on_select = function()
				M.start(box)
			end,
		})
	end
	if box.state ~= "failed" and box.chatId then
		table.insert(out, {
			label = there("boxes.menu.copy", on),
			icon = if on then "monitor" else "laptop",
			on_select = function()
				M.copy(box.chatId :: string)
			end,
		})
	end
	return out
end

-- The line a chat's deletion adds when its Box goes too. What is in it can't be told from here, so it says what would be lost.
function M.lost(ids: { string }): string?
	local n, work = 0, 0
	local here, others = false, {} :: { string }
	local later: { string } = {}
	for _, id in ids do
		local box = boxes.of_chat(id)
		if box then
			n += 1
			work += if box.state == "creating" then 0 else 1
			local on = boxes.keeper(box.deviceId)
			if not on then
				here = true
			elseif not table.find(others, on) then
				table.insert(others, on)
				if boxes.unreached(on) then
					table.insert(later, on)
				end
			end
		end
	end
	if n == 0 then
		return nil
	end
	local said: string
	if work == 0 then
		said = locale.s("boxes.delete.with_chat", { n = n })
	elseif #others == 0 then
		said = locale.s("boxes.delete.with_chat_lost", { n = n })
	elseif #others == 1 and not here then
		said = locale.s("boxes.delete.with_chat_lost_on", { n = n, device = boxes.computer_name(others[1]) })
	else
		said = locale.s("boxes.delete.with_chat_lost_several", { n = n })
	end
	if #later == 0 then
		return said
	end
	-- The chat goes now; its Box waits for the computer that keeps it.
	return `{said} {if #later == 1 then locale.s("boxes.delete.later_on", { device = boxes.computer_name(later[1]) }) else locale.s("boxes.delete.later")}`
end

return M
