-- What an agent's request to change this computer's MCP servers would do, said in full before anyone allows it: on which computer, what kind of server, the whole command it runs or the address it reaches, its preset and account, the names (never the values) of what it is given, and who asked. Settings → MCP and the agents' "Needs you" show the same facts the same way.

local ds = require("@ds")
local mcp = require("@account/mcp")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local agent_text = require("@app/screens/settings/agent_text")

local M = {}

export type Fact = {
	key: string,
	value: string,
	-- A command or an address: set in the fixed-width face, whole, wrapping.
	mono: boolean?,
	-- Said in place of the key's own label: the kind of server, for its command or address.
	label: string?,
}

local function preset_of(id: string?): mcp.Preset?
	if not id then
		return nil
	end
	for _, p in mcp.now:get().presets or {} do
		if p.id == id then
			return p
		end
	end
	return nil
end

-- The server a request to remove or turn one on or off names: by its id, or by the name agents know it by, as the engine finds it.
local function server_of(key: string?): mcp.Server?
	if not key then
		return nil
	end
	-- Match find_server: trim, strip the vault prefix, then try the
	-- case-sensitive id before comparing an agent-facing name.
	local stripped = string.gsub(string.match(key, "^%s*(.-)%s*$") or "", "^mcp:", "")
	local servers = mcp.now:get().servers or {}
	for _, s in servers do
		if s.id == stripped then
			return s
		end
	end
	local wanted = string.lower(stripped)
	for _, s in servers do
		if s.agentName and string.lower(s.agentName) == wanted then
			return s
		end
	end
	return nil
end

-- What an agent wrote (a name, a reason, an address), safe to show: nothing in it hides, breaks a line or turns the direction of reading. Written out as the phones write it out (`@app/screens/settings/agent_text`).
M.shown = agent_text.shown

-- The whole command line a local server is started with: every argument, none left out, each quoted where it needs to be.
M.command_line = agent_text.command_line

-- The name of the computer the request is for: this one, whose engine keeps the servers.
function M.computer(): string
	local here = sessions.here:get()
	for _, d in sessions.devices:get() do
		if (d.here or d.id == here) and d.name ~= "" then
			return d.name
		end
	end
	return ui.t("settings.mcp.requests.facts.this_computer"):get()
end

local function kind_of(transport: mcp.Transport?): string?
	if transport == "stdio" then
		return ui.t("settings.mcp.requests.facts.kind_local"):get()
	elseif transport == "sse" then
		return ui.t("settings.mcp.requests.facts.kind_sse"):get()
	elseif transport == "http" then
		return ui.t("settings.mcp.requests.facts.kind_http"):get()
	end
	return nil
end

-- Whether allowing the request starts a program on this computer: an addition with a command of its own.
function M.runs_here(r: mcp.Request): boolean
	return r.action == "add" and r.command ~= nil and r.command ~= ""
end

-- Environment and header values never belong in the snapshot. Also withhold
-- commands and URLs carrying inline credentials instead of confirming a
-- partial command. Keep unrelated query parameters and every ordinary arg.
local function credential(key: string): boolean
	local name = string.lower(string.gsub(key, "[-_]", ""))
	return name == "apikey" or name == "authorization" or name == "password" or name == "passwd"
		or name == "secret" or name == "clientsecret" or name == "token" or name == "accesstoken"
		or name == "refreshtoken" or name == "bearertoken" or name == "privatekey"
end

function M.withheld(source: any): boolean
	if not source then
		return false
	end
	local function sensitive(word: string): boolean
		if string.match(word, "://[^/?#%s]*@") or string.find(string.lower(word), "bearer ", 1, true) then
			return true
		end
		for key in string.gmatch(word, "[?&#]([^=&#]+)=") do
			if credential(key) then
				return true
			end
		end
		for key in string.gmatch(word, "([%w_%-]+)[=:]") do
			if credential(key) then
				return true
			end
		end
		return false
	end
	if sensitive(source.command or "") or sensitive(source.url or "") then
		return true
	end
	for _, arg in source.args or {} do
		if sensitive(arg) or (string.sub(arg, 1, 1) == "-" and credential(arg)) then
			return true
		end
	end
	return false
end

-- All that is known of what the request would do, in the order it is shown. Values of a server's environment and headers are never read here: only their names.
function M.facts(r: mcp.Request, review: any?): { Fact }
	local out: { Fact } = {}
	local function add(key: string, value: string?, mono: boolean?, label: string?)
		if value and value ~= "" then
			table.insert(out, { key = key, value = value, mono = mono, label = label })
		end
	end
	add("computer", M.shown(M.computer()))
	local transport: mcp.Transport? = nil
	local command: string? = nil
	local args: { string }? = nil
	local url: string? = nil
	local account: string? = nil
	local envs: { string }? = nil
	local headers: { string } = {}
	if r.action == "add" then
		local p = if review then review.preset else preset_of(r.preset)
		account = r.accountLabel
		if r.command and r.command ~= "" then
			transport, command, args = "stdio", r.command, r.args
		elseif r.url and r.url ~= "" then
			transport, url = "http", r.url
		elseif r.preset then
			if p then
				transport, url = p.transport, p.url
				if p.headerName and p.headerName ~= "" then
					table.insert(headers, p.headerName)
				end
			end
		end
	else
		local s = if review then review.server else server_of(r.server)
		if s then
			transport, command, args, url = s.transport, s.command, s.args, s.url
			account = s.accountLabel
			envs = s.envKeys
			headers = s.headerKeys or {}
		end
	end
	-- The kind of server names the line of its command or address ("Local command", "Remote server (HTTP)"): no line of its own.
	local kind = kind_of(transport)
	-- All but the computer's name and the kind may be an agent's words: each is shown with what would hide or turn it written out.
	if M.withheld({ command = command, args = args, url = url }) then
		add(if command then "command" else "address", ui.t("agents.requests.review.private"):get(), nil, kind)
	elseif command and command ~= "" then
		add("command", M.command_line(command, args), true, kind)
	elseif url then
		add("address", M.shown(url), true, kind)
	elseif r.action == "add" and r.preset then
		-- A preset this computer doesn't know: the engine refuses it, and nothing is reached.
		add("address", ui.t("settings.mcp.requests.facts.unknown_preset", { preset = M.shown(r.preset) }):get())
	end
	add("account", if account then M.shown(account) else nil)
	local function names(list: { string }): string
		local shown: { string } = {}
		for _, name in list do
			table.insert(shown, M.shown(name))
		end
		return table.concat(shown, ", ")
	end
	if envs and #envs > 0 then
		add("env", names(envs), true)
	end
	if #headers > 0 then
		add("headers", names(headers), true)
	end
	return out
end

-- The chat a request was asked in, where this computer lists it.
function M.chat_of(r: mcp.Request): any
	if not r.chatId then
		return nil
	end
	for _, c in sessions.now:get().chats or {} do
		if c.id == r.chatId then
			return c
		end
	end
	return nil
end

-- The agent of that chat.
function M.agent_of(r: mcp.Request): roster.Agent?
	local chat = M.chat_of(r)
	return if chat then roster.agent(chat.agent_id) else nil
end

local LABEL_W = 132

local function line(label: any, value: Node, centered: boolean?): Node
	return ui.row {
		w_full = true,
		items = if centered then "center" else "start",
		gap = "$space.3",
		ds.Text { label, style = "caption", tone = "tertiary", w = LABEL_W, shrink = 0 },
		ui.div { grow = 1, min_w = 0, value },
	}
end

local function link(text: string, open: () -> ()): Node
	return ds.Button { text :: any, tone = "ghost", size = "sm", on_click = open }
end

-- `kind` is "agent" or "chat".
type Asker = { kind: string, id: string, name: string }

-- Who asked, as far as this computer knows: the agent, and the chat it asked in.
local function askers(r: mcp.Request): { Asker }
	local out: { Asker } = {}
	local agent = M.agent_of(r)
	if agent then
		table.insert(out, { kind = "agent", id = agent.id, name = M.shown(agent.name) })
	end
	local chat = M.chat_of(r)
	if chat then
		local title = if chat.title and chat.title ~= "" then M.shown(chat.title) else ui.t("settings.mcp.requests.facts.untitled_chat"):get()
		table.insert(out, { kind = "chat", id = chat.id, name = title })
	end
	return out
end

-- Who asked, to open: the agent, and the chat it asked in. Plain text where this computer doesn't know them.
local function asker(now: State<mcp.Request>): Node
	local known = ui.computed(function(): { Asker }
		return askers(now:get())
	end)
	return ui.row {
		w_full = true,
		items = "center",
		justify = "start",
		gap = "$space.1",
		ui.show(function(): boolean
			return #known:get() == 0
		end, ds.Text { ui.t("settings.mcp.requests.facts.unknown_asker") :: any, style = "caption", tone = "secondary" }),
		ui.each(known :: any, function(a: Asker): Node
			return link(a.name, function()
				if a.kind == "agent" then
					route.agent(a.id)
				else
					route.open_session(a.id)
				end
			end)
		end, {
			key = function(a: Asker): string
				return `{a.kind}:{a.id}:{a.name}`
			end,
			items = "center",
			gap = "$space.1",
		}),
	}
end

-- The facts of a request, each on a line of its own, and who asked; with a word of warning before a command that would run here.
function M.Facts(props: { now: State<mcp.Request> }): Node
	local now = props.now
	local facts = ui.computed(function(): { Fact }
		return M.facts(now:get())
	end)
	return ui.column {
		class = "mcp-request-facts",
		w_full = true,
		gap = "$space.1",
		ui.each(facts :: any, function(_f: Fact, _i: number, fact: State<Fact>): Node
			local f = fact:peek()
			return line(
				if f.label then f.label else ui.t(`settings.mcp.requests.facts.{f.key}`),
				ds.Text {
					function(): string
						return fact:get().value
					end,
					style = if f.mono then "mono" else "caption",
					tone = "secondary",
					wrap = true,
					literal = true,
					selectable = true,
				}
			)
		end, {
			key = function(f: Fact): string
				return f.key
			end,
			w_full = true,
			gap = "$space.1",
		}),
		-- The links are buttons, taller than a line of text: the label sits at their middle.
		line(ui.t("settings.mcp.requests.facts.asked_by"), asker(now), true),
		ui.show(function(): boolean
			return M.runs_here(now:get())
		end, ds.Text {
			ui.t("settings.mcp.requests.facts.local_note") :: any,
			class = "mcp-request-local-note",
			style = "caption",
			tone = "danger",
			wrap = true,
		}),
	}
end

return M
