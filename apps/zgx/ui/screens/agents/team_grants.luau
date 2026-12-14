-- Who may do what with one of the team's agents: every member of the team, and everyone at once, each with nothing, seeing it, using it, or keeping it. A change is said to the team as it is made, and what the team refuses is shown in its own words.

local ds = require("@ds")
local toast = require("@ds/toast")
local team = require("@account/team")
local parts = require("@app/screens/agents/parts")

local M = {}

local NONE = "none"
local LIST_MOST = 360
local PICK = 132

local open = ui.state("team_grants_open", false)
local agent_id = ui.state("team_grants_agent", "")
local members = ui.state("team_grants_members", {} :: { team.Member })
-- "loading" until the team named its members, "failed" where it couldn't be asked.
local state = ui.state("team_grants_state", "loading")
local why_failed = ui.state("team_grants_error", "")
local saving = ui.state("team_grants_saving", "")
local generation = 0

local function reset()
	generation += 1
	open:set(false)
	agent_id:set("")
	members:set({})
	saving:set("")
	why_failed:set("")
end

local function load()
	generation += 1
	local turn = generation
	state:set("loading")
	team.members():after(function(list: any)
		if turn ~= generation or not open:peek() then
			return
		end
		ui.batch(function()
			members:set(if type(list) == "table" then list else {})
			state:set("ready")
		end)
	end, function(err: any)
		if turn ~= generation or not open:peek() then
			return
		end
		ui.batch(function()
			why_failed:set(parts.why(err))
			state:set("failed")
		end)
	end)
end

-- Opens on the agent `id`.
function M.open(id: string)
	ui.batch(function()
		agent_id:set(id)
		saving:set("")
		open:set(true)
	end)
	load()
end

-- What `member` was given on the agent, as the team says it.
local function given(member: string): string
	local agent = agent_id:get()
	for _, g in team.now:get().grants or {} do
		if g.agentId == agent and g.memberId == member then
			return g.level or NONE
		end
	end
	return NONE
end

local function levels(): { any }
	local out: { any } = { { value = NONE, label = ui.t("agents.team.grants.level.none") } }
	for _, level in team.LEVELS do
		table.insert(out, { value = level, label = ui.t(`agents.team.grants.level.{level}`), description = ui.t(`agents.team.grants.level.{level}_hint`) })
	end
	return out
end

-- The choice for one member, or for everyone. `key` names the row; `member` is whom the grant names, nothing where the team didn't say.
local function pick(key: string, member: () -> string?, name: () -> string): Node
	local level = ui.state(`team_grant_{key}`, NONE)
	ui.effect(function()
		local who = member()
		local want = if who then given(who) else NONE
		if saving:get() ~= key and level:peek() ~= want then
			level:set(want)
		end
	end)
	return ds.Select {
		value = level,
		name = name,
		size = "sm",
		w = PICK,
		options = levels,
		disabled = function(): boolean
			return member() == nil or saving:get() ~= ""
		end,
		on_change = function(to: any)
			local who = member()
			if not who or not open:peek() then
				return
			end
			local before = given(who)
			if to == before then
				return
			end
			saving:set(key)
			local turn = generation
			team.set_grant(agent_id:peek(), who, if to == NONE then nil else to):after(function()
				if turn == generation then
					saving:set("")
				end
			end, function(err: any)
				if turn ~= generation then
					return
				end
				ui.batch(function()
					saving:set("")
					level:set(before)
				end)
				toast.show { title = ui.t("agents.team.grants.failed"):get(), body = parts.why(err), tone = "danger" }
			end)
		end,
	}
end

local function member_row(_m: team.Member, _i: number, now: State<team.Member>): Node
	local key = now:peek().id
	local function name(): string
		local m = now:get()
		return m.name or m.email or ui.t("agents.team.grants.unnamed"):get()
	end
	local function named(): string?
		local id = now:get().memberId
		return if id and id ~= "" then id else nil
	end
	return ds.Settings.Row {
		label = name,
		truncate = true,
		badge = ui.row {
			gap = "$space.1",
			items = "center",
			shrink = 0,
			ui.show(function(): boolean
				return now:get().you
			end, ds.Badge { ui.t("agents.team.grants.you"), size = "sm" }),
			ui.show(function(): boolean
				return now:get().role == "admin" or now:get().role == "owner"
			end, ds.Badge { ui.t("agents.team.grants.admin"), size = "sm", tone = "accent" }),
		},
		description = function(): string?
			local m = now:get()
			-- Without the name the team knows them by, nothing can be given to them from here.
			if named() == nil then
				return ui.t("agents.team.grants.no_id"):get()
			end
			return if m.name and m.email then m.email else nil
		end,
		control = pick(key, named, name),
	}
end

function M.Dialog(): Node
	team.watch_admin(reset)
	local function everyone(): string?
		return team.EVERYONE
	end
	local function everyone_name(): string
		return ui.t("agents.team.grants.everyone"):get()
	end
	return ds.Dialog {
		open = open,
		title = (function(): string
			local a = team.agent(agent_id:get())
			return ui.t("agents.team.grants.title", { name = if a then a.name else "" }):get()
		end) :: any,
		body = ui.t("agents.team.grants.hint"),
		size = "md",
		cancel = false,
		confirm = { label = ui.t("agents.devices.servers.done") },
		ui.scroll {
			id = "team-grants",
			w_full = true,
			max_h = ui.raw(LIST_MOST, "about seven members, then the list scrolls inside the dialog"),
			ui.column {
				w_full = true,
				gap = "$space.3",
				ds.Settings.Group {
					ds.Settings.Row {
						label = ui.t("agents.team.grants.everyone"),
						description = ui.t("agents.team.grants.everyone_hint"),
						icon = "users-group-rounded",
						control = pick("everyone", everyone, everyone_name),
					},
				},
				ui.switch(function(): string
					return state:get()
				end, {
					loading = function(): Node
						return ui.column {
							w_full = true,
							label = ui.t("common.loading"),
							live = "polite",
							ds.SkeletonRow { lead = 0, title = 120, line = 180, trail = 96 },
							ds.SkeletonRow { lead = 0, title = 90, line = 160, trail = 96 },
						}
					end,
					failed = function(): Node
						return ds.Callout {
							tone = "danger",
							title = ui.t("agents.team.grants.load_failed") :: any,
							body = function(): string
								return why_failed:get()
							end,
							action = { label = ui.t("common.try_again"), on_click = load },
						}
					end,
					ready = function(): Node
						return ds.Settings.Each(members :: any, member_row, {
							key = function(m: team.Member): string
								return m.id
							end,
						})
					end,
				}),
			},
		},
	}
end

return M
