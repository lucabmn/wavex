--!strict
-- The command palette's pull requests (screens/shell/palette): those of every reachable device's chats, read once each
-- time the palette opens (account/pr_care `list`) and never waited on; a device that doesn't answer, or doesn't know how,
-- is simply left out. They are found by typing only: `#42`, `42`, `repo#42`, `owner/repo#42`, the title or the GitHub
-- address. One opens its chat with the pull request's page beside it. The chat open gets "Review this pull request" and
-- "Look after this pull request" (or "Stop looking after…"), the PR line's own ways. Typed `owner/repo#42` or a pasted
-- address that no chat has becomes "Open pull request owner/repo#42": its page beside the chat open, else the browser.

local locale = require("@ds/locale")
local toast = require("@ds/toast")
local links = require("@ds/links")
local sessions = require("@account/sessions")
local boxes = require("@account/boxes")
local pr_care = require("@account/pr_care")
local route = require("@app/screens/shell/route")
local boundary = require("@app/screens/shell/boundary")
local plugin_links = require("@app/screens/shell/plugin_links")

local M = {}

type Pr = { repo: string?, number: number, title: string?, url: string?, state: string? }
type Care = { chat_id: string, pr: Pr?, care: string? }

-- What each device said, by its id ("" for this one).
M.by_device = ui.state("shell_palette_prs", {} :: { [string]: { Care } })
local asked = 0

local function device_key(d: any): string
	return if d.here then "" else d.id
end

local function can(d: any): boolean
	return d.pr_care == true and (d.here == true or d.online ~= false)
end

-- Asks every device that keeps pull requests, once; answers land as they come.
function M.load()
	asked += 1
	local round = asked
	for _, d in sessions.devices:peek() do
		if can(d) then
			local key = device_key(d)
			pr_care.list(if d.here then nil else d.id):after(function(list: any)
				if round ~= asked or type(list) ~= "table" then
					return
				end
				local kept: { Care } = {}
				for _, c in list do
					if type(c) == "table" and type(c.chat_id) == "string" and type(c.pr) == "table" and type(c.pr.number) == "number" then
						table.insert(kept, c)
					end
				end
				local now = table.clone(M.by_device:peek())
				now[key] = kept
				M.by_device:set(now)
			end, function() end)
		end
	end
end

local function chats_by_id(): { [string]: any }
	local out: { [string]: any } = {}
	for _, c in sessions.now:get().chats do
		out[c.id] = c
	end
	return out
end

local function device_of(chat: any): any?
	if not chat then
		return nil
	end
	for _, d in sessions.devices:get() do
		if d.id == chat.device then
			return d
		end
	end
	return nil
end

local function address(pr: Pr): string?
	if type(pr.url) == "string" and pr.url ~= "" then
		return pr.url
	end
	return if pr.repo then `https://github.com/{pr.repo}/pull/{pr.number}` else nil
end

-- The chat with its pull request's page beside it, as the PR line's own link opens it.
local function open_beside(chat: string, pr: Pr)
	route.open_session(chat)
	local panel: any = boundary.load("@app/screens/panel")
	local url = address(pr)
	if panel and panel.open_plugin_tab and url then
		panel.open_plugin_tab(chat, {
			plugin = "github",
			kind = "github-pr",
			title = if pr.title and pr.title ~= "" then pr.title else `#{pr.number}`,
			icon = "pull-request",
			data = { url = url, number = pr.number, session = chat },
		})
	end
end

local function all(): { Care }
	local out: { Care } = {}
	for _, list in M.by_device:get() do
		for _, c in list do
			table.insert(out, c)
		end
	end
	return out
end

-- `owner/repo#42`, `repo#42` or a GitHub pull request's address, as typed.
function M.parse(q: string): (string?, number?, string?)
	local words = string.match(q, "^%s*(.-)%s*$") or ""
	local owner, name, n = string.match(words, "^https?://github%.com/([%w%-%._]+)/([%w%-%._]+)/pull/(%d+)")
	if owner then
		return `{owner}/{name}`, tonumber(n), `{owner}/{name}`
	end
	owner, name, n = string.match(words, "^([%w%-%._]+)/([%w%-%._]+)#(%d+)$")
	if owner then
		return `{owner}/{name}`, tonumber(n), `{owner}/{name}`
	end
	return nil, nil, nil
end

-- Whether what is typed means a pull request beyond doubt: `#42`, `42`, `repo#42`, `owner/repo#42` or its address. Only
-- then do pull requests lead; a name or a title a chat shares leaves the chats first, as Enter took them before.
function M.means_pr(q: string): boolean
	local words = string.match(q, "^%s*(.-)%s*$") or ""
	return string.match(words, "^#?%d+$") ~= nil
		or string.match(words, "^[%w%-%._]+#%d+$") ~= nil
		or M.parse(words) ~= nil
end

-- Every pull request a chat has, found by typing only.
function M.items(): { any }
	local chats = chats_by_id()
	local out: { any } = {}
	local section = locale.s("shell.palette.pull_requests")
	for _, c in all() do
		local pr = c.pr :: Pr
		local chat = chats[c.chat_id]
		if chat then
			local repo = pr.repo or ""
			local name = string.match(repo, "/(.+)$") or repo
			local d = device_of(chat)
			local where = if d then boxes.called(d) else nil
			local title = pr.title or ""
			table.insert(out, {
				id = `pr:{repo}#{pr.number}:{c.chat_id}`,
				label = if title ~= "" then `#{pr.number} {title}` else `#{pr.number}`,
				section = section,
				icon = if pr.state == "merged" then "git-merge" elseif pr.state == "closed" then "pull-request-closed" elseif pr.state == "draft" then "pull-request-draft" else "pull-request",
				hint = if where then `{chat.title} · {where}` else chat.title,
				keywords = `{repo}#{pr.number} {name}#{pr.number} {address(pr) or ""} {repo} pull request pr`,
				searched = true,
				leads = M.means_pr,
				verb = locale.s("shell.palette.open"),
				run = function()
					open_beside(c.chat_id, pr)
				end,
			})
		end
	end
	return out
end

-- The chat open's own pull request: review it, and look after it or stop.
function M.actions(chat_id: string): { any }
	local chat = chats_by_id()[chat_id]
	local d = device_of(chat)
	if not (chat and d and d.pr_care == true) then
		return {}
	end
	local mine: Care? = nil
	for _, c in all() do
		if c.chat_id == chat_id then
			mine = c
		end
	end
	if not mine then
		return {}
	end
	local c = mine :: Care
	local pr = c.pr :: Pr
	local device = if d.here then nil else d.id
	local section = locale.s("shell.palette.actions")
	local out: { any } = {}
	if pr.repo then
		table.insert(out, {
			id = "a-pr-review",
			label = locale.s("shell.palette.pr_review"),
			section = section,
			icon = "pull-request",
			keywords = "review agent findings code pull request pr",
			run = function()
				pr_care.review(pr.repo :: string, pr.number, chat.project, device):after(function()
					toast.show { title = locale.s("shell.palette.pr_review_started") }
					open_beside(chat_id, pr)
				end, function(err: any)
					toast.show { title = locale.s("shell.palette.pr_failed"), body = if type(err) == "table" and err.message then err.message else tostring(err), tone = "danger" }
				end)
			end,
		})
	end
	local on = c.care == "on"
	table.insert(out, {
		id = if on then "a-pr-care-off" else "a-pr-care-on",
		label = locale.s(if on then "shell.palette.pr_care_off" else "shell.palette.pr_care_on"),
		section = section,
		icon = if on then "eye-closed" else "eye",
		keywords = "look after watch care checks reviews conflicts pull request pr",
		run = function()
			local want = if on then "off" else "on"
			pr_care.set(chat_id, want, device):after(function()
				-- Said at once here; the next read of the list says it too.
				local now = table.clone(M.by_device:peek())
				for key, list in now do
					local next_list = table.clone(list)
					for i, it in next_list do
						if it.chat_id == chat_id then
							local changed = table.clone(it)
							changed.care = want
							next_list[i] = changed
						end
					end
					now[key] = next_list
				end
				M.by_device:set(now)
			end, function(err: any)
				toast.show { title = locale.s("shell.palette.pr_failed"), body = if type(err) == "table" and err.message then err.message else tostring(err), tone = "danger" }
			end)
		end,
	})
	return out
end

-- A pull request typed or pasted that no chat has: its page beside the chat open, else GitHub in the browser.
function M.fallback(q: string): any?
	local repo, number = M.parse(q)
	if not (repo and number) then
		return nil
	end
	for _, c in all() do
		local pr = c.pr :: Pr
		if pr.number == number and string.lower(pr.repo or "") == string.lower(repo) then
			return nil
		end
	end
	local named = `{repo}#{number}`
	local url = `https://github.com/{repo}/pull/{number}`
	return {
		id = "a-open-pr",
		label = locale.s("shell.palette.open_pr", { name = named }),
		section = locale.s("shell.palette.pull_requests"),
		icon = "pull-request",
		verb = locale.s("shell.palette.open"),
		run = function()
			if not plugin_links.take(route.session:peek(), url) then
				links.open(url)
			end
		end,
	}
end

return M
