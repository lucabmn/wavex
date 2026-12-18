-- What a chat's composer offers as `@`, `/` and `$` are typed, for whichever composer shows that chat (the chat page's, a side chat's): the files of where it work

local files = require("@app/screens/files/api")
local sessions = require("@account/sessions")
local Carried = require("@app/screens/chat/carried")
local ChatLinks = require("@app/screens/chat/chat_links")
local locale = require("@ds/locale")
local mentions = require("@ds/composer_mentions")
local Draft = require("@ds/draft_text")
local prefs = require("@app/screens/settings/prefs")
local Invocations = require("@app/screens/chat/invocations")
local store = require("@app/screens/chat/store")
local WavexCommands = require("@app/screens/chat/wavex_commands")

local boxes = require("@account/boxes")
local roster = require("@account/roster")
local AgentMentions = require("@ds/agent_mentions")
local AgentRefs = require("@app/screens/chat/agent_refs")

local M = {}

-- In this window an agent's chip, clicked, opens its chat.
AgentMentions.app.open = AgentRefs.open

-- The agents' own picture of an agent, asked for as a row is drawn (not as this loads: the agents' screens lean on the chat's).
local function parts(): any
	return require("@app/screens/agents/parts")
end

-- An agent row's face: `parts.Face`, as the agents' own lists draw it, without its status.
function M.face(item: any): Node?
	local id = item.agent
	if type(id) ~= "string" then
		return nil
	end
	return parts().Face {
		size = 20,
		mood = false,
		agent = function(): any
			for _, a in roster.agents:get() do
				if a.id == id then
					return a
				end
			end
			return nil
		end,
	}
end

function M.agent_of(chosen: string?, session: any): string?
	if chosen then
		for _, m in store.catalog:get().models do
			if m.value == chosen then
				return m.harness
			end
		end
	end
	if type(session) == "table" and type(session.agent) == "string" and session.agent ~= "" then
		return session.agent
	end
	return nil
end

export type Bind = {
	key: string,
	text: State<string>,
	agent: () -> string?,
	target: () -> Invocations.Target?,
	files: () -> any?,
	in_chat: () -> boolean,
	run: (name: string) -> (),
	cargo: (() -> { any })?,
	chat: (() -> string?)?,
}

-- The groups of each trigger's list, in the order they show: the team's agents first, then the files, the chats and what's attached; the agent's commands before its skills and Wavex's own.
local SECTIONS = {
	["@"] = {
		{ id = "agents", key = "chat.composer.mention_sections.agents" },
		{ id = "files", key = "chat.composer.mention_sections.files" },
		{ id = "chats", key = "chat.composer.mention_sections.chats" },
		{ id = "attachments", key = "chat.composer.mention_sections.attachments" },
	},
	["/"] = {
		{ id = "commands", key = "chat.composer.mention_sections.commands" },
		{ id = "skills", key = "chat.composer.mention_sections.skills" },
		{ id = "wavex", key = "chat.composer.mention_sections.wavex" },
	},
}

local function word(name: string): string
	local w = string.gsub(string.gsub(name, "[^%w%._:%-]+", "-"), "^%-+", "")
	w = string.gsub(w, "%-+$", "")
	return if w ~= "" then w else "item"
end

function M.bind(b: Bind): { [string]: any }
	local sources = ui.state(`{b.key}_mentions`, { ["/"] = {}, ["$"] = {} } :: any)
	local function invocation_key(): string?
		return Invocations.key(b.agent(), b.target())
	end
	local function chats(): { any }
		local here = if b.chat then b.chat() else nil
		local now = sessions.now:get()
		local names: { [string]: string } = {}
		for _, p in now.projects or {} do
			names[p.id] = p.name
		end
		local out = {}
		for _, c in now.chats or {} do
			if c.id ~= here and ChatLinks.valid(c.id) then
				local title = ChatLinks.title(c.title)
				table.insert(out, {
					section = "chats",
					value = word(title),
					label = title,
					side = if type(c.updated) == "number" and c.updated > 0 then locale.ago_short(os.time() - c.updated) else nil,
					detail = if c.project then names[c.project] else nil,
					icon = "side-chat",
					link = ChatLinks.link(title, c.id),
					updated = if type(c.updated) == "number" then c.updated else 0,
				})
			end
		end
		-- The last written to first.
		table.sort(out, function(a: any, b: any): boolean
			return a.updated > b.updated
		end)
		return out
	end
	-- The team's agents, each by its face, its role and where it lives.
	local function agents(): { any }
		local now = sessions.now:get()
		local devices: { [string]: string } = {}
		for _, d in now.devices or {} do
			devices[d.id] = boxes.called(d)
		end
		-- The agent this chat is with: mentioned here, it is only its name.
		local own = AgentRefs.of_chat(if b.chat then b.chat() else nil)
		local out = {}
		for _, a in roster.agents:get() do
			-- Whatever is not said of an agent (its role, its device, even its name) is left out of its row, not guessed.
			local id = a.id
			local name = if type(a.name) == "string" and a.name ~= "" then a.name else nil
			if not a.archived and type(id) == "string" and name then
				local said: { string } = {}
				if type(a.role) == "string" and a.role ~= "" then
					table.insert(said, a.role)
				end
				local device = a.runDeviceId or a.homeDeviceId
				local home = if device then devices[device] else nil
				if home then
					table.insert(said, home)
				end
				table.insert(out, {
					section = "agents",
					value = word(name),
					label = name,
					detail = if #said > 0 then table.concat(said, " · ") else nil,
					icon = "user-rounded",
					-- Its face is drawn by `M.face`, from this.
					agent = id,
					-- It goes out as a reference to this agent (ds/agent_mentions), except to itself.
					link = if id == own then nil else AgentMentions.link(name, id),
				})
			end
		end
		return out
	end
	local function attachments(): { any }
		local out = {}
		local carried: { any } = if b.cargo then b.cargo() else {}
		for _, item in carried do
			local name = Carried.label(item)
			local link = Carried.mention(item)
			if name and link then
				local what, icon = Carried.kind(item)
				local chip_name = Carried.mention_name(item) or name
				table.insert(out, {
					section = "attachments",
					value = word(name),
					label = name,
					chip_label = chip_name,
					detail = ui.t(`chat.composer.attachment_kind.{what}`):get(),
					icon = icon,
					file_icon = if what == "file" then name else nil,
					link = link,
					cargo_id = item.id,
					mention = item.mention,
					attachment_kind = what,
				})
			end
		end
		return out
	end
	local at_typed = ui.computed(function(): boolean
		return Draft.holds(b.text, "@")
	end)
	-- The mention the composer says is being typed at its caret (`told`: it says so), else the one ending the text.
	local asked = ui.state(`{b.key}_mention_asked`, nil :: { trigger: string, query: string }?)
	local told = false
	local function wanted(): { trigger: string, query: string }?
		local said = asked:get()
		if told then
			return said
		end
		local t = Draft.end_token(b.text)
		return if t then { trigger = t.trigger, query = t.query } else nil
	end
	-- The file search asked and not answered yet.
	local looking = ui.state(`{b.key}_mention_looking`, false)
	local lists = ui.computed(function(): any
		local given = table.clone(sources:get())
		local at = {}
		if at_typed:get() then
			for _, a in agents() do
				table.insert(at, a)
			end
		end
		for _, f in given["@"] or {} do
			local item = table.clone(f)
			item.section = "files"
			table.insert(at, item)
		end
		if at_typed:get() then
			for _, c in chats() do
				table.insert(at, c)
			end
		end
		for _, a in attachments() do
			table.insert(at, a)
		end
		given["@"] = at
		given.loading = if looking:get() then { ["@"] = { files = true } } else nil
		local catalog = Invocations.catalog(invocation_key())
		given["/"] = Invocations.items(catalog, "command")
		given["$"] = Invocations.items(catalog, "skill")
		if b.agent() == nil then
			given["/"] = {}
		elseif given["/"] == nil then
			return given
		end
		local slash = {}
		local taken: { [string]: boolean } = {}
		for _, c in given["/"] or {} do
			local row = table.clone(c)
			row.section = "commands"
			taken[c.value] = true
			table.insert(slash, row)
		end
		if not prefs.completion(b.agent()).separate then
			for _, skill in given["$"] or {} do
				local row = table.clone(skill)
				row.section = "skills"
				table.insert(slash, row)
			end
		end
		for _, c in WavexCommands.rows(taken, b.in_chat()) do
			local row = table.clone(c)
			row.section = "wavex"
			row.icon = "wavex-logo"
			-- Under Wavex's own heading, its name needn't say so again.
			if type(row.detail) == "string" then
				local rest = string.gsub(row.detail, "^Wavex:%s*", "")
				row.detail = string.upper(string.sub(rest, 1, 1)) .. string.sub(rest, 2)
			end
			table.insert(slash, row)
		end
		given["/"] = slash
		return given
	end)
	local invocations_open = ui.state(`{b.key}_invocations_open`, nil :: string?)
	ui.effect(function()
		local t = wanted()
		local needs = t ~= nil and (t.trigger == "/" or (t.trigger == "$" and prefs.completion(b.agent()).dollar))
		local key = if needs then invocation_key() else nil
		if key == invocations_open:peek() then
			return
		end
		invocations_open:set(key)
		local harness, target = b.agent(), b.target()
		if key and harness and target then
			Invocations.load(harness, target)
		end
	end)
	local searched = ui.state(`{b.key}_mention_searched`, nil :: string?)
	-- The search last asked for: one asked while another waits its turn replaces it, so a burst of typing searches once.
	local latest: string? = nil
	ui.effect(function()
		local t = wanted()
		if not t or t.trigger ~= "@" then
			latest = nil
			if looking:peek() then
				looking:set(false)
			end
			return
		end
		local target: any = b.files()
		if not target then
			return
		end
		local key = `{target.device or ""}:{target.chat or target.space or ""}:{t.query}`
		if key == searched:peek() then
			return
		end
		latest = key
		if not looking:peek() then
			looking:set(true)
		end
		ui.after(120, function()
			if latest ~= key then
				return
			end
			searched:set(key)
			files.search(target, t.query):after(function(found: any)
				if searched:peek() ~= key then
					return
				end
				looking:set(false)
				local items = {}
				for _, f in found or {} do
					local name = string.match(f.path, "([^/]+)/?$") or f.path
					local folder = string.match(f.path, "^(.*)/[^/]+/?$")
					table.insert(items, {
						value = f.path,
						label = name,
						detail = folder,
						file = not f.dir,
						dir = f.dir,
						link = require("@app/screens/chat/shared").file_link(f.path, f.dir),
					})
				end
				sources:set { ["@"] = items, ["/"] = {}, ["$"] = {} }
			end, function()
				if searched:peek() == key then
					looking:set(false)
				end
				sources:set { ["@"] = {}, ["/"] = {}, ["$"] = {} }
			end)
		end)
	end)
	local sections = {}
	for trigger, list in SECTIONS do
		local out = {}
		for _, s in list do
			table.insert(out, { id = s.id, label = ui.t(s.key) })
		end
		sections[trigger] = out
	end
	return {
		lists = lists,
		sections = sections,
		face = M.face,
		-- For the composer to say which mention is typed at its caret (nil: none).
		on_token = function(t: any)
			told = true
			local next = if t then { trigger = t.trigger, query = t.query } else nil
			local was = asked:peek()
			if (was == nil) ~= (next == nil) or (was and next and (was.trigger ~= next.trigger or was.query ~= next.query)) then
				asked:set(next)
			end
		end,
		on_mention = function(item: any, trigger: string, token: string)
			if item.wavex then
				b.run(item.wavex)
			elseif trigger == "@" then
				Invocations.remember(item, trigger, token)
			else
				Invocations.remember(item, trigger)
			end
		end,
		enabled = function(trigger: string): boolean
			if trigger == "$" then
				return prefs.completion(b.agent()).dollar
			end
			return true
		end,
		empty = setmetatable({}, {
			__index = function(_, trigger: string): string?
				if trigger == "/" and not prefs.completion(b.agent()).separate then
					return ui.t("chat.composer.commands_or_skills"):get()
				end
				return nil
			end,
		}) :: any,
		command_of = function(draft: string): string?
			return WavexCommands.of_text(draft, (lists:peek() or {})["/"] or {})
		end,
	}
end

return M
