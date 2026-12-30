--!strict

local git = require("@ds/git")
local Button = require("@ds/button")
local IconButton = require("@ds/icon_button").IconButton
local Text = require("@ds/text")
local Dropdown = require("@ds/dropdown")
local SearchField = require("@ds/search_field")
local EmptyState = require("@ds/empty_state")
local banner = require("@ds/banner")
local skeleton = require("@ds/skeleton")
local control = require("@ds/control")
local PrList = require("@ds/pr_list")

type Item = PrList.Item

local T: any = nil

local function say(key: string, args: { [string]: any }?): string
	return T.s(`board.{key}`, args)
end

local function empty_words(filter: string): { string }
	return { T.s(`board.empty.{filter}_title`), T.s(`board.empty.{filter}_body`) }
end

local FRESH_SECONDS = 5 * 60

local NARROW = 640

local function age(iso: string?): number?
	local y, mo, d, h, mi, se = string.match(iso or "", "^(%d+)-(%d+)-(%d+)T(%d+):(%d+):(%d+)")
	if not y then
		return nil
	end
	local t = os.time({ year = tonumber(y) :: number, month = tonumber(mo) :: number, day = tonumber(d) :: number, hour = tonumber(h) :: number, min = tonumber(mi) :: number, sec = tonumber(se) :: number })
	local utc_now = os.time(os.date("!*t") :: any)
	return utc_now - t
end

-- GitHub's own picture when it gave one, else the profile's: only for a login GitHub allows.
local function face(login: string, avatar: string?): string?
	local own = if type(avatar) == "string" and string.match(avatar, "^https://avatars%.githubusercontent%.com/") then avatar else nil
	return own or (if #login <= 39 and string.match(login, "^%w[%w%-]*$") then `https://github.com/{login}.png?size=96` else nil)
end

return function(wavex: any, pulls: any): (props: { page: any, panel: any? }) -> Node
	T = wavex
	return ui.component(function(props: { page: any, panel: any? }): Node
		local kept = wavex.store("board", { project = nil :: string?, filter = "authored", state = "open", checks = "any", review = "any" })
		local query = ui.use_state("")
		local repo = ui.use_state(nil :: string?)
		local items = ui.use_state({} :: { Item })
		local paging = ui.use_state({ next = nil :: string?, total = nil :: number? })
		local state = ui.use_state("idle")
		local failed = ui.use_state(nil :: string?)
		local open = ui.use_state(nil :: Item?)
		local width = ui.use_state(0)
		local asked = 0

		local function repositories(): { [string]: { value: string, label: string } }
			local function older(a: any, b: any): boolean
				local x, y = a.p.created or math.huge, b.p.created or math.huge
				if x ~= y then
					return x < y
				end
				return a.id < b.id
			end
			local by: { [string]: { any } } = {}
			for id, p in wavex.projects() do
				local key = p.repository or `project:{id}`
				by[key] = by[key] or {}
				table.insert(by[key], { id = id, p = p })
			end
			local out: { [string]: { value: string, label: string } } = {}
			for _, members in by do
				table.sort(members, older)
				local value = members[1].id
				for _, m in members do
					if m.p.here then
						value = m.id
						break
					end
				end
				local row = { value = value, label = members[1].p.name or members[1].id }
				for _, m in members do
					out[m.id] = row
				end
			end
			return out
		end
		local function speaking_for(id: string?): string?
			local row = if id then repositories()[id] else nil
			return if row then row.value else id
		end

		local was = kept:peek() or {}
		local chosen = {
			project = speaking_for(was.project),
			filter = was.filter or "authored",
			state = was.state or "open",
			checks = was.checks or "any",
			review = was.review or "any",
		}
		local project_value = ui.use_state(chosen.project :: string?)
		local filter_value = ui.use_state(chosen.filter)
		local state_value = ui.use_state(chosen.state :: string?)
		local checks_value = ui.use_state(chosen.checks :: string?)
		local review_value = ui.use_state(chosen.review :: string?)
		local function keep()
			kept:set({ project = chosen.project, filter = chosen.filter, state = chosen.state, checks = chosen.checks, review = chosen.review })
		end
		local function narrowed(): boolean
			return chosen.state ~= "open" or chosen.checks ~= "any" or chosen.review ~= "any"
		end

		local function load(how: { refresh: boolean?, more: boolean?, quiet: boolean? }?)
			local h = how or {}
			local p, r = chosen.project, repo:peek()
			if not p or not r then
				return
			end
			asked += 1
			local mine = asked
			if not h.more and not h.quiet then
				state:set("loading")
			end
			pulls.list(r, {
				filter = chosen.filter,
				state = chosen.state,
				checks = chosen.checks,
				review = chosen.review,
				after = if h.more then paging:peek().next else nil,
				refresh = h.refresh == true,
				cached = not h.more and not h.refresh,
			}):after(function(page: any)
				if mine ~= asked then
					return
				end
				local list = if h.more then table.clone(items:peek()) else {}
				for _, item in page.items or {} do
					table.insert(list, item)
				end
				items:set(list)
				paging:set({ next = page.nextCursor, total = page.totalCount })
				failed:set(nil)
				state:set("ready")
				local old = age(page.fetchedAt)
				if not h.more and not h.refresh and old and old > FRESH_SECONDS then
					load({ refresh = true, quiet = true })
				end
			end, function(err: any)
				if mine ~= asked then
					return
				end
				if h.quiet and state:peek() == "ready" then
					return
				end
				failed:set(if type(err) == "table" and err.message then tostring(err.message) else tostring(err))
				state:set("failed")
			end)
		end

		local function find_repository()
			local p = chosen.project
			repo:set(nil)
			items:set({})
			open:set(nil)
			if not p then
				state:set("idle")
				return
			end
			state:set("loading")
			local folder = (wavex.context_of("project", p) or {}).path
			pulls.repository(folder):after(function(r: any)
				if chosen.project ~= p then
					return
				end
				if type(r) == "string" and r ~= "" then
					repo:set(r)
					load()
				else
					state:set("norepo")
				end
			end, function(_why: any)
				if chosen.project ~= p then
					return
				end
				state:set("norepo")
			end)
		end
		find_repository()
		ui.effect(function()
			local p = speaking_for(chosen.project)
			if p ~= chosen.project then
				chosen.project = p
				project_value:set(p)
				find_repository()
			end
		end)

		local function choose(p: string)
			if p == chosen.project then
				return
			end
			chosen.project = p
			keep()
			find_repository()
		end
		local function set_filter(f: string)
			if f == chosen.filter then
				return
			end
			chosen.filter = f
			keep()
			load()
		end
		local function set_narrow(which: string, value: string)
			if (chosen :: any)[which] == value then
				return
			end
			(chosen :: any)[which] = value
			keep()
			load()
		end

		local function project_options(): { any }
			local sorted: { { value: string, label: string } } = {}
			local seen: { [string]: boolean } = {}
			for _, row in repositories() do
				if not seen[row.value] then
					seen[row.value] = true
					table.insert(sorted, row)
				end
			end
			table.sort(sorted, function(a, b)
				return string.lower(a.label) < string.lower(b.label)
			end)
			return sorted
		end

		local function head(): Node
			return ui.column {
			w_full = true,
			gap = "$space.2",
			ui.row {
				w_full = true,
				gap = "$space.3",
				items = "center",
				Text { wavex.t("board.title"), style = "title", heading = 1, grow = 1, min_w = 0 },
				IconButton {
					icon = "refresh",
					label = wavex.s("board.refresh"),
					tone = "quiet",
					disabled = function(): boolean
						return repo:get() == nil
					end,
					on_click = function()
						load({ refresh = true, quiet = state:peek() == "ready" })
					end,
				},
			},
			ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				Dropdown {
					value = project_value,
					items = project_options,
					label = wavex.s("board.project"),
					icon = "folder",
					tone = "ghost",
					placeholder = wavex.s("board.choose_project"),
					search = wavex.s("board.search_projects"),
					on_choose = function(id: string)
						choose(id)
					end,
				},
				Text {
					function(): string
						return repo:get() or wavex.s("board.hint")
					end,
					style = "caption",
					tone = "tertiary",
					truncate = true,
					grow = 1,
					min_w = 0,
				},
			},
		}
		end

		local function filters(): Node
			return PrList.Filters {
				say = say,
				whose = filter_value,
				state = state_value,
				checks = checks_value,
				review = review_value,
				on_whose = set_filter,
				on_narrow = set_narrow,
			}
		end

		local function search(): Node
			return ui.div {
			w_full = true,
			shrink = 0,
			p = "$space.1",
			theme = { radius = { md = control.nest(git.RADIUS, git.EDGE, "$space.1") } },
			SearchField { value = query, placeholder = wavex.s("board.search"), name = wavex.s("board.search"), size = "sm", quiet = true, w_full = true },
		}
		end

		local function rows(): Node
			return ui.presence(function(): string
				local q = query:get()
				local shown = 0
				for _, item in items:get() do
					if PrList.matches(item, q, say) then
						shown += 1
					end
				end
				return `{chosen.filter}:{chosen.state}:{chosen.checks}:{chosen.review}:{q}:{shown}:{#items:get()}`
			end, function(_key: string): Node
				return PrList.Rows {
					items = items:peek(),
					query = query:peek(),
					say = say,
					face = face,
					empty = if narrowed() then { wavex.s("board.empty.filtered_title"), wavex.s("board.empty.filtered_body") } else empty_words(chosen.filter),
					chosen = function(item: Item): boolean
						local now = open:get()
						return now ~= nil and now.url == item.url
					end,
					on_open = function(item: Item)
						open:set(item)
						if props.panel then
							props.panel.open_tab {
								kind = "github-pr",
								title = if item.title ~= "" then item.title else `#{item.number}`,
								icon = "pull-request",
								data = { url = item.url, number = item.number, project = chosen.project },
							}
						end
					end,
				}
			end, { w_full = true })
		end

		local function list(): Node
			return ui.presence(function(): string
				return state:get()
			end, function(key: string): Node
				if key == "idle" then
					return EmptyState {
						icon = "pull-request",
						title = wavex.s("board.empty.choose_title"),
						body = wavex.s("board.empty.choose_body"),
						fill = true,
					}
				elseif key == "loading" then
					local skeletons: { Node } = {}
					for _ = 1, 4 do
						table.insert(skeletons, skeleton.Row { lead = 24, title = 220, line = 140, trail = 48 })
					end
					return git.card(nil, skeletons)
				elseif key == "norepo" then
					return EmptyState {
						icon = "git-branch",
						title = wavex.s("board.empty.norepo_title"),
						body = wavex.s("board.empty.norepo_body"),
						fill = true,
					}
				elseif key == "failed" then
					return banner.Callout {
						tone = "danger",
						title = wavex.s("board.failed_title"),
						body = failed:peek() or "",
						action = {
							label = wavex.s("board.try_again"),
							on_click = function()
								load({ refresh = true })
							end,
						},
					}
				end
				return ui.column {
					id = "github-board-list",
					w_full = true,
					gap = "$space.3",
					git.card(search(), { rows() }),
					ui.row {
						w_full = true,
						gap = "$space.3",
						items = "center",
						Text {
							function(): string
								local total = paging:get().total
								return if total then wavex.s("board.count", { shown = #items:get(), total = total }) else ""
							end,
							style = "caption",
							tone = "tertiary",
							grow = 1,
						},
						ui.show(
							function(): boolean
								return paging:get().next ~= nil
							end,
							Button {
								wavex.t("board.load_more"),
								tone = "ghost",
								size = "sm",
								on_click = function()
									load({ more = true })
								end,
							}
						),
					},
				}
			end, { w_full = true, grow = 1, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
		end

		local function gutter(): string
			local w = width:get()
			return if w > 0 and w < NARROW then "$space.4" else "$space.6"
		end

		local function board_page(): Node
			return ui.column {
				class = "github-board",
				w_full = true,
				h_full = true,
				selectable = true,
				on_resize = function(size)

					local w = math.floor(size.w)
					if w > 0 and w ~= width:peek() then
						width:set(w)
					end
				end,
				ui.scroll {
					w_full = true,
					h_full = true,
					fade = { 16, 16 },
					fade_overflow = true,
					ui.column {
						w_full = true,
						min_h = "100%",
						items = "center",
						px = gutter,
						pt = gutter,
						pb = "$space.6",
						ui.column {
							w_full = true,
							max_w = ui.raw(960, "the gallery's git window"),
							gap = "$space.5",
							head(),
							filters(),
							list(),
						},
					},
				},
			}
		end

		local locale = ui.shared("wavex.locale", "en")
		return ui.presence(function(): string
			local l = locale:get()
			return if type(l) == "string" then l else "en"
		end, function(): Node
			return board_page()
		end, { w_full = true, h_full = true })
	end)
end
