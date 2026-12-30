--!strict
-- Models a newer one of the same agent has replaced (`old`, told by the host) stay out of the lists until the person asks for them, agent by agent.
-- One they starred, or have chosen, stays in reach either way.

export type Aged = { value: string, harness: string, old: boolean? }

local M = {}

M.favorites = ui.persist("model_favorites", {} :: { [string]: boolean })
local asked = ui.persist("model_older_shown", {} :: { [string]: boolean })

function M.shown(harness: string): boolean
	return asked:get()[harness] == true
end

function M.toggle(harness: string)
	local now = table.clone(asked:peek())
	now[harness] = if now[harness] then nil else true
	asked:set(now)
end

function M.visible(m: Aged, chosen: boolean?): boolean
	return not m.old or chosen == true or M.shown(m.harness) or M.favorites:get()[m.value] == true
end

return M
