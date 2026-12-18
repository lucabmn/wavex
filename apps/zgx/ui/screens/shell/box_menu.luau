-- What a chat's menu offers for its Box: start, stop, and its branch copied into this computer's project. Deleting goes with the chat (screens/shell/sidebar).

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

function M.copy(chat: string)
	local toast = ds.toast.show { title = locale.s("boxes.toast.copying"), tone = "neutral" }
	boxes.copy(chat):after(function(copied: any)
		if toast then
			ds.toast.dismiss(toast)
		end
		ds.toast.show {
			title = locale.s("boxes.toast.copied"),
			body = locale.s("boxes.toast.copied_body", { branch = copied.branch or "", n = tonumber(copied.commits) or 0 }),
			tone = "success",
		}
	end, function(error: any)
		if toast then
			ds.toast.dismiss(toast)
		end
		ds.toast.show { title = locale.s("boxes.toast.copy_failed"), body = boxes.failure(error), tone = "danger" }
	end)
end

-- `device` finds it for a side chat, which runs in its chat's Box.
function M.entries(chat: string, device: string?): { any }
	local box = boxes.of_chat(chat) or boxes.on_device(device)
	if not box or box.state == "creating" then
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
			label = locale.s("boxes.menu.copy"),
			icon = "laptop",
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
	for _, id in ids do
		local box = boxes.of_chat(id)
		if box then
			n += 1
			work += if box.state == "creating" then 0 else 1
		end
	end
	if n == 0 then
		return nil
	end
	return locale.s(if work > 0 then "boxes.delete.with_chat_lost" else "boxes.delete.with_chat", { n = n })
end

return M
