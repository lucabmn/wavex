-- The head of a chat with one of the team's agents: whose it is and what it is called, as the team shows it, the way back to the agent, and what the person may do with the chat (rename it, put it away, delete it). A team's chat is in none of the person's own lists, so it has no tab and no row in the sidebar: this is where it is named.

local ds = require("@ds")
local Menu = require("@ds/menu")
local toast = require("@ds/toast")
local team = require("@account/team")
local agents_model = require("@app/screens/agents/model")
local route = require("@app/screens/shell/route")

local FACE = 28

local menu_open = ui.state("chat_team_menu_open", false)
local renaming_open = ui.state("chat_team_rename_open", false)
local renaming = ui.state("chat_team_rename_id", "")
local renamed = ui.state("chat_team_rename_title", "")
local renaming_busy = ui.state("chat_team_rename_busy", false)
local deleting_open = ui.state("chat_team_delete_open", false)
local deleting = ui.state("chat_team_delete_id", "")
local deleting_busy = ui.state("chat_team_delete_busy", false)

-- What went wrong, in the team's own sentence where it gave one.
local function why(err: any): string
	local word = if type(err) == "string" then err elseif type(err) == "table" or type(err) == "userdata" then err.message else nil
	if word == "offline" or word == "closed" then
		return ui.t("settings.engine.offline"):get()
	elseif type(word) == "string" and word ~= "" then
		return word
	end
	return ui.t("common.something_went_wrong"):get()
end

local function failed(title: string)
	return function(err: any)
		toast.show { title = ui.t(title):get(), body = why(err), tone = "danger" }
	end
end

local function rename()
	local id = renaming:peek()
	local title = string.match(renamed:peek(), "^%s*(.-)%s*$") or ""
	if id == "" or title == "" or renaming_busy:peek() then
		return
	end
	renaming_busy:set(true)
	team.rename_chat(id, title):after(function()
		ui.batch(function()
			renaming_busy:set(false)
			renaming_open:set(false)
		end)
	end, function(err: any)
		renaming_busy:set(false)
		failed("agents.team.chat.rename_failed")(err)
	end)
end

local function delete()
	local id = deleting:peek()
	if id == "" or deleting_busy:peek() then
		return
	end
	local agent = route.team_chat(id)
	deleting_busy:set(true)
	team.delete_chat(id):after(function()
		ui.batch(function()
			deleting_busy:set(false)
			deleting_open:set(false)
		end)
		route.forget_team_chat(id)
		if agent then
			route.team_agent(agent)
		else
			route.agents()
		end
	end, function(err: any)
		ui.batch(function()
			deleting_busy:set(false)
			deleting_open:set(false)
		end)
		failed("agents.team.chat.delete_failed")(err)
	end)
end

local M = {}

-- Puts the chat `id` away, or brings it back; `done` hears that it was.
function M.set_archived(id: string, archived: boolean, done: (() -> ())?)
	team.set_chat_archived(id, archived):after(function()
		if done then
			done()
		end
	end, failed("agents.team.chat.archive_failed"))
end

-- Asks before the chat `id` is deleted, in the bar's own dialog.
function M.ask_delete(id: string)
	ui.batch(function()
		deleting:set(id)
		deleting_busy:set(false)
		deleting_open:set(true)
	end)
end

function M.Bar(props: { chat: () -> string? }): Node
	local function id(): string?
		local chat = props.chat()
		return if route.team_chat(chat) ~= nil then chat else nil
	end
	local function agent(): team.Agent?
		local chat = id()
		local _, a = team.chat(chat)
		return a or team.agent(route.team_chat(chat))
	end
	local function chat(): team.Chat?
		local c = team.chat(id())
		return c
	end
	-- The person's own chat, while the team lets them in: one the agent started is read only, and so is everything once they are closed out. One of theirs whose agent takes nothing now is still theirs to name and put away.
	local function own(): boolean
		local c = chat()
		return c ~= nil and not team.started_by_agent(c) and team.now:get().access == "member"
	end
	local more = ds.IconButton {
		icon = "more-horizontal",
		label = ui.t("common.more"),
		size = "md",
		tone = "quiet",
		on_click = function()
			menu_open:set(not menu_open:peek())
		end,
	}
	local menu = ui.menu(Menu.panel {
		open = menu_open,
		anchor = more,
		placement = { side = "bottom", align = "end", offset = 4 },
		w = 200,
		Menu.Group {
			Menu.Row {
				icon = "pen",
				label = ui.t("common.rename"),
				on_click = function()
					local c = chat()
					menu_open:set(false)
					if c then
						ui.batch(function()
							renaming:set(c.id)
							renamed:set(c.title)
							renaming_busy:set(false)
							renaming_open:set(true)
						end)
					end
				end,
			},
			ui.show(
				function(): boolean
					local c = chat()
					return c ~= nil and c.archived
				end,
				Menu.Row {
					icon = "archive-up-minimalistic",
					label = ui.t("agents.detail.unarchive"),
					on_click = function()
						local c = id()
						menu_open:set(false)
						if c then
							M.set_archived(c, false)
						end
					end,
				},
				Menu.Row {
					icon = "archive-minimalistic",
					label = ui.t("common.archive"),
					on_click = function()
						local c = id()
						menu_open:set(false)
						if c then
							M.set_archived(c, true)
						end
					end,
				}
			),
		},
		Menu.Rule {},
		Menu.Group {
			Menu.Row {
				icon = "trash-bin-minimalistic",
				label = ui.t("common.delete"),
				danger = true,
				on_click = function()
					local c = id()
					menu_open:set(false)
					if c then
						M.ask_delete(c)
					end
				end,
			},
		},
	})
	return ui.show(
		function(): boolean
			return id() ~= nil
		end,
		ui.column {
			id = "chat-team-bar",
			w_full = true,
			shrink = 0,
			pt = "$space.4",
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.3",
				px = "$space.5",
				py = "$space.2",
				ds.IconButton {
					icon = "alt-arrow-left",
					label = function(): string
						local a = agent()
						return ui.t("agents.team.chat.back", { name = if a then a.name else "" }):get()
					end,
					size = "md",
					tone = "quiet",
					on_click = function()
						local of = route.team_chat(props.chat())
						if of and team.agent(of) then
							route.team_agent(of)
						else
							route.agents()
						end
					end,
				},
				ds.AgentCard.Face {
					size = FACE,
					seed = function(): string?
						local a = agent()
						return if a then a.id else nil
					end,
					name = function(): string
						local a = agent()
						return if a then a.name else ""
					end,
					hue = function(): string?
						local a = agent()
						return if a then agents_model.hue(a) else nil
					end,
					emoji = function(): string?
						local a = agent()
						return if a and a.icon then a.icon.emoji else nil
					end,
				},
				ui.column {
					grow = 1,
					min_w = 0,
					gap = "$wavex.space.hair",
					ui.row {
						items = "center",
						gap = "$space.2",
						min_w = 0,
						ds.Text {
							function(): string
								local c = chat()
								if not c then
									-- The team shows the chat no more (or wasn't heard from yet): what is left to name is whose it is.
									local a = agent()
									return if a then a.name else ""
								end
								return if c.title ~= "" then c.title else ui.t("agents.team.chat.untitled"):get()
							end,
							style = "body",
							truncate = true,
							literal = true,
						},
						ui.show(function(): boolean
							local c = chat()
							return c ~= nil and c.archived
						end, ds.Badge { ui.t("agents.detail.archived"), size = "sm" }),
					},
					ds.Text {
						function(): string
							local a, c = agent(), chat()
							local name = if a then a.name else ""
							-- Whose team it is, by its organization's name where that is known.
							local of_team = team.name()
							if not c then
								return of_team or ui.t("agents.team.badge"):get()
							elseif team.started_by_agent(c) then
								return ui.t("agents.team.detail.started_by", { name = name }):get()
							elseif of_team then
								return ui.t("agents.team.chat.with_named", { name = name, team = of_team }):get()
							end
							return ui.t("agents.team.chat.with", { name = name }):get()
						end,
						style = "caption",
						tone = "tertiary",
						truncate = true,
						literal = true,
					},
				},
				ui.show(own, ui.div { menu }),
			},
			ds.Dialog {
				open = renaming_open,
				title = ui.t("agents.team.chat.rename_title"),
				size = "sm",
				confirm = {
					label = ui.t("common.rename"),
					keep_open = true,
					busy = function(): boolean
						return renaming_busy:get()
					end,
					on_click = rename,
				},
				ds.TextField {
					value = renamed,
					label = ui.t("agents.team.chat.name"),
					autofocus = true,
					select_on_focus = true,
					on_commit = rename,
					w_full = true,
				},
			},
			ds.Dialog {
				open = deleting_open,
				title = ui.t("agents.team.chat.delete_title"),
				body = ui.t("agents.team.chat.delete_body"),
				tone = "danger",
				size = "sm",
				confirm = {
					label = ui.t("agents.team.chat.delete_confirm"),
					keep_open = true,
					busy = function(): boolean
						return deleting_busy:get()
					end,
					on_click = delete,
				},
			},
		}
	)
end

return M
