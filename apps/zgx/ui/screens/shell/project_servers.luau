--!strict
local sessions = require("@account/sessions")
local boxes = require("@account/boxes")
local browser = require("@app/screens/panel/browser_api")
local locale = require("@ds/locale")
local feed = ui.shared("project_servers", nil :: any)
local M = {}

type Server = { url: string, port: number, device: string, here: boolean }
type Index = { [string]: { Server } }

local function port(n: any): boolean
	return type(n) == "number" and n % 1 == 0 and n > 0 and n <= 65535
end

-- Construct origins only. A peer's localhost is never the viewer's localhost.
local function origin(row: any, here: boolean): string?
	if not port(row.port) then
		return nil
	end
	if row.hostname ~= nil or row.proxy ~= nil then
		if type(row.hostname) == "string" and port(row.proxy)
			and row.hostname:match("^[a-z0-9%-]+%.[a-z0-9%-]+%.localhost$") then
			return `http://{row.hostname}:{row.proxy}`
		end
	elseif here and row.port >= 1024 and type(row.https) == "boolean" then
		return `{if row.https then "https" else "http"}://localhost:{row.port}`
	end
	return nil
end

local function label(s: Server): string
	return locale.s("ds.sidebar.open_dev_server", { device = s.device, port = tostring(s.port) })
end

function M.for_groups(groups: () -> { [string]: string })
	local index = ui.computed(function(): Index
		local out: Index = {}
		local rows = feed:get()
		if type(rows) ~= "table" or #rows == 0 then
			return out
		end
		local now = sessions.now:get()
		local of = groups()
		local chats: { [string]: any } = {}
		local names: { [string]: string } = {}
		for _, d in now.devices do
			names[d.id] = boxes.called(d)
		end
		for _, c in now.chats do
			chats[c.id] = c
		end
		for _, row in rows :: { any } do
			local c = chats[row.chat]
			local project = c and c.project and of[c.project]
			if project and row.device == c.device and names[row.device] then
				local here = row.device == now.here
				local url = origin(row, here)
				if url then
					out[project] = out[project] or {}
					table.insert(out[project], { url = url, port = row.port, device = names[row.device], here = here })
				end
			end
		end
		for _, list in out do
			table.sort(list, function(a, b)
				if a.here ~= b.here then
					return a.here
				end
				return a.url < b.url
			end)
		end
		return out
	end)

	local function open(id: string, url: string)
		for _, s in index:get()[id] or {} do
			if s.url == url then
				browser.open_externally(s.url)
				return
			end
		end
	end

	local function key(s: Server): string
		return `{s.url} {s.port} {s.device}`
	end

	local function badge(id: string, device: string?): Node
		return ui.presence(function(): string?
			for _, s in index:get()[id] or {} do
				if not device or device == s.device then
					return key(s)
				end
			end
			return nil
		end, function(selected: string): Node
			for _, s in index:get()[id] or {} do
				if key(s) == selected then
					return ui.button {
						label = label(s),
						tooltip = label(s),
						on_click = function()
							open(id, s.url)
						end,
						shrink = 0, h = 20, px = "$space.1", gap = "$space.1", items = "center",
						cursor = "pointer", rounded = "$radius.md", bg = "$wavex.tone.success.wash",
						hover = { bg = "$hover" }, active = { bg = "$pressed" },
						ui.div { w = 6, h = 6, rounded = "$radius.full", bg = "$success" },
						ui.text { `:{s.port}`, tabular = true, text_size = "$font.size.xs", color = "$wavex.tone.success.ink" },
					}
				end
			end
			return ui.div {}
		end)
	end

	local function add_entries(id: string, entries: { any })
		for _, s in index:get()[id] or {} do
			table.insert(entries, 1, {
				label = label(s),
				icon = "global",
				on_select = function()
					open(id, s.url)
				end,
			})
		end
	end

	return { badge = badge, add_entries = add_entries }
end

return M
