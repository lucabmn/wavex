-- A conversation as Markdown, for the clipboard: its title, then each message under who said it, in the words Copy message gives (a reply's prose, not its tool calls).
-- The open chat's alone (screens/chat/store's session and messages): the palette's "Copy conversation as Markdown".

local AgentMentions = require("@ds/agent_mentions")

local M = {}

export type Words = { you: string, agent: string }

local function trimmed(s: string): string
	return string.match(s, "^%s*(.-)%s*$") or ""
end
local function one_line(s: string): string
	return trimmed((string.gsub(s, "%s+", " ")))
end

-- Who a message is from, as its heading: you, the chat that sent it, or the reply's model.
local function speaker(m: any, words: Words): string
	if m.role == "user" then
		if type(m.sender) == "table" and type(m.sender.title) == "string" and m.sender.title ~= "" then
			return one_line(m.sender.title)
		end
		return words.you
	end
	if type(m.model) == "string" and m.model ~= "" then
		return one_line(m.model)
	end
	return words.agent
end

-- Plain: what's given is what's written. Messages with nothing to copy (a switch of agent, a wake, a reply of tool calls alone) are left out, and a speaker's messages in a row share one heading.
function M.markdown(title: string?, messages: { any }, words: Words): string
	local out: { string } = {}
	if title and one_line(title) ~= "" then
		table.insert(out, `# {one_line(title)}`)
	end
	local last: string? = nil
	for _, m in messages do
		if type(m) ~= "table" or (m.role ~= "user" and m.role ~= "assistant") then
			continue
		end
		local said: any = m.copy
		if said == nil and m.role == "user" then
			said = m.text
		end
		if m.role == "user" and type(said) == "string" then
			said = AgentMentions.strip(said)
		end
		if type(said) ~= "string" or trimmed(said) == "" then
			continue
		end
		local who = speaker(m, words)
		if who ~= last then
			table.insert(out, `## {who}`)
			last = who
		end
		table.insert(out, trimmed(said))
	end
	if last == nil then
		return ""
	end
	return table.concat(out, "\n\n") .. "\n"
end

-- Puts the open chat on the clipboard and says so; false when there's nothing of it to copy yet.
-- Its modules are asked for here, not as this one loads, so the words above stand alone (tests/chat_export.test.luau reads them without a window).
function M.copy_open(id: string): boolean
	local req: any = require
	local locale, toast, store = req("@ds/locale"), req("@ds/toast"), req("@app/screens/chat/store")
	local s = store.session:peek()
	local text = ""
	if s and s.id == id then
		text = M.markdown(s.title, store.messages:peek(), { you = locale.s("ds.transcript.you"), agent = locale.s("ds.transcript.agent") })
	end
	if text == "" then
		toast.show { title = locale.s("chat.export.empty") }
		return false
	end
	ui.clipboard.write(text)
	toast.show { title = locale.s("chat.export.copied"), tone = "success" }
	return true
end

return M
