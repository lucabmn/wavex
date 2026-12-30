--!strict
-- The sidebar's rows of a comparison (account/compare): one row for it in place of its chats, which follow it, each by its model's name, while it is unfolded.
-- Its row's id is "compare:<id>": choosing it opens the comparison (shell/route.compare) and unfolds it; its menu folds it again.

local compare = require("@account/compare")

local M = {}

M.PREFIX = "compare:"

-- Unfolded comparisons, by id.
M.open = ui.persist("sidebar_compare_open", {} :: { [string]: boolean })

-- The comparison a row stands for, if it is one.
function M.id_of(row: string?): string?
	if type(row) ~= "string" or string.sub(row, 1, #M.PREFIX) ~= M.PREFIX then
		return nil
	end
	return string.sub(row, #M.PREFIX + 1)
end

function M.toggle(id: string, on: boolean?)
	local now = M.open:peek()[id] == true
	local want = if on == nil then not now else on
	if want ~= now then
		M.open:set_key({ id }, if want then true else nil)
	end
end

local KIND: { [string]: string } = { starting = "working", working = "working", needsYou = "input", done = "done", failed = "failed" }

-- How a comparison stands as one: someone asks first, then at work, then stopped, then done.
function M.status(c: compare.Comparison): string?
	local seen: { [string]: boolean } = {}
	for _, e in c.entries do
		seen[KIND[e.state] or "working"] = true
	end
	for _, k in { "input", "working", "failed", "done" } do
		if seen[k] then
			return k
		end
	end
	return nil
end

local function model_name(harness: string?, model: string?): string?
	-- The comparison page's naming, the catalog's names.
	local ok, page = pcall(require, "@app/screens/compare")
	return if ok then (page :: any).model_name(harness, model) else model
end

export type Pass = { rows: (self: Pass, chat: any, row: { [string]: any }) -> { { [string]: any } } }

-- One pass over the chats: what stands in each one's place. `chats`: all of them, to date each comparison by its newest.
function M.pass(chats: { any }): Pass
	local newest: { [string]: number } = {}
	local made: { [string]: number } = {}
	local of: { [string]: compare.Comparison } = {}
	for _, c in compare.all() do
		for _, e in c.entries do
			of[e.chat] = c
		end
	end
	for _, chat in chats do
		local c = of[chat.id]
		if c then
			newest[c.id] = math.max(newest[c.id] or 0, tonumber(chat.updated) or 0)
			made[c.id] = math.max(made[c.id] or 0, tonumber(chat.created) or 0)
		end
	end
	local placed: { [string]: boolean } = {}
	local open = M.open:get()
	local pass = {}
	function pass.rows(_self: Pass, chat: any, row: { [string]: any }): { { [string]: any } }
		local c = of[chat.id]
		if not c then
			return { row }
		end
		local out: { { [string]: any } } = {}
		local time, created = newest[c.id], made[c.id]
		if not placed[c.id] then
			placed[c.id] = true
			local working = 0
			for _, e in c.entries do
				working += if e.state == "starting" or e.state == "working" then 1 else 0
			end
			table.insert(out, {
				id = `{M.PREFIX}{c.id}`,
				title = if c.title and c.title ~= "" then c.title else c.prompt or "",
				status = M.status(c),
				time = time,
				created = created,
				subagents = working,
				project = row.project,
			})
		end
		if open[c.id] then
			local mine = table.clone(row)
			-- Each follows its comparison, named by its model.
			mine.time, mine.created, mine.shelf, mine.rank = time, created, nil, nil
			for _, e in c.entries do
				if e.chat == chat.id then
					mine.title = model_name(e.harness, e.model) or row.title
				end
			end
			table.insert(out, mine)
		end
		return out
	end
	return pass :: any
end

-- The menu of a comparison's row.
function M.menu(id: string, go: (id: string) -> ()): { any }
	local open = M.open:peek()[id] == true
	return {
		{
			label = ui.t("chat.compare.sidebar.open"):get(),
			icon = "split-columns",
			on_select = function()
				go(id)
			end,
		},
		{
			label = ui.t(if open then "chat.compare.sidebar.hide" else "chat.compare.sidebar.show"):get(),
			icon = if open then "collapse-arrows" else "expand-arrows",
			on_select = function()
				M.toggle(id)
			end,
		},
	}
end

-- The comparisons are asked for again as chats come and go: a new one's chats arrive with it.
local count = ui.computed(function(): number
	local ok, sessions = pcall(require, "@account/sessions")
	local now = if ok then (sessions :: any).now:get() else nil
	return if now and now.chats then #now.chats else 0
end)
ui.effect(function()
	count:get()
	compare.refresh()
end)

return M
