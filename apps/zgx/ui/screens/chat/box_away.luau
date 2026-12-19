-- What a tab shows while the Box it works in doesn't run: how the Box stands, and the button that gets it going. Files and terminals are in the Box, so there is nothing to ask for until then.

local ds = require("@ds")
local boxes = require("@account/boxes")
local BoxMachine = require("@app/screens/chat/box_machine")

local M = {}

-- What the Box a target (screens/files/paths) is in says of itself; nothing once it runs, or where there is none.
function M.said(target: any): BoxMachine.Banner?
	if not target then
		return nil
	end
	local box = boxes.shown({ id = target.chat, device = target.device, box = target.box })
	if not box or box.state == "running" then
		return nil
	end
	if box.state == "away" then
		-- A title, so without the sentence's full stop.
		local why = string.gsub(string.gsub(box.unreached or "", "%.$", ""), "。$", "")
		return { text = why, detail = BoxMachine.back(box) }
	elseif box.state == "asking" then
		return { text = ui.t("chat.box.asking", { device = box.keeper or "" }):get() }
	end
	local said = BoxMachine.banner(box, { doing = if target.device then boxes.doing:get()[target.device] else nil })
	if said and box.state == "stopped" and said.action and not said.detail then
		said.text = ui.t("chat.box.stopped_short"):get()
	end
	return said
end

function M.View(props: { target: () -> any, icon: string }): Node
	local function said(): any
		return M.said(props.target()) or {}
	end
	return ui.column { id = "box-away", w_full = true, grow = 1, min_h = 0, ui.presence(function(): string
		local now = said()
		return `{if now.detail then "why" else "plain"}|{now.action or ""}`
	end, function(shown: string): Node
		local why, action = string.match(shown, "^(%a+)|(.*)$")
		return ds.EmptyState {
			icon = props.icon :: any,
			size = "sm",
			fill = true,
			title = function(): string
				return said().text or ""
			end,
			body = if why == "why"
				then function(): string
					return said().detail or ""
				end
				else nil,
			action = if action == ""
				then nil
				else {
					label = action :: any,
					on_click = function()
						local target = props.target()
						if target and target.device then
							boxes.get_going(target.device)
						end
					end,
				},
		}
	end, { w_full = true, grow = 1, min_h = 0 }) }
end

return M
