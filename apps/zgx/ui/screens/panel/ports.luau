-- Which computer `localhost` means in a browser tab: the one its chat runs on, or the one the person picked for the tab. Another computer's port is opened here by the engine (src/device_ports.rs) and held for as long as the tab lasts.

local api = require("@app/screens/panel/browser_api")
local sessions = require("@app/account/sessions")
local boxes = require("@app/account/boxes")
local data = require("@app/screens/panel/browser_data")

local M = {}

export type Said = { state: string, port: number?, why: string? }
type Hold = { device: string, port: number }

M.said = ui.shared("device_ports", {} :: { [string]: Said })
-- The Boxes that went while the app ran, and the last address the host kept a page from (src/box_web.rs).
M.gone = ui.shared("box_web_gone", {} :: { string })
M.refused = ui.shared("box_web_refused", nil :: { web: string?, url: string, n: number }?)

local HERE = "here"
local picked = ui.state("panel_ports_picked", {} :: { [string]: string })
local holds = ui.state("panel_ports_holds", {} :: { [string]: { Hold } })
local window = ui.state("panel_ports_window", "")
if window:peek() == "" then
	window:set(`{os.time()}-{math.random(1, 2147483647)}`)
end

-- What the host is asked; tests stand in for it (ui/panel_fixture.luau).
function M.tell(action: string, arg: { [string]: any })
	ui.invoke(action, arg)
end

-- What the host answers at once. Nothing said is nothing kept: a Box's page then leaves nothing behind, and the host still keeps it apart.
function M.ask(name: string, arg: any?): any
	local ok, answer = pcall(ui.call_sync, name, arg)
	return if ok then answer else nil
end

local function holder(tab: string): string
	return `{window:peek()}:{tab}`
end

function M.chat_device(session: any): string?
	local id = if type(session) == "table" then session.id else session
	if type(id) ~= "string" then
		return nil
	end
	local now = sessions.now:get()
	for _, list in { now.chats, now.archived or {} } do
		for _, c in list do
			if c.id == id then
				return c.device
			end
		end
	end
	for _, list in now.children or {} do
		for _, c in list do
			if c.id == id then
				return c.device
			end
		end
	end
	return nil
end

local function away(device: string?): string?
	if not device or device == "" or device == sessions.now:get().here then
		return nil
	end
	-- A Box is never this computer, listed or not.
	if boxes.is_box(device) then
		return device
	end
	for _, d in sessions.devices:get() do
		if d.id == device then
			return if d.here then nil else device
		end
	end
	return nil
end

-- The other computer a tab's `localhost` is on, or nothing when it is this one.
function M.device(tab: string, session: any): string?
	local own = picked:get()[tab]
	if own == HERE then
		return nil
	end
	return away(own or M.chat_device(session))
end

-- The computer whose Wavex a device's ports come through: for a Box the one that keeps it.
function M.updated_on(device: string): string
	return M.name(boxes.keeper(device) or device)
end

function M.name(device: string): string
	for _, d in sessions.devices:get() do
		if d.id == device then
			return boxes.called(d)
		end
	end
	return if boxes.is_box(device) then boxes.device_name(device) else device
end

-- The web profile a tab's pages load in: the person's own, or that of the Box the tab is on, so a Box's pages and sign-ins are apart from everyone else's. Nothing while that can't be said yet, and then no page is made.
M.GONE = "gone"
function M.profile(tab: string, session: any): string?
	local own = picked:get()[tab]
	local device = if own == HERE then nil else own or M.chat_device(session)
	if boxes.provider_at(device) then
		return nil
	end
	if not boxes.is_box(device) then
		return data.profile()
	end
	if table.find(M.gone:get(), device :: string) then
		return M.GONE
	end
	local now = boxes.now:get()
	if not now.known and not now.outdated then
		return nil
	end
	local box = boxes.on_device(device)
	if box and boxes.keeper(device) then
		-- Another computer's has no profile of its own here, and the host is never told of one.
		return `{data.EPHEMERAL}{device}`
	elseif box then
		return M.ask("box_web.profile", device) or `{data.EPHEMERAL}{device}`
	end
	if sessions.now:get().state ~= "ready" then
		return nil
	end
	for _, d in sessions.devices:get() do
		if d.id == device then
			return `{data.EPHEMERAL}{device}`
		end
	end
	return M.GONE
end

-- Says whose page is about to be made, before it is: the host holds it to that from its first request. Answers the profile it is made in.
function M.page(web: string, profile: string): string
	local box = data.box_of(profile)
	local kept = M.ask("box_web.page", { web = web, device = box })
	return if box then kept or "ephemeral" else profile
end

function M.closed(web: string)
	M.ask("box_web.closed", web)
end

export type Judged = { is: "open" | "box" | "taken" | "settling" | "gone", device: string? }

-- Whether a page may go to an address, as the host would have it.
function M.judge(web: string, url: string): Judged
	local known: { string } = {}
	for _, b in boxes.now:peek().boxes do
		table.insert(known, b.deviceId)
	end
	-- Names alone: an address on one of another computer's Boxes is told as theirs.
	for _, now in boxes.elsewhere:peek() do
		for _, b in now.boxes do
			table.insert(known, b.deviceId)
		end
	end
	for _, d in sessions.devices:peek() do
		if boxes.is_box(d.id) and not table.find(known, d.id) then
			table.insert(known, d.id)
		end
	end
	return M.ask("box_web.judge", { web = web, url = url, devices = known }) or { is = "open" }
end

-- An address here as it reads on the device whose port answers at it.
function M.there(device: string, url: string): string
	local port = api.local_port(url)
	for key, said in M.said:peek() do
		if port and said.state == "open" and said.port == port and string.sub(key, 1, #device + 1) == `{device}:` then
			return api.with_port(url, tonumber(string.sub(key, #device + 2)) or port)
		end
	end
	return url
end

-- A Box among others is told by its chat: they are all called the same.
local function told_apart(device: { id: string, name: string }): string
	local name = boxes.called(device)
	local box = boxes.on_device(device.id)
	if box and box.chatId then
		for _, c in sessions.now:get().chats do
			if c.id == box.chatId and c.title and c.title ~= "" then
				return `{name} · {c.title}`
			end
		end
	end
	return name
end

-- The computers to pick from: those that are on, and the one picked.
function M.others(current: string?): { { id: string, name: string } }
	local out = {}
	for _, d in sessions.devices:get() do
		if not d.here and (d.online or d.id == current) then
			table.insert(out, { id = d.id, name = told_apart(d) })
		end
	end
	return out
end

function M.release(tab: string)
	if holds:peek()[tab] then
		holds:set_key(tab, nil)
		M.tell("ports.release", { holder = holder(tab) })
	end
end

function M.pick(tab: string, device: string?)
	M.release(tab)
	picked:set_key(tab, device or HERE)
end

function M.inherit(from: string, to: string)
	picked:set_key(to, picked:peek()[from])
end

function M.forget(tab: string)
	M.release(tab)
	picked:set_key(tab, nil)
end

function M.at(device: string, port: number): Said
	return M.said:get()[`{device}:{port}`] or { state = "opening" }
end

function M.holds(tab: string, device: string, port: number): boolean
	for _, h in holds:peek()[tab] or {} do
		if h.device == device and h.port == port then
			return true
		end
	end
	return false
end

-- `again` asks the other computer anew, though the port stands open here.
function M.hold(tab: string, device: string, port: number, again: boolean?)
	if not M.holds(tab, device, port) then
		local next = table.clone(holds:peek()[tab] or {})
		table.insert(next, { device = device, port = port })
		holds:set_key(tab, next)
	end
	M.tell("ports.hold", { holder = holder(tab), device = device, port = port, again = again == true })
end

-- Whether a port here is one that a tab's held port answers at.
function M.ours(tab: string, port: number): boolean
	for _, h in holds:peek()[tab] or {} do
		local said = M.said:peek()[`{h.device}:{h.port}`]
		if said and said.state == "open" and said.port == port then
			return true
		end
	end
	return false
end

-- An address as it reads on the other computer: where its port was taken here, the page is at another one.
function M.shown(tab: string, url: string): string
	local port = api.local_port(url)
	if not port then
		return url
	end
	for _, h in holds:peek()[tab] or {} do
		local said = M.said:peek()[`{h.device}:{h.port}`]
		if said and said.state == "open" and said.port == port and h.port ~= port then
			return api.with_port(url, h.port)
		end
	end
	return url
end

-- A link to `localhost` in a chat that runs on another computer: only Wavex's own browser gets there.
function M.elsewhere(session: any, url: string): boolean
	return api.local_port(url) ~= nil and away(M.chat_device(session)) ~= nil
end

return M
