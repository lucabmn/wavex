-- A parallel run consists of ordinary person-created task chats. Do not
-- forge an agent handoff, share transcripts or inherit another agent's grants.
local ds = require("@ds")
local control = require("@ds/control")
local toast = require("@ds/toast")
local sessions = require("@account/sessions")
local roster = require("@account/roster")
local route = require("@app/screens/shell/route")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local M = {}

type Assignment = { agent: string, focus: string }
type Result = { agent: string, chat: string?, state: string, error: string?, brief: string? }
local enabled = ui.state("parallel_mode", false)
local selected = ui.state("parallel_members", {} :: { string })
local progress = ui.state("parallel_progress", {} :: { Result })
-- Retain only the chat references across restarts. Titles and previews
-- come from the current workspace, including after a rename or removal.
local previous = ui.persist("agent_parallel_last", {} :: { string })
local pending = ui.state("parallel_pending", 0)
local focus: { [string]: State<string> } = {}

local function scope(id: string): State<string>
	if not focus[id] then focus[id] = ui.state("parallel_focus_" .. id, "") end
	return focus[id]
end

local function trim(value: string): string
	return string.match(value, "^%s*(.-)%s*$") or ""
end

local function available(id: string): boolean
	local a = roster.agent(id)
	return a ~= nil and not a.archived and route.main_chat_of(id) ~= nil
end

-- An archived agent can leave a perfectly valid chat behind. Never dispatch
-- to an invisible recipient or silently shrink the set the user chose.
local function has_missing(): boolean
	for _, id in selected:get() do
		if not available(id) then return true end
	end
	return false
end

local function remove_missing()
	if M.busy() then return end
	local keep = {} :: { string }
	for _, id in selected:peek() do
		if available(id) then table.insert(keep, id) else scope(id):set("") end
	end
	selected:set(keep)
end

function M.active(): boolean return enabled:get() end
function M.busy(): boolean return pending:get() > 0 end

local function has(id: string): boolean
	return table.find(selected:get(), id) ~= nil
end

local function toggle(id: string)
	if M.busy() then return end
	local ids = table.clone(selected:peek())
	local at = table.find(ids, id)
	if at then table.remove(ids, at) elseif available(id) then table.insert(ids, id) end
	selected:set(ids)
end

function M.toggle(primary: roster.Agent?)
	if M.busy() then return end
	if not enabled:peek() and #selected:peek() == 0 and primary and available(primary.id) then
		selected:set({ primary.id })
	end
	enabled:set(not enabled:peek())
end

local function assignments(): { Assignment }
	local out = {} :: { Assignment }
	for _, id in selected:get() do
		if available(id) then table.insert(out, { agent = id, focus = trim(scope(id):get()) }) end
	end
	return out
end

function M.ready(): boolean
	return not M.busy() and #selected:get() >= 2 and #assignments() == #selected:get()
end

local function shorten(text: string): string
	local brief = string.gsub(text, "%s+", " ")
	local cut = utf8.offset(brief, 73)
	return if cut then string.sub(brief, 1, cut - 1) .. "…" else brief
end

local function update(index: number, entry: Result)
	progress:set_key(index, entry)
	local rows = progress:peek()
	local ids = {} :: { string }
	for _, row in rows do
		if row.chat then table.insert(ids, row.chat) end
	end
	previous:set(ids)
end

local function settled()
	pending:set(math.max(0, pending:peek() - 1))
	if pending:peek() ~= 0 then return end
	local failure = false
	for _, r in progress:peek() do
		if r.error then failure = true break end
	end
	if failure then toast.show { title = ui.t("agents.runs.errors"):get(), tone = "danger" } end
end

local function start(index: number, id: string, brief: string)
	local function failed(err: any)
		update(index, { agent = id, state = "failed", error = parts.why(err), brief = brief })
		settled()
	end
	roster.create_task(id, shorten(brief)):after(function(chat: any)
		if type(chat) ~= "string" or chat == "" then failed(ui.t("agents.runs.failed"):get()) return end
		update(index, { agent = id, chat = chat, state = "starting" })
		ui.call("chat.send", { session = chat, text = brief }):after(function()
			update(index, { agent = id, chat = chat, state = "sent" })
			settled()
		end, function(err: any)
			require("@app/screens/chat/shared").set_draft_of(chat, "text", brief)
			update(index, { agent = id, chat = chat, state = "unsent", error = parts.why(err) })
			settled()
		end)
	end, failed)
end

function M.dispatch(goal: State<string>)
	local text = trim(goal:peek())
	if not enabled:peek() or not M.ready() or text == "" then return end
	local jobs = assignments()
	local rows = {} :: { Result }
	for _, a in jobs do
		table.insert(rows, { agent = a.agent, state = "starting" })
	end
	ui.batch(function()
		pending:set(#jobs)
		progress:set(rows)
		previous:set({})
		-- Never carry over private instructions to a new run. Retries use
		-- the captured brief on their own result, not these input fields.
		for _, field in focus do field:set("") end
		selected:set({})
		enabled:set(false)
		goal:set("")
	end)
	for i, a in jobs do
		local brief = if a.focus == "" then text else text .. "\n\n" .. a.focus
		start(i, a.agent, brief)
	end
end

local function member(a: roster.Agent, _i: number, now: State<roster.Agent>): Node
	local id = a.id
	local function checked(): boolean return has(id) end
	local field = scope(id)
	local function chip(key: string): Node
		return ds.Button {
			id = "scope-" .. key .. "-" .. id, size = "sm", tone = "ghost", ui.t(`agents.runs.{key}`) :: any,
			on_click = function() field:set(ui.t(`agents.runs.{key}Hint`):get()) end,
		}
	end
	return ui.column {
		w_full = true, min_w = 0, gap = "$space.1",
		ui.button {
			id = "parallel-agent-" .. id, role = "checkbox", checked = checked,
			label = function() return now:get().name end,
			disabled = function() return not available(id) and not checked() end,
			on_click = function() toggle(id) end, focus = control.ring, cursor = "pointer",
			h = 36, w_full = true, items = "center", px = "$space.2", gap = "$space.2",
			rounded = "$radius.md", bg = "#00000000", hover = { bg = "$hover" },
			parts.Face { agent = function() return now:get() end, mood = false, size = 23 },
			ds.Text { function() return now:get().name end, literal = true, weight = "$font.weight.medium", truncate = true, max_w = 140 },
			ds.Text { function()
				local current = now:get()
				if not available(id) then return ui.t("agents.runs.missing"):get() end
				local role = current.role or ""
				local machine = model.device_name(current.runDeviceId or current.homeDeviceId) or ""
				return if role ~= "" and machine ~= "" then role .. "  ·  " .. machine else role .. machine
			end, literal = true, style = "caption", tone = "tertiary", grow = 1, truncate = true, min_w = 0 },
			ui.div {
				w = 16, h = 16, rounded = "$radius.sm", items = "center", justify = "center",
				bg = function() return if checked() then "$accent" else "#00000000" end,
				border = 1, border_color = function() return if checked() then "$accent" else "$border.strong" end,
				ui.show(checked, function() return ds.Icon { name = "check", size = 12, color = "$accent.text" } end),
			},
		},
		ui.show(checked, function()
			local hint = ui.t("agents.runs.focus", { name = now:peek().name })
			return ui.column {
				w_full = true, pl = "$space.6", pr = "$space.2", pb = "$space.1", gap = "$space.1",
				ds.TextField { name = hint, placeholder = hint, value = field, size = "sm", w_full = true },
				ui.row { items = "center", wrap = true, chip("plan"), chip("review"), chip("test") },
			}
		end),
	}
end

function M.Choices(goal: State<string>): Node
	return ui.show(enabled, function()
		return ui.column {
			w_full = true, gap = "$space.2", px = "$space.1",
			ds.Text { ui.t("agents.runs.hint"), tone = "secondary", wrap = true, w_full = true },
			ui.show(has_missing, function()
				return ds.Button {
					id = "remove-unavailable", tone = "secondary", size = "sm", on_click = remove_missing,
					ui.t("agents.runs.removeMissing") :: any,
				}
			end),
			ui.each(model.live :: any, member, { w_full = true, key = function(a: roster.Agent) return a.id end }),
			ui.row {
				w_full = true, items = "center", gap = "$space.2",
				ds.Text { function() return ui.t("agents.runs.selected", { n = #selected:get() }):get() end,
					style = "caption", tone = "secondary", grow = 1, truncate = true, min_w = 0 },
				ds.Button {
					id = "start-parallel", tone = "primary", size = "md",
					disabled = function() return not M.ready() or trim(goal:get()) == "" end,
					on_click = function() M.dispatch(goal) end,
					function() return ui.t("agents.runs.start", { n = #selected:get() }):get() end,
				},
			},
		}
	end)
end

local function report_list(): { Result }
	local out = {} :: { Result }
	if #progress:get() > 0 then return progress:get() end
	local ids = previous:get()
	if #ids > 0 then
		for _, c in sessions.now:get().chats do
			if c.agent_id and table.find(ids, c.id) then
				table.insert(out, { agent = c.agent_id, chat = c.id, state = "sent" })
			end
		end
	end
	return out
end

function M.Results(): Node
	local reports = ui.computed(report_list)
	local function dismiss()
		if not M.busy() then
			progress:set({})
			previous:set({})
		end
	end
	return ui.show(function() return #reports:get() > 0 end, function()
		return ui.column {
			id = "parallel-results", w_full = true, gap = "$space.1",
			ui.row {
				w_full = true, items = "center", gap = "$space.2", pl = "$space.2",
				ds.Text { ui.t("agents.runs.last"), weight = "$font.weight.semibold", grow = 1, min_w = 0, truncate = true },
				ds.IconButton { id = "dismiss-run", icon = "close", label = ui.t("agents.runs.remove"), disabled = M.busy, on_click = dismiss },
			},
			ui.each(reports :: any, function(first: Result, _i: number, now: State<Result>): Node
				local id = first.agent
				local function current(): sessions.Chat?
					local chat = now:get().chat
					for _, c in sessions.now:get().chats do
						if c.id == chat then return c end
					end
					return nil
				end
				local function name(): string
					local a = roster.agent(id)
					return if a then a.name else ui.t("agents.runs.missing"):get()
				end
				local function words(): string
					local r = now:get()
					if r.error then return ui.t(`agents.runs.{r.state}`):get() .. " · " .. r.error end
					local chat = current()
					if chat and chat.preview and chat.preview ~= "" then return chat.preview end
					if chat then return chat.title end
					return ui.t(`agents.runs.{r.state}`):get()
				end
				local function open()
					local item = now:peek()
					if item.chat then
						require("@app/screens/agents/head").open_chat(item.chat)
					elseif item.state == "failed" and item.brief and not M.busy() and available(id) then
						for index, row in progress:peek() do
							if row.agent == id and row.state == "failed" then
								pending:set(1)
								update(index, { agent = id, state = "starting" })
								start(index, id, item.brief)
								break
							end
						end
					end
				end
				return ui.button {
					id = "parallel-result-" .. id, w_full = true, items = "center", gap = "$space.3",
					label = function() return name() .. " · " .. words() end, on_click = open,
					disabled = function() return now:get().chat == nil and (M.busy() or not available(id)) end,
					bg = "#00000000", hover = { bg = "$hover" }, focus = control.ring, cursor = "pointer",
					rounded = "$radius.lg", p = "$space.2",
					parts.Face { size = 28, mood = false, agent = function() return roster.agent(id) end },
					ui.column {
						grow = 1, min_w = 0,
						ds.Text { name, literal = true, weight = "$font.weight.medium", truncate = true },
						ds.Text { words, style = "caption", literal = true, tone = "secondary", w_full = true, truncate = true },
					},
					ui.show(function() return now:get().state == "failed" end, function()
						return ds.Text { ui.t("agents.runs.retry"), style = "caption", tone = "danger" }
					end, function()
						return ds.StatusIcon { kind = function()
							local chat = current()
							if now:get().error then return "failed" end
							return if chat then parts.lane_status(model.lane(chat)) else "waiting"
						end, size = 16 }
					end),
					ds.Icon { name = "alt-arrow-right", size = 14, color = "$text.tertiary" },
				}
			end, { w_full = true, key = function(r: Result) return r.agent end }),
		}
	end)
end

return M
