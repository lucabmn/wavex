-- The main window's shortcuts, one list: what the shell's commands are made from (screens/shell/init, each its `ui.command`, its menu item and its key) and what S

export type Key = {
	id: string,
	title: string,
	key: string,
	group: string,
	menu: string,
	reserved: boolean?,
	rule: boolean?,
	elsewhere: boolean?,
}

local M = {}

M.LIST = {
	{ id = "shell.new_chat", title = "New chat", key = "cmd+n", group = "Sessions", menu = "File", reserved = true },
	{ id = "shell.new_project", title = "New project", key = "cmd+shift+n", group = "Sessions", menu = "File", reserved = true },
	{ id = "shell.archive", title = "Archive session", key = "cmd+shift+a", group = "Sessions", menu = "File", reserved = true },
	{ id = "shell.pin", title = "Pin or unpin this session", key = "cmd+shift+p", group = "Sessions", menu = "File", reserved = true },
	{ id = "shell.model_picker", title = "Choose model", key = "cmd+/", group = "Sessions", menu = "View", reserved = true },
	{ id = "shell.toggle_sidebar", title = "Toggle sidebar", key = "cmd+b", group = "Panels", menu = "View", reserved = true },
	{ id = "shell.toggle_files", title = "Toggle panel", key = "cmd+r", group = "Panels", menu = "View", reserved = true },
	{ id = "shell.toggle_files_tab", title = "Toggle files", key = "cmd+e", group = "Panels", menu = "View", reserved = true },
	{ id = "shell.toggle_terminal", title = "Toggle terminal", key = "cmd+j", group = "Panels", menu = "View", reserved = true },
	{ id = "panel.annotate", title = "Annotate Element", key = "cmd+shift+i", group = "Panels", menu = "View", elsewhere = true },
	{ id = "panel.new_browser_tab", title = "New Browser Tab", key = "cmd+t", group = "Panels", menu = "File", elsewhere = true },
	{ id = "panel.focus_address", title = "Open Location", key = "cmd+l", group = "Panels", menu = "View", elsewhere = true },
	{ id = "panel.reload_page", title = "Reload Page", key = "cmd+shift+r", group = "Panels", menu = "View", elsewhere = true },
	{ id = "shell.next_session", title = "Next session", key = "ctrl+tab", group = "Go", menu = "Go", reserved = true },
	{ id = "shell.previous_session", title = "Previous session", key = "ctrl+shift+tab", group = "Go", menu = "Go", reserved = true },
} :: { Key }
for i = 1, 9 do
	table.insert(M.LIST, { id = `shell.session_{i}`, title = `Session {i}`, key = `cmd+{i}`, group = "Go", menu = "Go", reserved = true })
end
-- What a message does when it's sent while the agent works (the composer makes them, screens/chat/composer): queued for after the turn, steered into it at its next step, or sent at once in its place. Enter queues, as it always did.
table.insert(M.LIST, { id = "chat.send_queue", title = "Send while working: queue", key = "alt+enter", group = "Sessions", menu = "Edit", elsewhere = true })
table.insert(M.LIST, { id = "chat.send_steer", title = "Send while working: steer", key = "enter", group = "Sessions", menu = "Edit", elsewhere = true })
table.insert(M.LIST, { id = "chat.send_interrupt", title = "Send while working: interrupt", key = "cmd+alt+enter", group = "Sessions", menu = "Edit", elsewhere = true })
-- The agents' own pages.
table.insert(M.LIST, { id = "shell.office", title = "Overview", key = "cmd+shift+o", group = "Go", menu = "Go", rule = true })
table.insert(M.LIST, { id = "shell.tasks", title = "Tasks", key = "", group = "Go", menu = "Go" })
table.insert(M.LIST, { id = "shell.devices", title = "Devices", key = "", group = "Go", menu = "Go" })
table.insert(M.LIST, { id = "shell.usage", title = "Activity & usage", key = "", group = "Go", menu = "Go" })
for _, k in
	{
		{ id = "shell.palette", title = "Search", key = "cmd+k", group = "App", menu = "File", reserved = true },
		{ id = "shell.check_updates", title = "Check for Updates…", key = "", group = "App", menu = "Application", rule = true },
		{ id = "shell.settings", title = "Settings", key = "cmd+,", group = "App", menu = "Application", reserved = true },
		{ id = "shell.find", title = "Find", key = "cmd+f", group = "App", menu = "Edit" },
		{ id = "shell.dictate", title = "Hold to dictate", key = "cmd+d", group = "App", menu = "Edit", elsewhere = true },
		{ id = "shell.close", title = "Close", key = "cmd+w", group = "App", menu = "File", reserved = true },
		{ id = "shell.reload", title = "Reload Wavex", key = "", group = "App", menu = "View" },
		{ id = "shell.reload_interface", title = "Reload interface", key = "", group = "App", menu = "View" },
	} :: { Key }
do
	table.insert(M.LIST, k)
end

local by_id: { [string]: Key } = {}
for _, k in M.LIST do
	by_id[k.id] = k
end
function M.get(id: string): Key?
	return by_id[id]
end

M.bound = (if ui ~= nil then ui.persist("shell_keymap", {} :: { [string]: string }) else nil) :: State<{ [string]: string }>

function M.combo(id: string): string
	local own = if M.bound then M.bound:get()[id] else nil
	if own ~= nil then
		return own
	end
	local k = by_id[id]
	return if k then k.key else ""
end
function M.key(id: string): () -> string
	return function(): string
		return M.combo(id)
	end
end
function M.customized(id: string): boolean
	return M.bound:get()[id] ~= nil
end
function M.bind(id: string, combo: string)
	local map = table.clone(M.bound:peek())
	local k = by_id[id]
	map[id] = if k and k.key == combo then nil else combo
	M.bound:set(map)
end
function M.reset(id: string)
	if M.bound:peek()[id] ~= nil then
		M.bind(id, (by_id[id] :: Key).key)
	end
end
function M.reset_all()
	if next(M.bound:peek()) ~= nil then
		M.bound:set({})
	end
end
-- The three ways to send while the agent works, by their shortcut's id.
M.SENDS = { queue = "chat.send_queue", steer = "chat.send_steer", interrupt = "chat.send_interrupt" }

-- Whether a key event is the shortcut `combo` ("cmd+alt+enter"): every modifier it names held, and no other. ⌘ is Ctrl off the Mac.
function M.matches(combo: string, e: any): boolean
	if combo == "" or type(e) ~= "table" or type(e.key) ~= "string" then
		return false
	end
	local want = { cmd = false, ctrl = false, alt = false, shift = false }
	local key = ""
	for part in string.gmatch(string.lower(combo), "[^+]+") do
		if want[part] ~= nil then
			want[part] = true
		else
			key = part
		end
	end
	local named = ({ enter = "enter", ["return"] = "enter", space = " ", esc = "escape", escape = "escape", tab = "tab" } :: { [string]: string })[key] or key
	if string.lower(e.key) ~= named then
		return false
	end
	local cmd = e.cmd == true or e.meta == true
	return cmd == (want.cmd or want.ctrl) and (e.alt == true) == want.alt and (e.shift == true) == want.shift
end

-- The three ways, the ones the person bound first: a key they gave one way wins over the default another way still has.
local function sends_in_order(): { { how: string, combo: string } }
	local own, rest = {}, {}
	for _, how in { "steer", "queue", "interrupt" } do
		local id = M.SENDS[how]
		table.insert(if M.customized(id) then own else rest, { how = how, combo = M.combo(id) })
	end
	for _, r in rest do
		table.insert(own, r)
	end
	return own
end

-- How a key event sends while the agent works, if it is one of the three: the person's own keys, else the defaults.
function M.send_how(e: any): string?
	for _, s in sends_in_order() do
		if M.matches(s.combo, e) then
			return s.how
		end
	end
	return nil
end

-- What the send key and the send button do while the agent works: the way bound to Enter (steer, as it came), else queue.
function M.send_default(): string
	for _, s in sends_in_order() do
		if s.combo == "enter" then
			return s.how
		end
	end
	return "queue"
end

-- "Enter steers", as it comes: Enter steers and ⌥Enter queues. Turned off, Enter queues and ⌥Enter steers.
function M.enter_steers(): boolean
	return M.send_default() == "steer"
end
function M.set_enter_steers(on: boolean)
	if on then
		M.reset(M.SENDS.steer)
		M.reset(M.SENDS.queue)
		if M.combo(M.SENDS.interrupt) == "enter" then
			M.reset(M.SENDS.interrupt)
		end
	else
		local map = table.clone(M.bound:peek())
		map[M.SENDS.steer] = "alt+enter"
		map[M.SENDS.queue] = "enter"
		M.bound:set(map)
	end
end

function M.owner(combo: string, id: string?): string?
	local owner = ui.shortcut_owner(combo)
	return if owner ~= id then owner else nil
end

function M.title(k: Key): string
	local n = string.match(k.id, "^shell%.session_(%d+)$")
	if n then
		return ui.t("shell.keys.title.session_n", { i = n }):get()
	end
	local key = `shell.keys.title.{(string.gsub(k.id, "%.", "_"))}`
	local said = ui.t(key):get()
	return if said == key then k.title else said
end

local GROUPS: { [string]: string } = {
	Sessions = "shell.keys.group.sessions",
	Panels = "shell.keys.group.panels",
	Go = "shell.keys.group.go",
	App = "shell.keys.group.app",
}
function M.group_title(group: string): string
	local key = GROUPS[group]
	return if key then ui.t(key):get() else group
end

return M
