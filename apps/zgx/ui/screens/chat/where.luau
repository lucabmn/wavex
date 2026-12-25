-- Where a new chat works, as the shipping app's new-chat location picker has it (crates/ui pickers.rs, composer.rs; crates/proto view.rs `checkout_plan`): the dev

local sessions = require("@account/sessions")
local auth = require("@account/auth")
local cloud = require("@account/cloud")
local boxes = require("@account/boxes")
local route = require("@app/screens/shell/route")
local cloud_projects = require("@app/screens/shell/cloud_projects")
local store = require("@app/screens/chat/store")

local M = {}

M.NO_PROJECT = "none"
M.CLOUD = "cloud"
local ONLINE_WINDOW = 70

-- `device` is the last one chosen, `projects` the project last chosen on each, and `places` where each project last ran: a Box is remembered with its project and its computer, as a device is.
M.remembered = ui.persist("chat_where", {
	device = nil :: string?,
	projects = {} :: { [string]: string },
	places = nil :: { [string]: string }?,
})

export type Choices = {
	device: State<string?>,
	project: State<string?>,
	checkout: State<string?>,
	branch: State<string?>,
	active: () -> boolean,
	-- Whether a new Box takes the uncommitted changes along.
	carry: State<boolean>?,
	slot: string?,
	remember: boolean?,
}

export type Plan = {
	project: string?,
	device: string?,
	branch: string?,
	cwd: string?,
	worktree: boolean,
	cloud: boolean?,
	-- `on` is the other computer it is made on.
	box: { provider: string, carryChanges: boolean, on: string? }?,
}

local function ago(seconds: number): string
	local s = math.max(0, math.floor(seconds))
	local function near(unit: number): number
		return math.max(1, math.floor(s / unit + 0.5))
	end
	if s < 60 then
		return ui.t("chat.where.ago.just_now"):get()
	elseif s < 3570 then
		return ui.t("chat.where.ago.minutes", { n = near(60) }):get()
	elseif s < 84600 then
		return ui.t("chat.where.ago.hours", { n = near(3600) }):get()
	end
	return ui.t("chat.where.ago.days", { n = near(86400) }):get()
end


type Refs = { key: string, state: "idle" | "loading" | "ready" | "error" | "away", list: { store.Ref } }

-- A grant belongs to one draft. Consume it before navigation or the first
-- asynchronous call, including background sends and failed creations.
function M.draft_reach(device: State<string?>, project: State<string?>)
	local choice = ui.state("chat_reach", nil :: string?)
	local supported = ui.computed(cloud.reach)
	ui.effect(function()
		auth.account:get()
		route.draft_number:get()
		route.chat:get()
		device:get()
		project:get()
		supported:get()
		choice:set(nil)
	end)
	local function take(): string?
		local picked = choice:peek()
		choice:set(nil)
		if not cloud.reach() then
			return nil
		end
		return if picked == "devices" then "devices" else "isolated"
	end
	return choice, take
end

function M.bind(c: Choices)
	local clock = ui.state("chat_where_clock", ui.now() / 1000)
	ui.effect(function()
		if not c.active() then
			return
		end
		clock:set(ui.now() / 1000)
		ui.every(15000, function()
			clock:set(ui.now() / 1000)
		end)
	end)
	local function online(d: sessions.Device): boolean
		if d.here then
			return true
		end
		if d.seen then
			return clock:get() - d.seen <= ONLINE_WINDOW
		end
		return d.online == true
	end

	local function computers(): { sessions.Device }
		return sessions.computers(sessions.devices:get())
	end
	local function device_row(id: string?): sessions.Device?
		for _, d in computers() do
			if d.id == id then
				return d
			end
		end
		return nil
	end
	local function project_row(id: string?): sessions.Project?
		if id == nil or id == M.NO_PROJECT then
			return nil
		end
		for _, p in sessions.projects:get() do
			if p.id == id then
				return p
			end
		end
		return nil
	end
	local function lives_on_cloud(p: sessions.Project?): boolean
		return p ~= nil and string.sub(p.device, 1, 6) == "cloud-"
	end
	local function cloud_repo(p: sessions.Project?): cloud.Repo?
		if not p then
			return nil
		end
		local found = cloud.reaches(p.github)
		if not found and lives_on_cloud(p) and p.github and cloud.on() then
			return { name = p.github :: string, private = false, pushed = 0 }
		end
		return found
	end
	local function on_cloud(): boolean
		return c.device:get() == M.CLOUD
	end
	-- The Box a new chat would make, if one is chosen.
	local function new_box(): boxes.Provider?
		return boxes.provider_at(c.device:get())
	end
	-- A side chat not sent yet, beside a chat in a Box: it runs in that same Box.
	local function in_box(): boolean
		return boxes.is_box(c.device:get())
	end
	-- The computer whose projects a place works with: a Box's own, for a Box is made from the checkout there.
	local function computer_of(device: string?): string?
		if boxes.is_box(device) then
			return boxes.keeper(device) or sessions.here:get()
		end
		return boxes.computer_at(device) or device
	end
	-- Whether a place is one to choose, whatever keeps a chat from starting there just now.
	local function exists(device: string?): boolean
		if boxes.provider_at(device) then
			local other = boxes.other_at(device)
			return other == nil or device_row(other) ~= nil
		end
		return device_row(device) ~= nil
	end
	local function same_repository(p: sessions.Project, q: sessions.Project): boolean
		if p.github and q.github then
			return string.lower(p.github) == string.lower(q.github)
		end
		return p.repository ~= nil and p.repository == q.repository
	end
	local function on_device(device: string?): { sessions.Project }
		local out = {}
		local on = computer_of(device)
		for _, p in sessions.projects:get() do
			if if device == M.CLOUD then cloud_repo(p) ~= nil else p.device == on then
				table.insert(out, p)
			end
		end
		return out
	end
	local function cloud_offered(): boolean
		if not cloud.on() then
			return false
		end
		return #on_device(M.CLOUD) > 0
	end

	local devices = ui.computed(function(): { any }
		local out = {}
		for _, d in computers() do
			local up = online(d)
			table.insert(out, {
				value = d.id,
				label = d.name,
				you = d.here or nil,
				offline = not up or nil,
				disabled = not up or nil,
				description = if up
					then nil
					elseif d.seen then ui.t("chat.where.device.offline_seen", { ago = ago(clock:get() - d.seen) }):get()
					else ui.t("chat.where.device.offline"):get(),
			})
		end
		local chosen = c.device:get()
		if boxes.is_box(chosen) then
			local name = boxes.device_name(chosen)
			table.insert(out, 1, { value = chosen, label = name, short = name, box = true })
		end
		local function box_here(provider: boxes.Provider)
			local value = boxes.place(provider)
			if not boxes.now:get().known and chosen ~= value then
				return
			end
			local why = boxes.reason(provider)
			table.insert(out, {
				value = value,
				label = ui.t(`chat.where.box.{provider}`):get(),
				short = boxes.name(provider),
				box = true,
				description = why
					or ui.t(if boxes.first(provider) then "chat.where.box.first_hint" else `chat.where.box.{provider}_hint`):get(),
				fix = why ~= nil,
			})
		end
		local function box_on(provider: boxes.Provider, d: sessions.Device)
			local up, value = online(d), boxes.place(provider, d.id)
			-- Only where one can be had, or could be once something is set up or updated there: the computer's own row says that it is offline, and Cubicle is offered once it's connected there. The one chosen stays whatever happens.
			local offered = up and (if provider == "local" then d.boxes == true or d.boxes_outdated == true else boxes.usable(value))
			if not offered and chosen ~= value then
				return
			end
			local why = if up then boxes.reason(value, true) else ui.t("boxes.reach.offline", { device = d.name }):get()
			table.insert(out, {
				value = value,
				label = ui.t(`chat.where.box.{provider}_on`, { device = d.name }):get(),
				short = boxes.name(provider, d.id),
				box = true,
				offline = not up or nil,
				description = why
					or (if boxes.first(value)
						then ui.t("chat.where.box.first_hint")
						elseif provider == "cubicle" then ui.t("chat.where.box.cubicle_hint_on", { device = d.name })
						else ui.t("chat.where.box.local_hint")):get(),
				fix = (up and boxes.fixable(value)) or nil,
			})
		end
		for _, provider in boxes.PROVIDERS do
			box_here(provider)
			for _, d in computers() do
				if not d.here then
					box_on(provider, d)
				end
			end
		end
		if cloud_offered() then
			table.insert(out, { value = M.CLOUD, label = "Cloud", cloud = true })
		end
		return out
	end)

	local projects = ui.computed(function(): { any }
		local out = {}
		local chosen = c.project:get()
		local list = on_device(c.device:get())
		local copies: { [string]: { sessions.Project } } = {}
		if c.device:get() == M.CLOUD then
			for _, p in list do
				if lives_on_cloud(p) then
					local key = cloud_projects.key(p)
					copies[key] = copies[key] or {}
					table.insert(copies[key], p)
				end
			end
		end
		local listed: { [string]: boolean } = {}
		for _, p in list do
			local key = if lives_on_cloud(p) then cloud_projects.key(p) else nil
			local group = if key then copies[key] else nil
			if group then
				if listed[key :: string] then
					continue
				end
				listed[key :: string] = true
				local lead = cloud_projects.lead(group)
				local value = lead.id
				for _, q in group do
					if q.id == chosen then
						value = q.id
					end
				end
				local l = route.look(lead.id) or { hue = route.hue(lead.id) }
				table.insert(out, { value = value, label = lead.name, hue = l.hue, src = l.src, emoji = l.emoji, project = lead.id, plain = not lead.git or nil })
				continue
			end
			local l = route.look(p.id) or { hue = route.hue(p.id) }
			table.insert(out, { value = p.id, label = p.name, hue = l.hue, src = l.src, emoji = l.emoji, project = p.id, plain = not p.git or nil })
		end
		if chosen and chosen ~= M.NO_PROJECT then
			local found = false
			for _, p in out do
				if p.value == chosen then
					found = true
				end
			end
			if not found and sessions.state:get() ~= "ready" and project_row(chosen) == nil then
				-- The projects aren't heard yet: the place says nothing rather than call the project missing.
				table.insert(out, { value = chosen, label = "", disabled = true })
			elseif not found then
				local p = project_row(chosen)
				table.insert(out, {
					value = chosen,
					label = if p then p.name else ui.t("chat.where.project.missing"):get(),
					warn = true,
					disabled = true,
					description = if p then ui.t("chat.where.project.elsewhere"):get() else ui.t("chat.where.project.gone"):get(),
				})
			end
		end
		return out
	end)

	local device_was: string? = c.device:peek()
	local placed: string? = if device_was ~= nil then c.project:peek() else nil
	local by_device = false
	-- Where this project last ran, while that's still its computer or a Box on it.
	local function last_place(p: sessions.Project?): string?
		if not p or sessions.here:get() == nil then
			return nil
		end
		local place = (M.remembered:peek().places or {})[p.id]
		return if place and computer_of(place) == p.device and exists(place) then place else nil
	end
	ui.effect(function()
		if not c.active() then
			return
		end
		local p = project_row(c.project:get())
		local was_by_device, was = by_device, c.device:peek()
		by_device = false
		local moved = p ~= nil and p.id ~= placed
		if c.remember ~= false then
			placed = p and p.id
		end
		if moved and c.remember ~= false and was ~= M.CLOUD and not lives_on_cloud(p) then
			-- Another project was chosen, or the draft is new: it goes where it last ran. A device just chosen stands.
			local place = if was_by_device or (was ~= nil and was ~= device_was) then nil else last_place(p)
			if place and place ~= was then
				c.device:set(place)
				return
			end
		end
		if p and boxes.provider_at(was) and boxes.computer_at(was) == p.device then
			return
		end
		if boxes.is_box(was) and (not moved or placed == nil) then
			placed = p and p.id
			return
		end
		if lives_on_cloud(p) then
			if cloud_repo(p) and c.device:peek() ~= M.CLOUD then
				c.device:set(M.CLOUD)
			end
			return
		end
		if c.device:peek() == M.CLOUD and cloud_repo(p) then
			return
		end
		if p and p.device ~= c.device:peek() and device_row(p.device) then
			c.device:set(p.device)
		end
	end)
	ui.effect(function()
		if not c.active() or not on_cloud() or cloud.now:get().phase ~= "ready" then
			return
		end
		if not cloud_offered() then
			local p = project_row(c.project:peek())
			c.device:set(if p and device_row(p.device) then p.device else sessions.now:peek().here)
		end
	end)
	ui.effect(function()
		if not c.active() then
			return
		end
		local d = c.device:get()
		if d and (exists(d) or d == M.CLOUD or (c.remember == false and boxes.is_box(d))) then
			return
		end
		local last = last_place(project_row(c.project:peek())) or M.remembered:peek().device
		local pick = if last and exists(last) and (c.remember ~= false or not boxes.provider_at(last)) then last else sessions.here:get()
		if pick and pick ~= d then
			c.device:set(pick)
		end
	end)
	ui.effect(function()
		local d = c.device:get()
		if not c.active() or d == device_was then
			device_was = d
			return
		end
		device_was = d
		local chosen = c.project:peek()
		local here = on_device(d)
		local function there(id: string?): boolean
			if id == M.NO_PROJECT then
				return d ~= M.CLOUD
			end
			for _, p in here do
				if p.id == id then
					return true
				end
			end
			return false
		end
		if chosen ~= nil and there(chosen) then
			return
		end
		local projects_last = M.remembered:peek().projects
		local last = if d then projects_last[d] else nil
		if d and not (last and there(last)) then
			last = projects_last[computer_of(d) or d]
		end
		-- The same repository there goes before the one last used there.
		local from, same = if d ~= M.CLOUD then project_row(chosen) else nil, nil :: string?
		if from then
			for _, p in here do
				if same_repository(from, p) and (same == nil or p.id == last) then
					same = p.id
				end
			end
		end
		local pick = if same then same elseif last and there(last) then last elseif here[1] then here[1].id else M.NO_PROJECT
		by_device = true
		c.project:set(pick)
	end)
	ui.effect(function()
		local d = c.device:get()
		if not c.active() or c.project:get() ~= nil or not d or sessions.state:get() ~= "ready" then
			return
		end
		local here = on_device(d)
		local last = M.remembered:peek().projects[d]
		local pick = M.NO_PROJECT
		if last == M.NO_PROJECT then
			pick = last
		elseif last then
			for _, p in here do
				if p.id == last then
					pick = last
				end
			end
		end
		if pick == M.NO_PROJECT and last ~= M.NO_PROJECT and here[1] then
			pick = here[1].id
		end
		by_device = true
		c.project:set(pick)
	end)
	ui.effect(function()
		if not c.active() or c.remember == false then
			return
		end
		local d, p = c.device:get(), c.project:get()
		if not d or sessions.state:get() ~= "ready" then
			return
		end
		local r = M.remembered:peek()
		if d == M.CLOUD then
			local placed_here = p ~= nil and (r.places or {})[p] ~= nil
			if p and p ~= M.NO_PROJECT and project_row(p) and (r.projects[M.CLOUD] ~= p or placed_here) then
				local next, places = table.clone(r.projects), table.clone(r.places or {})
				next[M.CLOUD] = p
				places[p] = nil
				M.remembered:set { device = r.device, projects = next, places = places }
			end
			return
		end
		if not exists(d) then
			return
		end
		local projects, places = r.projects, r.places or {}
		local row = project_row(p)
		local keep_project = p ~= nil and (p == M.NO_PROJECT or row ~= nil)
		-- While a project and its device are still finding each other, neither is a choice.
		local keep_place = row ~= nil and row.device == computer_of(d)
		if r.device == d and (not keep_project or projects[d] == p) and (not keep_place or places[p :: string] == d) then
			return
		end
		local next, next_places = table.clone(projects), table.clone(places)
		if keep_project then
			next[d] = p :: string
		end
		if keep_place then
			next_places[p :: string] = d
		end
		M.remembered:set { device = d, projects = next, places = next_places }
	end)

	local refs = ui.state(if c.slot then `chat_where_refs.{c.slot}` else "chat_where_refs", { key = "", state = "idle", list = {} } :: Refs)
	local project_was: string? = c.project:peek()
	local asked: string? = nil
	ui.effect(function()
		local id = c.project:get()
		if not c.active() then
			return
		end
		if id ~= project_was then
			local moved = project_was ~= nil
			project_was = id
			if moved and c.branch:peek() ~= nil then
				c.branch:set(nil)
			end
		end
		local p = project_row(id)
		local repo = if on_cloud() then cloud_repo(p) else nil
		if p and repo then
			local key = `cloud|{repo.name}`
			local was = refs:peek()
			if was.key == key and (was.state == "ready" or was.state == "error" or (was.state == "loading" and asked == key)) then
				return
			end
			asked = key
			refs:set { key = key, state = "loading", list = {} }
			cloud.branches(repo.name, repo.branch):after(function(list: any)
				if refs:peek().key == key then
					refs:set { key = key, state = "ready", list = list or {} }
				end
			end, function()
				if refs:peek().key == key then
					refs:set { key = key, state = "error", list = {} }
				end
			end)
			return
		end
		if not p or not p.git or in_box() then
			if refs:peek().key ~= "" then
				refs:set { key = "", state = "idle", list = {} }
			end
			return
		end
		local d = device_row(p.device)
		local key = `{p.id}|{p.device}|{p.path}`
		if d and not online(d) then
			if refs:peek().key ~= key or refs:peek().state ~= "away" then
				refs:set { key = key, state = "away", list = {} }
			end
			return
		end
		local was = refs:peek()
		if was.key == key and (was.state == "ready" or was.state == "error" or (was.state == "loading" and asked == key)) then
			return
		end
		asked = key
		refs:set { key = key, state = "loading", list = if was.key == key then was.list else {} }
		local here = sessions.now:peek().here
		local ok, answer = pcall(store.refs, p.path, if p.device ~= here then p.device else nil)
		if not ok or answer == nil then
			refs:set { key = key, state = "error", list = {} }
			return
		end
		answer:after(function(list: any)
			if refs:peek().key == key then
				refs:set { key = key, state = "ready", list = list or {} }
			end
		end, function()
			if refs:peek().key == key then
				refs:set { key = key, state = "error", list = {} }
			end
		end)
	end)
	ui.effect(function()
		local r = refs:get()
		if not c.active() or r.state ~= "ready" or #r.list == 0 then
			return
		end
		local chosen = c.branch:peek()
		for _, ref in r.list do
			if ref.name == chosen then
				return
			end
		end
		local pick = r.list[1]
		for _, ref in r.list do
			if ref.current then
				pick = ref
			end
		end
		c.branch:set(pick.name)
	end)

	local branches = ui.computed(function(): { any }
		local out = {}
		for _, ref in refs:get().list do
			table.insert(out, {
				value = ref.name,
				label = ref.name,
				icon = "git-branch",
				tag = if ref.current
					then ui.t(if on_cloud() then "chat.where.branch.default" else "chat.where.branch.current"):get()
					elseif ref.worktree then ui.t("chat.where.branch.worktree"):get()
					else nil,
			})
		end
		return out
	end)
	local function branches_empty(query: string): any
		local r = refs:peek()
		if query ~= "" then
			return { title = ui.t("chat.where.branches_empty.no_matches"), hint = ui.t("chat.where.branches_empty.no_matches_hint", { query = query }) }
		elseif r.state == "loading" then
			return { title = ui.t("chat.where.branches_empty.loading") }
		elseif r.state == "away" then
			return { title = ui.t("chat.where.branches_empty.offline"), hint = ui.t("chat.where.branches_empty.offline_hint") }
		elseif r.state == "error" then
			if on_cloud() then
				return { title = ui.t("chat.where.branches_empty.error"), hint = ui.t("chat.where.branches_empty.error_cloud_hint") }
			end
			return { title = ui.t("chat.where.branches_empty.error"), hint = ui.t("chat.where.branches_empty.error_hint") }
		end
		return { title = ui.t("chat.where.branches_empty.none"), hint = ui.t("chat.where.branches_empty.none_hint") }
	end

	local function chosen_ref(): store.Ref?
		local name = c.branch:get()
		for _, ref in refs:get().list do
			if ref.name == name then
				return ref
			end
		end
		return nil
	end
	-- Uncommitted work belongs to the branch that is checked out, so only then is there anything to bring along.
	local function can_carry(): boolean
		local p = project_row(c.project:get())
		if not new_box() or not p or not p.git then
			return false
		end
		local ref = chosen_ref()
		return ref ~= nil and ref.current == true
	end

	-- Whether what blocks the send is put right in Settings, Boxes.
	local fixable = ui.computed(function(): boolean
		return c.active() and new_box() ~= nil and boxes.fixable(c.device:get())
	end)
	-- Opens Settings, Boxes on the computer it's about: the row's that was pressed, or the chosen one's.
	local function fix(place: string?)
		boxes.look_at(boxes.other_at(if boxes.provider_at(place) then place else c.device:peek()))
		route.settings("boxes")
	end
	local blocked = ui.computed(function(): string?
		if not c.active() then
			return nil
		end
		local id = c.project:get()
		if id and id ~= M.NO_PROJECT then
			local p = project_row(id)
			if not p then
				return ui.t("chat.where.blocked.project_gone"):get()
			end
		end
		if on_cloud() and (id == nil or id == M.NO_PROJECT) then
			return ui.t("chat.where.blocked.cloud_needs_project"):get()
		end
		if new_box() then
			-- Said and not worked around: a chat meant for a Box never runs on a computer itself instead, nor on another one.
			local place = c.device:get()
			local other = device_row(boxes.other_at(place))
			if other and not online(other) then
				return ui.t("boxes.reach.offline", { device = other.name }):get()
			end
			local why = boxes.reason(place)
			if why then
				return why
			end
			local p = project_row(id)
			if not p or p.device ~= computer_of(place) then
				return ui.t("chat.where.blocked.box_needs_project"):get()
			elseif not p.git then
				return if other
					then ui.t("chat.where.blocked.box_needs_git_on", { device = other.name }):get()
					else ui.t("chat.where.blocked.box_needs_git"):get()
			end
		end
		return nil
	end)
	local function plan(): Plan
		local p = project_row(c.project:peek())
		if not p then
			return { project = nil, device = c.device:peek(), branch = nil, cwd = nil, worktree = false }
		end
		local name = c.branch:peek()
		if c.device:peek() == M.CLOUD and cloud_repo(p) then
			return { project = p.id, device = nil, branch = name, cwd = nil, worktree = false, cloud = true }
		end
		local provider = boxes.provider_at(c.device:peek())
		if provider then
			return {
				project = p.id,
				device = nil,
				branch = name,
				cwd = nil,
				worktree = false,
				box = {
					provider = provider,
					carryChanges = can_carry() and c.carry ~= nil and c.carry:peek(),
					on = boxes.other_at(c.device:peek()),
				},
			}
		end
		if c.checkout:peek() == "worktree" and p.git then
			return { project = p.id, device = p.device, branch = name, cwd = p.path, worktree = true }
		end
		for _, ref in refs:peek().list do
			if ref.name == name and ref.worktree then
				return { project = p.id, device = p.device, branch = name, cwd = ref.worktree, worktree = false }
			end
		end
		return { project = p.id, device = p.device, branch = name, cwd = p.path, worktree = false }
	end

	return {
		devices = devices,
		projects = projects,
		branches = branches,
		branches_empty = branches_empty,
		blocked = blocked,
		fixable = fixable,
		fix = fix,
		can_carry = can_carry,
		plan = plan,
		refs = refs,
	}
end

return M
