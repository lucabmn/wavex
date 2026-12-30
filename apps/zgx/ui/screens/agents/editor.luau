-- Making an agent, and changing one: its face, its name, what it is for, its group, where it runs, its instructions, the model its chats start with, and whether it is the chief. What is set seldom (its group, the model its chats start with, what it may do unasked, its voice, the apps and servers it may use) is folded away.

local ds = require("@ds")
local toast = require("@ds/toast")
local EmojiPicker = require("@ds/emoji_picker")
local field_label = require("@ds/field").label
local auth = require("@account/auth")
local cloud = require("@account/cloud")
local private = require("@app/screens/agents/private_cloud")
local integrations = require("@account/integrations")
local mcp = require("@account/mcp")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local team = require("@account/team")
local store = require("@app/screens/chat/store")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local tools = require("@app/screens/agents/tools")

local M = {}

-- What a registry row can carry; anything longer belongs in files in the agent's folder. The engine and the edge hold the same figure (wavex_proto::MAX_AGENT_INSTRUCTIONS_UNITS), and measure as `units` does.
local MAX_INSTRUCTIONS = 12000

-- What one character of `s` measures as the engine and the edge measure instructions (`JSON.stringify(text).length` without its quotes): one escaped counts two, another control character six, one past the first plane two, any other one.
local function unit_of(code: number): number
	if code == 0x22 or code == 0x5C or code == 0x08 or code == 0x0C or code == 0x0A or code == 0x0D or code == 0x09 then
		return 2
	elseif code < 0x20 then
		return 6
	end
	return if code >= 0x10000 then 2 else 1
end

-- How long `s` is as the engine and the edge count instructions.
local function units(s: string): number
	if utf8.len(s) == nil then
		return #s
	end
	local n = 0
	for _, code in utf8.codes(s) do
		n += unit_of(code)
	end
	return n
end

-- `s` cut to what measures `most` as `units` counts.
local function clipped_units(s: string, most: number): string
	if utf8.len(s) == nil then
		return string.sub(s, 1, most)
	end
	local n = 0
	for at, code in utf8.codes(s) do
		n += unit_of(code)
		if n > most then
			return string.sub(s, 1, at - 1)
		end
	end
	return s
end
local NEW_GROUP = "::new"
local SWATCH, RING = 16, 24
-- The face shown while it is edited: as large as the colours and the emoji beside it are tall.
local FACE = 56

local open = ui.state("agent_edit_open", false)
local editing = ui.state("agent_edit_id", nil :: string?)
local name = ui.state("agent_edit_name", "")
local role = ui.state("agent_edit_role", "")
local group = ui.state("agent_edit_group", "")
local new_group = ui.state("agent_edit_new_group", "")
local device = ui.state("agent_edit_device", "")
local place = ui.state("agent_edit_place", "host" :: roster.Place)
-- An interrupted save may already have reserved a machine. Keep its id and
-- home for the entire retry, even if the registry watch has not caught up.
local reservation = ui.state("agent_edit_reservation", nil :: string?)
local offer = ui.state("agent_edit_cloud_offer", nil :: cloud.Status?)
local refusal = ui.state("agent_edit_cloud_refusal", nil :: string?)
local checking = ui.state("agent_edit_cloud_checking", true)
local check_turn, edit_turn = 0, 0
local owner, team_org, team_member = "", "", ""
local hue = ui.state("agent_edit_hue", nil :: string?)
local emoji = ui.state("agent_edit_emoji", nil :: string?)
local emoji_open = ui.state("agent_edit_emoji_open", false)
local emoji_recents = ui.persist("agent_edit_emoji_recents", {} :: { string })
local emoji_tone = ui.persist("agent_edit_emoji_tone", 0)
-- What a new chat of its starts with: a model as the catalog names it, how hard it thinks, the model's own options, and what it may do without asking.
local picked_model = ui.state("agent_edit_model", nil :: string?)
local effort = ui.state("agent_edit_effort", nil :: string?)
local options = ui.state("agent_edit_options", {} :: { [string]: string })
local access = ui.state("agent_edit_access", "full")
local voice = ui.state("agent_edit_voice", "")
local more = ui.state("agent_edit_more", false)
local instructions = ui.state("agent_edit_instructions", "")
local chief = ui.state("agent_edit_chief", false)
-- The apps it may use, by id.
local may = ui.state("agent_edit_may", {} :: { [string]: boolean })
-- The MCP servers it may call: every one, or the ones named here by id.
local every_server = ui.state("agent_edit_every_server", true)
local may_call = ui.state("agent_edit_may_call", {} :: { [string]: boolean })
local busy = ui.state("agent_edit_busy", false)
local unnamed = ui.state("agent_edit_unnamed", false)
local saved: ((id: string) -> ())? = nil
-- One of a team's agents rather than one of the person's own (account/team). It lives on one of the team's devices, so it has no place to run in, no voice and is no chief, and what this computer offers (its models, its servers) says nothing of it: its harness, its model and the servers it may call are written out.
local for_team = ui.state("agent_edit_team", false)
local team_harness = ui.state("agent_edit_team_harness", "")
local team_model = ui.state("agent_edit_team_model", "")
local team_apps = ui.state("agent_edit_team_apps", {} :: { string })
local team_servers = ui.state("agent_edit_team_servers", {} :: { string })
-- What the team's device picked says it offers, asked when the editor opens on it and again when another is picked: its harnesses, and the models of the harness picked. `state` is "asking", "ready", "failed" (`why` in the team's words, or nil where it didn't answer in time), or "none" with no device to ask; models are "unlisted" for a harness the device doesn't list.
type Offer = { device: string, state: string, harnesses: { any }, why: string? }
type Offered = { device: string, harness: string, state: string, models: { any }, why: string? }
local team_offer = ui.state("agent_edit_team_offer", { device = "", state = "none", harnesses = {} } :: Offer)
local team_offered_models = ui.state("agent_edit_team_offered_models", { device = "", harness = "", state = "none", models = {} } :: Offered)
-- Why the team refused to move the agent to the device picked, in its words; "" while nothing was refused.
local team_home_refused = ui.state("agent_edit_team_home_refused", "")
-- How long a device is waited for before harness and model are written out instead; the team gives up on one after 15 seconds.
local OFFER_WAIT_MS = 20000
local offer_turn, models_turn = 0, 0
-- The harness last picked, so picking another clears a model that was the other's.
local picked_harness = ""

local function trimmed(s: string): string
	return string.match(s, "^%s*(.-)%s*$") or ""
end

-- The computers an agent can live on: every one of the person's, less those whose Wavex says it runs no agents. One that hasn't said is left in: the engine refuses one that can't.
local function homes(devices: { sessions.Device }): { sessions.Device }
	local out: { sessions.Device } = {}
	for _, d in sessions.computers(devices, true) do
		if d.here or d.agents ~= false then
			table.insert(out, d)
		end
	end
	return out
end

local function computers(): { sessions.Device }
	return homes(sessions.devices:get())
end

-- Why the agent can't run in a Box on the computer picked; nothing when it can.
local function sandbox_blocked(): string?
	if not auth.signed_in:get() then
		return ui.t("agents.edit.place_why.signed_out"):get()
	end
	local id = device:get()
	local none = ui.t("agents.edit.place_why.no_sandboxes", { device = model.device_name(id) or "" }):get()
	if id == "" or id == sessions.here:get() then
		-- This computer's engine says it of itself, in its own words when it can't.
		local kept = roster.boxes_here()
		if kept.known and kept.unavailable == nil and not kept.none then
			return nil
		end
		return kept.unavailable or none
	end
	return if sessions.runs_sandboxes(id) == true then nil else none
end

local function cloud_blocked(): string?
	local why = private.blocked(device:get()) or refusal:get()
	if why then
		return why
	end
	return if checking:get() then ui.t("agents.cloud.checking"):get() else nil
end

local function check_cloud(home: string)
	check_turn += 1
	local turn = check_turn
	offer:set(nil)
	refusal:set(nil)
	checking:set(true)
	if home == "" then
		return
	end
	local function failed_check(err: any)
		if turn == check_turn then
			refusal:set(private.failure(err))
		end
	end
	roster.cloud_status():after(function(status: cloud.Status)
		if turn ~= check_turn then
			return
		end
		if not status.available or not status.agent_sessions then
			refusal:set(ui.t("agents.cloud.unavailable"):get())
		elseif status.state ~= "ready" or not cloud.is_on(status) then
			refusal:set(ui.t("agents.cloud.off"):get())
		else
			offer:set(status)
			roster.cloud_sessions(home):after(function(list: roster.CloudMachines)
				if turn == check_turn then
					refusal:set(private.unavailable(list))
					checking:set(false)
				end
			end, failed_check)
		end
	end, failed_check)
end

local function cost(): string
	local status = offer:get()
	if status then
		for _, m in status.machines or {} do
			if m.id == status.machine and m.rate > 0 then
				local key = if m.rate == 1 then "agents.cloud.cost_one" else "agents.cloud.cost"
				return ui.t(key, { machine = m.name or m.id, rate = tostring(m.rate) }):get()
			end
		end
	end
	return ui.t("agents.cloud.cost_unknown"):get()
end

local ACCESS_KEPT: { [string]: string } = { supervised = "supervised", edits = "auto-accept-edits", auto = "auto" }
local ACCESS_SHOWN: { [string]: string } = { supervised = "supervised", ["auto-accept-edits"] = "edits", auto = "auto" }

local function catalog(): any
	local shown = store.catalog:get() :: any
	if place:get() == "cloud" and shown.device ~= "cloud" then
		return { models = {}, harnesses = {}, complete = false }
	end
	return shown
end

local function offered(value: string?): ds.Model?
	for _, m in catalog().models or {} do
		if m.value == value then
			return m
		end
	end
	return nil
end

local function cloud_issue(): string?
	if for_team:get() or place:get() ~= "cloud" then
		return nil
	end
	local why = cloud_blocked()
	if why then
		return why
	elseif catalog().complete ~= true then
		return ui.t("agents.cloud.checking_models"):get()
	elseif #(catalog().models or {}) == 0 then
		return ui.t("agents.cloud.no_models"):get()
	elseif picked_model:get() and not offered(picked_model:get()) then
		return ui.t("agents.cloud.bad_model"):get()
	end
	return nil
end

-- The catalog's name for a model of a harness, or how it would name one it doesn't offer.
local function named_model(harness: string, id: string): string
	for _, m in store.catalog:peek().models or {} do
		if m.harness == harness and (m.value == `{harness}/{id}` or m.value == id) then
			return m.value
		end
	end
	return `{harness}/{id}`
end

-- Models named by an agent's own config or a template, which the catalog shown may not offer: what each is, by the name it goes under here.
local known_models: { [string]: { harness: string, id: string } } = {}

local function resolved(value: string?): { harness: string, id: string }?
	if not value then
		return nil
	end
	local m = offered(value)
	if m then
		local lead = m.harness .. "/"
		return { harness = m.harness, id = if string.sub(value, 1, #lead) == lead then string.sub(value, #lead + 1) else value }
	end
	return known_models[value]
end

-- The config a save writes: what the agent had, with the model, the reasoning and the access as they are set here. Nothing while no model is chosen: a config names its harness.
local function config_now(had: { [string]: any }?): { [string]: any }?
	local value = picked_model:peek()
	local what = resolved(value)
	if not what then
		return nil
	end
	local config: { [string]: any } = if had then table.clone(had) else { sandbox = "workspace-write" }
	local same = had ~= nil and had.harness == what.harness and had.model == what.id
	config.harness = what.harness
	config.model = what.id
	config.reasoning = effort:peek()
	local chosen: { [string]: any } = {}
	-- An option of the model it had that has no choice here (its fast mode) stays with that model.
	if same then
		for key, kept in had.modelOptions or {} do
			chosen[key] = kept
		end
	end
	for key, choice in options:peek() do
		if choice ~= "" then
			chosen[key] = choice
		end
	end
	-- No options is no field: a table with nothing in it reads as a list.
	config.modelOptions = if next(chosen) ~= nil then chosen else nil
	config.access = ACCESS_KEPT[access:peek()]
	return config
end

-- The models offered are those of the computer the agent runs on. The catalog is the composer's own (chat/store), so it is handed back as it was once the editor closes.
local lent: { device: string? }? = nil
local function look_at(id: string?)
	pcall(store.catalog_on, id)
end

-- What a new agent can start from: a name, a role and instructions, which the person then makes their own.
local TEMPLATES = { "chief", "research", "developer", "office" }
local start_from: (template: string) -> ()

-- Opens on the agent `id`, or on a new one. `on_saved` hears the id once it is saved. A new one starts from `from.template` when it names one of the templates (`{ template = "chief" }`: the office's "Create your chief"); `from` may stand in for `on_saved`.
function M.open(id: string?, on_saved: (((id: string) -> ()) | { template: string? })?, from: { template: string? }?)
	if type(on_saved) == "table" then
		from, on_saved = on_saved, nil
	end
	edit_turn += 1
	local user = auth.user:peek()
	owner = if user then user.id else ""
	local a: roster.Agent? = nil
	for _, each in roster.now:peek().agents or {} do
		if each.id == id then
			a = each
		end
	end
	saved = on_saved :: any
	ui.batch(function()
		for_team:set(false)
		reservation:set(nil)
		editing:set(if a then a.id else nil)
		name:set(if a then a.name else "")
		role:set(if a then a.role or "" else "")
		group:set(if a then a.groupId or "" else "")
		new_group:set("")
		-- An agent whose group is gone is in none.
		if a and a.groupId and not model.group(a.groupId) then
			group:set("")
		end
		-- A new one starts on the computer the person prefers; they may pick another.
		local able = homes(sessions.devices:peek())
		device:set(if a then a.homeDeviceId else sessions.home_for_new(able) or sessions.now:peek().here or "")
		place:set(if a and (a.place == "sandbox" or a.place == "cloud") then a.place else "host")
		hue:set(if a and a.icon then a.icon.hue else nil)
		emoji:set(if a and a.icon then a.icon.emoji else nil)
		emoji_open:set(false)
		local config: { [string]: any }? = if a then a.config else nil
		known_models = {}
		local value: string? = nil
		if config and type(config.harness) == "string" and type(config.model) == "string" then
			value = named_model(config.harness, config.model)
			known_models[value] = { harness = config.harness, id = config.model }
		end
		picked_model:set(value)
		effort:set(if config and type(config.reasoning) == "string" then config.reasoning else nil)
		local kept: { [string]: string } = {}
		for key, choice in (if config then config.modelOptions else nil) or {} do
			if type(choice) == "string" then
				kept[key] = choice
			end
		end
		options:set(kept)
		access:set((if config then ACCESS_SHOWN[config.access or ""] else nil) or "full")
		voice:set(if a then a.voice or "" else "")
		more:set(false)
		instructions:set(if a then a.instructions or "" else "")
		chief:set(a ~= nil and a.chief == true)
		local allowed: { [string]: boolean } = {}
		for _, app in (if a then a.allowedIntegrations else nil) or {} do
			allowed[app] = true
		end
		may:set(allowed)
		local named = if a then a.allowedServers else nil
		local callable: { [string]: boolean } = {}
		for _, server in named or {} do
			callable[server] = true
		end
		every_server:set(named == nil)
		may_call:set(callable)
		busy:set(false)
		unnamed:set(false)
		open:set(true)
	end)
	local template = if from then from.template else nil
	if a == nil and template and table.find(TEMPLATES, template) then
		start_from(template)
	end
	integrations.load()
end

local function team_agent(id: string?): team.Agent?
	for _, each in team.now:peek().agents or {} do
		if each.id == id then
			return each
		end
	end
	return nil
end

-- The team's devices an agent can live on: those that signed in.
local function team_homes(): { team.Device }
	local out: { team.Device } = {}
	for _, d in team.devices:get() do
		if d.enrolled then
			table.insert(out, d)
		end
	end
	return out
end

-- Opens on the team's agent `id`, or on a new one for the team. `on_saved` hears the id once it is saved.
function M.open_team(id: string?, on_saved: ((id: string) -> ())?)
	edit_turn += 1
	local now = team.now:peek()
	team_org, team_member = now.org, now.member
	reservation:set(nil)
	local a = team_agent(id)
	saved = on_saved
	ui.batch(function()
		for_team:set(true)
		editing:set(if a then a.id else nil)
		name:set(if a then a.name else "")
		role:set(if a then a.role or "" else "")
		local in_group = if a then a.groupId or "" else ""
		local kept = false
		for _, g in team.now:peek().groups or {} do
			kept = kept or g.id == in_group
		end
		group:set(if kept then in_group else "")
		new_group:set("")
		local home = if a then a.homeDeviceId else ""
		-- One whose device was removed from the team starts on one that is there, as a new one does.
		local gone = a ~= nil
		for _, d in team.now:peek().devices or {} do
			gone = gone and d.id ~= home
		end
		if not a or (gone and team.now:peek().synced) then
			home = ""
			for _, d in team.now:peek().devices or {} do
				if d.enrolled and home == "" then
					home = d.id
				end
			end
		end
		device:set(home)
		place:set("host")
		hue:set(if a and a.icon then a.icon.hue else nil)
		emoji:set(if a and a.icon then a.icon.emoji else nil)
		emoji_open:set(false)
		local config: { [string]: any }? = if a then a.config else nil
		team_harness:set(if config and type(config.harness) == "string" then config.harness else "")
		picked_harness = team_harness:peek()
		team_model:set(if config and type(config.model) == "string" then config.model else "")
		team_apps:set(table.clone((if a then a.allowedIntegrations else nil) or {}))
		team_servers:set(table.clone((if a then a.allowedServers else nil) or {}))
		local allowed: { [string]: boolean } = {}
		for _, app in (if a then a.allowedIntegrations else nil) or {} do
			allowed[app] = true
		end
		may:set(allowed)
		picked_model:set(nil)
		effort:set(nil)
		options:set({})
		voice:set("")
		chief:set(false)
		more:set(false)
		instructions:set(if a then a.instructions or "" else "")
		busy:set(false)
		unnamed:set(false)
		open:set(true)
	end)
	integrations.load()
end

-- Fills a new agent from one of `TEMPLATES`.
function start_from(template: string)
	local taken = false
	for _, a in model.live:peek() do
		taken = taken or a.chief == true
	end
	ui.batch(function()
		if trimmed(name:peek()) == "" then
			name:set(ui.t(`agents.templates.{template}.name`):get())
		end
		role:set(ui.t(`agents.templates.{template}.role`):get())
		instructions:set(ui.t(`agents.templates.{template}.instructions`):get())
		-- There is one chief: the template makes one only where there is none.
		chief:set(template == "chief" and not taken)
		unnamed:set(false)
	end)
end

-- An agent as a file: who it is and how it works. It names nothing the agent may reach or do unasked, no chief, and no computer or place to run in, which are the person's to say here and never a file's.
local TEMPLATE_KIND = "wavex-agent"
-- Whether the last file taken named a model this computer doesn't offer.
local model_left_out = false

local function clipped(s: string, most: number): string
	local past = utf8.offset(s, most + 1)
	return if past then string.sub(s, 1, past - 1) else s
end

local function template_filter(): { any }
	return { { ui.t("agents.templates.file"):get(), { "json" } } }
end

local function template_text(): string
	return ui.json.encode({
		kind = TEMPLATE_KIND,
		version = 1,
		name = trimmed(name:peek()),
		role = trimmed(role:peek()),
		instructions = instructions:peek(),
		hue = hue:peek(),
		emoji = emoji:peek(),
		voice = if voice:peek() ~= "" then voice:peek() else nil,
		model = (function(): any
			local what = resolved(picked_model:peek())
			return if what then { harness = what.harness, id = what.id, reasoning = effort:peek() } else nil
		end)(),
	}, { pretty = true })
end

-- Fills the editor from a template's text; false where the text isn't one.
local function take(text: string): boolean
	local ok, t = pcall(ui.json.decode, text)
	if not ok or type(t) ~= "table" or t.kind ~= TEMPLATE_KIND or type(t.name) ~= "string" or trimmed(t.name) == "" then
		return false
	end
	ui.batch(function()
		name:set(clipped(trimmed(t.name), 128))
		role:set(if type(t.role) == "string" then clipped(trimmed(t.role), 320) else "")
		instructions:set(if type(t.instructions) == "string" then clipped_units(t.instructions, MAX_INSTRUCTIONS) else "")
		if type(t.hue) == "string" and table.find(model.HUES, t.hue) then
			hue:set(t.hue)
		end
		if type(t.emoji) == "string" and t.emoji ~= "" then
			emoji:set(clipped(t.emoji, 16))
		end
		-- A voice or a model is taken only where it is one of those offered here.
		if type(t.voice) == "string" and table.find(roster.voices:peek(), t.voice) then
			voice:set(t.voice)
		end
		model_left_out = false
		local wanted = t.model
		if type(wanted) == "table" and type(wanted.harness) == "string" and type(wanted.id) == "string" then
			local found: ds.Model? = nil
			for _, m in (store.catalog:peek() :: any).models or {} do
				if m.harness == wanted.harness and (m.value == `{wanted.harness}/{wanted.id}` or m.value == wanted.id) then
					found = m
				end
			end
			if found then
				local level: string? = nil
				for _, l in found.efforts or {} do
					if l.value == wanted.reasoning then
						level = l.value
					end
				end
				picked_model:set(found.value)
				effort:set(level)
				options:set({})
			else
				model_left_out = true
			end
		end
		unnamed:set(false)
	end)
	return true
end

local function not_a_template(err: any)
	toast.show { title = ui.t("agents.templates.not_one"):get(), body = if err ~= nil then parts.why(err) else nil, tone = "danger" }
end

local function import_template()
	ui.open_files({ title = ui.t("agents.templates.from_file"):get(), filters = template_filter() }):after(function(files: any)
		local file = type(files) == "table" and files[1]
		if not file then
			return
		end
		ui.read_file(file):after(function(text: any)
			if type(text) ~= "string" or not take(text) then
				not_a_template(nil)
			elseif model_left_out then
				toast.show { title = ui.t("agents.templates.no_model"):get(), body = ui.t("agents.templates.no_model_body"):get() }
			end
		end, not_a_template)
	end, not_a_template)
end

local function export_template()
	local called = trimmed(name:peek())
	if called == "" then
		unnamed:set(true)
		return
	end
	local function failed_to_save(err: any)
		toast.show { title = ui.t("agents.templates.save_failed"):get(), body = parts.why(err), tone = "danger" }
	end
	local file_name = string.gsub(string.lower(called), "[^%w]+", "-")
	ui.save_file({
		title = ui.t("agents.templates.save"):get(),
		name = `{if file_name == "" or file_name == "-" then "agent" else file_name}.wavex-agent.json`,
		filters = template_filter(),
	}):after(function(file: any)
		if not file then
			return
		end
		ui.write_file(file, template_text()):after(function()
			toast.show { title = ui.t("agents.templates.saved"):get(), tone = "success" }
		end, failed_to_save)
	end, failed_to_save)
end

local function templates(): Node
	local buttons: { Node } = {}
	for _, template in TEMPLATES do
		local button = ds.Button {
			ui.t(`agents.templates.{template}.name`) :: any,
			tone = "secondary",
			size = "sm",
			on_click = function()
				start_from(template)
			end,
		}
		-- A team has no chief.
		table.insert(
			buttons,
			if template == "chief"
				then ui.show(function(): boolean
					return not for_team:get()
				end, button)
				else button
		)
	end
	table.insert(
		buttons,
		ds.Button {
			ui.t("agents.templates.from_file") :: any,
			tone = "secondary",
			size = "sm",
			on_click = import_template,
		}
	)
	return ui.column {
		w_full = true,
		gap = "$space.2",
		field_label(ui.t("agents.templates.label")),
		ui.row {
			role = "group",
			label = ui.t("agents.templates.label"),
			w_full = true,
			gap = "$space.2",
			flex_wrap = true,
			table.unpack(buttons),
		},
	}
end

local function shown_hue(): string
	return hue:get() or model.hue({ id = editing:get() or name:get(), icon = nil })
end

local function failed(err: any)
	busy:set(false)
	toast.show { title = ui.t("agents.edit.failed"):get(), body = parts.why(err), tone = "danger" }
end

local function permitted(harness: string): boolean
	return harness == "codex" or harness == "muse"
end

local function listed_harness(offer: Offer, harness: string): any
	for _, h in offer.harnesses do
		if h.id == harness then
			return h
		end
	end
	return nil
end

local function runnable(harness: string): boolean
	local offer = team_offer:get()
	local h = listed_harness(offer, harness)
	return permitted(harness) and (offer.state ~= "ready" or (h ~= nil and h.fits ~= false))
end

-- A legacy choice stays visible and can survive an unrelated edit. Never
-- infer a new harness from the device default or rewrite an old model.
local function team_choice_blocked(): boolean
	if not for_team:get() then
		return false
	end
	local harness = trimmed(team_harness:get())
	if runnable(harness) then
		return false
	end
	local a = team.agent(editing:get())
	local kept = if a then a.config else nil
	return not a or harness ~= (if kept then kept.harness or "" else "")
		or trimmed(team_model:get()) ~= (if kept then kept.model or "" else "")
end

-- Saves one of the team's agents. Who it is goes as for any agent; where it lives is one of the team's devices, said once; and what it may reach is always said, since a team's agent with nothing named reaches nothing in a member's chat.
local function save_team(called: string)
	local turn = edit_turn
	local id = editing:peek()
	local current = team_agent(id)
	local had: roster.Icon? = if current then current.icon else nil
	local icon: roster.Icon? = nil
	local glyph = emoji:peek()
	if hue:peek() or glyph or (had and had.emoji) then
		local next = table.clone(had or {}) :: roster.Icon
		next.hue = hue:peek() or next.hue or model.hue({ id = id or called, icon = nil })
		next.emoji = glyph
		if glyph then
			next.image = nil
		end
		icon = next
	end
	local function write(group_id: string)
		if turn ~= edit_turn or not open:peek() then
			return
		end
		if team_choice_blocked() then
			busy:set(false)
			return
		end
		local patch: { [string]: any } = {
			name = called,
			role = trimmed(role:peek()),
			groupId = group_id,
			instructions = instructions:peek(),
			icon = icon,
		}
		local harness = trimmed(team_harness:peek())
		local kept: { [string]: any }? = if current then current.config else nil
		if harness ~= "" then
			local wanted = trimmed(team_model:peek())
			local config: { [string]: any } = if kept then table.clone(kept) else { sandbox = "workspace-write" }
			-- How hard it thinks and the model's own options were another model's: they go with it.
			if not kept or kept.harness ~= harness or (kept.model or "") ~= wanted then
				config.reasoning = nil
				config.modelOptions = nil
			end
			config.harness = harness
			config.model = if wanted ~= "" then wanted else nil
			-- No options is no field: a table with nothing in it reads as a list.
			if type(config.modelOptions) == "table" and next(config.modelOptions) == nil then
				config.modelOptions = nil
			end
			patch.config = config
		end
		-- Its home is said when it is made, and again only to move it (as for one whose device is gone from the team); the team moves where it runs with it.
		local moving = current ~= nil and device:peek() ~= "" and device:peek() ~= (current :: team.Agent).homeDeviceId
		if not id or moving then
			patch.homeDeviceId = if device:peek() ~= "" then device:peek() else nil
		end
		local apps: { string } = {}
		local now = integrations.now:peek()
		if now.available and #now.apps > 0 then
			-- Picked from the apps this computer knows; one it doesn't know stays as it was.
			local known: { [string]: boolean } = {}
			for _, app in now.apps do
				known[app.id] = true
				if may:peek()[app.id] then
					table.insert(apps, app.id)
				end
			end
			for _, app in (if current then current.allowedIntegrations else nil) or {} do
				if not known[app] then
					table.insert(apps, app)
				end
			end
		else
			apps = table.clone(team_apps:peek())
		end
		patch.allowedIntegrations = apps
		patch.allowedServers = table.clone(team_servers:peek())
		team.save_agent(id, patch):after(function(agent: any)
			if turn ~= edit_turn or not open:peek() then
				return
			end
			busy:set(false)
			open:set(false)
			local done = saved
			if done and type(agent) == "table" and agent.id then
				done(agent.id)
			end
		end, function(err: any)
			if turn ~= edit_turn or not open:peek() then
				return
			end
			-- A move the team refuses is said at the device's field, where another is picked.
			if moving then
				busy:set(false)
				team_home_refused:set(parts.why(err))
				return
			end
			failed(err)
		end)
	end
	if group:peek() ~= NEW_GROUP then
		write(group:peek())
		return
	end
	local group_name = trimmed(new_group:peek())
	if group_name == "" then
		write("")
		return
	end
	team.save_group(nil, { name = group_name }):after(function(group_id: any)
		write(if type(group_id) == "string" then group_id else "")
	end, failed)
end

local function save()
	if not open:peek() or busy:peek() or cloud_issue() or team_choice_blocked() then
		return
	end
	local called = trimmed(name:peek())
	if called == "" then
		unnamed:set(true)
		return
	end
	unnamed:set(false)
	busy:set(true)
	if for_team:peek() then
		save_team(called)
		return
	end
	local id = editing:peek()
	local turn = edit_turn
	local home = if place:peek() == "cloud" then device:peek() else nil
	-- A new one keeps the face it was shown with here.
	local figure = if id == nil then model.figure_for_new(hue:peek()) else nil
	local current: roster.Agent? = nil
	for _, each in roster.now:peek().agents or {} do
		if each.id == id then
			current = each
		end
	end
	local had: roster.Icon? = if current then current.icon else nil
	local icon: roster.Icon? = nil
	local glyph = emoji:peek()
	if hue:peek() or glyph or (had and had.emoji) then
		local next = table.clone(had or {}) :: roster.Icon
		-- An icon is never left with nothing in it: one that loses its emoji keeps the colour it was shown in.
		next.hue = hue:peek() or next.hue or model.hue({ id = id or called, icon = nil })
		next.emoji = glyph
		if glyph then
			-- An icon is an emoji or an image, never both.
			next.image = nil
		end
		icon = next
	end
	local config = config_now(if current then current.config else nil)
	local function write(group_id: string)
		if turn ~= edit_turn or not open:peek() then
			return
		end
		if cloud_issue() or (home and (home ~= device:peek() or place:peek() ~= "cloud")) then
			busy:set(false)
			return
		end
		local patch: roster.AgentPatch = {
			name = called,
			role = trimmed(role:peek()),
			groupId = group_id,
			instructions = instructions:peek(),
			chief = chief:peek(),
			icon = icon,
			voice = voice:peek(),
		}
		if config then
			patch.config = config
		elseif current and current.config and type(current.config.model) == "string" then
			-- Only an explicit model can be cleared here. A harness using
			-- its default model may still have access settings of its own.
			patch.config = ""
		end
		if not id then
			-- Where it runs is said once, when it is made.
			patch.homeDeviceId = if device:peek() ~= "" then device:peek() else nil
			patch.place = place:peek()
		end
		-- Only where the apps could be shown: a page that couldn't list them takes nothing away.
		if home then
			patch.allowedIntegrations = {}
		elseif integrations.now:peek().available then
			local allowed: { string } = {}
			local known: { [string]: boolean } = {}
			for _, app in integrations.now:peek().apps do
				known[app.id] = true
				if may:peek()[app.id] then
					table.insert(allowed, app.id)
				end
			end
			for _, app in (if current then current.allowedIntegrations else nil) or {} do
				if not known[app] then
					table.insert(allowed, app)
				end
			end
			patch.allowedIntegrations = allowed
		end
		-- The same for servers. One this computer doesn't list stays as it was: the agent's own computer may have it.
		if mcp.now:peek().loaded then
			local had = if current then current.allowedServers else nil
			if not every_server:peek() then
				local known: { [string]: boolean } = {}
				local callable: { string } = {}
				for _, server in mcp.now:peek().servers do
					known[server.id] = true
					if may_call:peek()[server.id] then
						table.insert(callable, server.id)
					end
				end
				for _, server in had or {} do
					if not known[server] then
						table.insert(callable, server)
					end
				end
				patch.allowedServers = callable
			elseif had then
				patch.allowedServers = "all"
			end
		end
		if home and not id and not reservation:peek() then
			reservation:set(store.new_id())
		end
		local saving = id or reservation:peek()
		roster.save(saving, patch, home):after(function(agent: any)
			if turn ~= edit_turn or not open:peek() then
				return
			end
			if home and (type(agent) ~= "table" or agent.id ~= saving) then
				failed(nil)
				return
			end
			busy:set(false)
			open:set(false)
			if figure and type(agent) == "table" and type(agent.id) == "string" then
				model.keep_figure(agent.id, figure)
			end
			local done = saved
			if done and type(agent) == "table" and agent.id then
				done(agent.id)
			end
		end, function(err: any)
			if turn == edit_turn and open:peek() then
				failed(err)
			end
		end)
	end
	if group:peek() ~= NEW_GROUP then
		write(group:peek())
		return
	end
	local group_name = trimmed(new_group:peek())
	if group_name == "" then
		write("")
		return
	end
	roster.save_group(nil, { name = group_name, orderKey = model.key_for_new_group() }):after(function(group_id: any)
		write(if type(group_id) == "string" then group_id else "")
	end, failed)
end

local function colours(): Node
	local swatches: { Node } = {}
	for _, h in model.HUES do
		local function chosen(): boolean
			return shown_hue() == h
		end
		table.insert(
			swatches,
			ui.button {
				label = ui.t(`shell.sidebar.project.edit.hue.{h}`),
				role = "radio",
				checked = chosen,
				w = RING,
				h = RING,
				px = 0,
				py = 0,
				shrink = 0,
				rounded = "$radius.full",
				items = "center",
				justify = "center",
				bg = "#00000000",
				border = 2,
				border_color = function(): string
					return if chosen() then "$text.primary" else "#00000000"
				end,
				cursor = "pointer",
				focus = { outline = 2, outline_offset = 2, outline_color = "$focus.ring" },
				on_click = function()
					hue:set(h)
				end,
				ui.div { w = SWATCH, h = SWATCH, rounded = "$radius.full", bg = `$palette.{h}.500` },
			}
		)
	end
	-- Its face as the sidebar and the office will draw it: its own for one that exists, the one it would be given for a new one.
	local function current(): roster.Agent?
		return roster.agent(editing:get() or "")
	end
	local face = ds.AgentCard.Face {
		size = FACE,
		name = function(): string
			return name:get()
		end,
		seed = function(): string?
			local a = current()
			return if a then a.id else nil
		end,
		shape = nil,
		hue = shown_hue,
		emoji = function(): string?
			return emoji:get()
		end,
		image = function(): string?
			local a = current()
			return if a and a.icon and not emoji:get() then a.icon.image else nil
		end,
	}
	return ui.column {
		id = "agent-edit-look",
		w_full = true,
		gap = "$space.2",
		field_label(ui.t("agents.edit.look")),
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			ui.presence(function(): string
				-- A new agent's figure follows the colour picked, as it would be cast.
				return if editing:get() then "own" else `new:{model.figure_for_new(hue:get()).shape}`
			end, function(key: string): Node
				if key == "own" then
					return face
				end
				local shape = tonumber(string.sub(key, 5))
				return ds.AgentCard.Face {
					size = FACE,
					name = function(): string
						return name:get()
					end,
					shape = shape,
					hue = shown_hue,
					emoji = function(): string?
						return emoji:get()
					end,
				}
			end, { shrink = 0, aria_hidden = true }),
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$space.2",
				ui.row {
					role = "radiogroup",
					label = ui.t("agents.edit.color"),
					gap = "$space.1",
					items = "center",
					flex_wrap = true,
					w_full = true,
					table.unpack(swatches),
				},
				ui.row {
					w_full = true,
					items = "center",
					gap = "$space.2",
					ds.Button {
						ui.t("agents.edit.emoji") :: any,
						tone = "secondary",
						size = "sm",
						on_click = function()
							emoji_open:set(not emoji_open:peek())
						end,
					},
					ui.show(
						function(): boolean
							return emoji:get() ~= nil
						end,
						ds.Button {
							ui.t("agents.edit.emoji_remove") :: any,
							tone = "ghost",
							size = "sm",
							on_click = function()
								emoji:set(nil)
								emoji_open:set(false)
							end,
						}
					),
				},
			},
		},
		ui.show(
			function(): boolean
				return emoji_open:get()
			end,
			EmojiPicker {
				id = "agent-edit-emoji",
				value = emoji,
				recents = emoji_recents,
				tone = emoji_tone,
				columns = 10,
				height = 196,
				on_pick = function(e: string)
					emoji:set(e)
					emoji_open:set(false)
				end,
			}
		),
	}
end

local function here_or(id: string): string
	return model.device_name(id) or ui.t("agents.edit.here"):get()
end

-- Where a new agent can work on the computer picked, each with what it means there or why it can't be.
local function places(): { any }
	local on = here_or(device:get())
	local no_sandbox, no_cloud = sandbox_blocked(), cloud_blocked()
	return {
		{ value = "host", label = ui.t("agents.place.host"), description = ui.t("agents.edit.place_what.host", { device = on }):get() },
		{
			value = "sandbox",
			label = ui.t("agents.place.sandbox"),
			description = no_sandbox or ui.t("agents.edit.place_what.sandbox", { device = on }):get(),
			disabled = no_sandbox ~= nil,
		},
		{ value = "cloud", label = ui.t("agents.place.cloud"), description = no_cloud or ui.t("agents.cloud.option"), disabled = no_cloud ~= nil },
	}
end

-- Where it runs is chosen once: its folder and its chats live there. A new agent picks; one that exists reads it.
local function where(): Node
	local function fixed(): boolean
		return busy:get() or reservation:get() ~= nil
	end
	local function making(): boolean
		return editing:get() == nil
	end
	return ui.column {
		id = "agent-edit-where",
		w_full = true,
		gap = "$space.4",
		ui.show(
			function(): boolean
				local choices = computers()
				return making() and (#choices > 1 or (#choices == 1 and choices[1].id ~= device:get()))
			end,
			ds.Select {
				value = device,
				disabled = fixed,
				label = ui.t("agents.edit.device"),
				w_full = true,
				options = function(): { any }
					local options: { any } = {}
					for _, d in computers() do
						table.insert(options, {
							value = d.id,
							label = d.name,
							description = if not d.here and d.online == false then ui.t("settings.devices.offline") else nil,
						})
					end
					return options
				end,
			}
		),
		ui.show(making, ds.Select { value = place, label = ui.t("agents.edit.place"), w_full = true, options = places, disabled = fixed }),
		ui.show(function(): boolean
			return place:get() == "cloud"
		end, ui.column {
			w_full = true,
			gap = "$space.1",
			ui.show(making, ds.Text { ui.t("agents.cloud.option"), style = "body", wrap = true }),
			ui.show(making, ds.Text { cost, style = "body", literal = true, wrap = true }),
			ds.Text { ui.t("agents.cloud.note"), style = "caption", tone = "secondary", wrap = true },
			ui.show(function(): boolean
				return cloud_issue() ~= nil
			end, ds.Text { function(): string
				return cloud_issue() or ""
			end, style = "caption", tone = "danger", literal = true, wrap = true }),
		}),
		ui.show(
			function(): boolean
				return not making()
			end,
			ui.column {
				w_full = true,
				gap = "$space.1",
				field_label(ui.t("agents.edit.device")),
				ds.Text {
					function(): string
						local how = ui.t(`agents.place.{place:get()}`):get()
						return `{here_or(device:get())} · {how}`
					end,
					style = "body",
					literal = true,
				},
				ds.Text { ui.t("agents.edit.where_fixed"), style = "caption", tone = "tertiary", wrap = true },
			}
		),
	}
end

-- What a chat of its starts with: the model and how hard it thinks, from what the computer it runs on offers.
local function starts_with(): Node
	return ui.column {
		id = "agent-edit-model",
		w_full = true,
		gap = "$space.2",
		field_label(ui.t("agents.edit.model")),
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.2",
			flex_wrap = true,
			ds.ModelPicker {
				model = picked_model,
				effort = effort,
				options = options,
				harnesses = function(): { any }
					return catalog().harnesses or {}
				end,
				models = function(): { any }
					return catalog().models or {}
				end,
				loading = function(): boolean
					return catalog().complete ~= true
				end,
				model_label = function(): string?
					local value = picked_model:get()
					if value == nil then
						return ui.t("agents.edit.model_default"):get()
					end
					local what = known_models[value]
					return if what then what.id else value
				end,
				tone = "filled",
			},
			ui.show(
				function(): boolean
					return picked_model:get() ~= nil
				end,
				ds.Button {
					ui.t("agents.edit.model_clear") :: any,
					tone = "ghost",
					size = "sm",
					on_click = function()
						ui.batch(function()
							picked_model:set(nil)
							effort:set(nil)
							options:set({})
						end)
					end,
				}
			),
		},
		-- Only an agent that has chats keeps theirs: a new one has none to say it of.
		ui.show(function(): boolean
			return editing:get() ~= nil
		end, ds.Text { ui.t("agents.edit.model_hint"), style = "caption", tone = "tertiary", wrap = true }),
	}
end

local ACCESS = { "supervised", "edits", "auto", "full" }

-- What it may do in a chat without asking. It is kept with the model, so there is none to set until one is chosen.
local function may_do(): Node
	local function unset(): boolean
		return picked_model:get() == nil
	end
	return ds.Select {
		value = access,
		label = ui.t("agents.edit.access"),
		w_full = true,
		disabled = unset,
		hint = function(): string
			return ui.t(if unset() then "agents.edit.access_unset" else "agents.edit.access_hint"):get()
		end,
		options = function(): { any }
			local list: { any } = {}
			for _, mode in ACCESS do
				table.insert(list, {
					value = mode,
					label = ui.t(`ds.composer.access.{mode}`),
					description = ui.t(`ds.composer.access.{mode}_hint`),
					disabled = mode == "auto" and not store.offers_auto(picked_model:get()),
				})
			end
			return list
		end,
	}
end

local function titled(s: string): string
	return string.upper(string.sub(s, 1, 1)) .. string.sub(s, 2)
end

local function speaks(): Node
	return ds.Select {
		value = voice,
		label = ui.t("settings.voice.agent.style.label"),
		w_full = true,
		options = function(): { any }
			local list: { any } = { { value = "", label = ui.t("settings.voice.agent.style.default") } }
			local listed = false
			for _, v in roster.voices:get() do
				listed = listed or v == voice:get()
				table.insert(list, { value = v, label = titled(v) })
			end
			-- One it has that isn't offered here stays its own until another is picked.
			if voice:get() ~= "" and not listed then
				table.insert(list, { value = voice:get(), label = titled(voice:get()) })
			end
			return list
		end,
	}
end

-- One app the agent may use: reading on its own, changing something only with the person's yes.
local function app_row(_a: integrations.App, _i: number, now: State<integrations.App>): Node
	local id = now:peek().id
	local on = ui.state(`agent_edit_may_{id}`, false)
	ui.effect(function()
		local want = may:get()[id] == true
		if on:peek() ~= want then
			on:set(want)
		end
	end)
	return ui.row {
		w_full = true,
		items = "center",
		gap = "$space.3",
		ui.column {
			grow = 1,
			min_w = 0,
			gap = "$space.1",
			ds.Text {
				function(): string
					return now:get().name
				end,
				style = "body",
				literal = true,
			},
			ui.show(function(): boolean
				-- For a team's agent it is each member's own account that counts, not the one here.
				local c = now:get().connection
				return not for_team:get() and not (c and c.state == "connected")
			end, ds.Text {
				function(): string
					-- A sign-in left unfinished or a connection that broke says so; one never made says where to make it.
					local c = now:get().connection
					local state = if c then c.state else "none"
					if state == "pending" or state == "broken" then
						return ui.t(`settings.integrations.state.{state}`):get()
					end
					return ui.t("agents.edit.integration_unconnected"):get()
				end,
				style = "caption",
				tone = "tertiary",
				wrap = true,
			}),
		},
		ds.Switch {
			value = on,
			label = function(): string
				return now:get().name
			end,
			on_change = function(now_on: boolean)
				may:set_key({ id }, now_on)
			end,
		},
	}
end

local function apps(): Node
	local list = ui.computed(function(): { integrations.App }
		return integrations.now:get().apps
	end)
	return ui.column {
		id = "agent-edit-integrations",
		w_full = true,
		gap = "$space.2",
		ui.column {
			w_full = true,
			gap = "$space.1",
			field_label(ui.t("agents.edit.integrations")),
			ds.Text { ui.t("agents.edit.integrations_hint"), style = "caption", tone = "tertiary", wrap = true },
		},
		-- In a sandbox the connected accounts don't reach it yet; what is picked here is kept for when they do.
		ui.show(function(): boolean
			return place:get() == "sandbox"
		end, ui.column {
			id = "agent-edit-integrations-sandbox",
			w_full = true,
			ds.Text { ui.t("agents.edit.integrations_sandbox"), style = "caption", tone = "secondary", wrap = true },
		}),
		ui.each(list :: any, app_row, {
			key = function(a: integrations.App): string
				return a.id
			end,
			w_full = true,
			gap = "$space.2",
		}),
	}
end

-- What keeps a server from being called, whether or not it is picked here (tools.luau says it for the agent as saved); nothing while it works.
local function server_words(s: mcp.Server): string
	local said = tools.server(s, true)
	if said.key == "servers.blocked_off" then
		return ui.t("agents.edit.server_off"):get()
	elseif said.key == "servers.blocked_auth" then
		return ui.t("agents.tools.servers.needs_sign_in"):get()
	elseif said.key == "servers.blocked_error" then
		local failing = ui.t("agents.tools.servers.failing"):get()
		return if said.why and said.why ~= "" then `{failing} {said.why}` else failing
	end
	return ""
end

-- One MCP server the agent may call, when it isn't every one.
local function server_row(_s: mcp.Server, _i: number, now: State<mcp.Server>): Node
	local id = now:peek().id
	local on = ui.state(`agent_edit_may_call_{id}`, false)
	ui.effect(function()
		local want = may_call:get()[id] == true
		if on:peek() ~= want then
			on:set(want)
		end
	end)
	return ui.row {
		w_full = true,
		items = "center",
		gap = "$space.3",
		ui.column {
			grow = 1,
			min_w = 0,
			gap = "$space.1",
			ds.Text {
				function(): string
					return now:get().name
				end,
				style = "body",
				literal = true,
				truncate = true,
			},
			ui.show(function(): boolean
				return server_words(now:get()) ~= ""
			end, ds.Text {
				function(): string
					return server_words(now:get())
				end,
				style = "caption",
				tone = "tertiary",
				wrap = true,
			}),
		},
		ds.Switch {
			value = on,
			label = function(): string
				return now:get().name
			end,
			on_change = function(now_on: boolean)
				may_call:set_key({ id }, now_on)
			end,
		},
	}
end

local function servers(): Node
	local list = ui.computed(function(): { mcp.Server }
		return mcp.now:get().servers
	end)
	return ui.column {
		id = "agent-edit-servers",
		w_full = true,
		gap = "$space.2",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$space.1",
				field_label(ui.t("agents.edit.servers")),
				ds.Text { ui.t("agents.edit.servers_hint"), style = "caption", tone = "tertiary", wrap = true },
			},
			ds.Switch { value = every_server, label = ui.t("agents.edit.servers") },
		},
		ui.show(
			function(): boolean
				return not every_server:get()
			end,
			ui.each(list :: any, server_row, {
				key = function(s: mcp.Server): string
					return s.id
				end,
				w_full = true,
				gap = "$space.2",
			})
		),
	}
end

-- Whether the team's agent being changed lost its home: the device it lived on was removed from the team, so another is picked for it.
local function team_home_gone(): boolean
	local id = editing:get()
	if not for_team:get() or id == nil then
		return false
	end
	return team.homeless(team.agent(id))
end

-- Whether the team's agent being changed is to move to another of the team's devices.
local function team_moving(): boolean
	local id = editing:get()
	if not for_team:get() or id == nil or device:get() == "" then
		return false
	end
	local a = team_agent(id)
	return a ~= nil and device:get() ~= a.homeDeviceId
end

-- Where one of the team's agents lives: one of the team's devices, picked when it is made, and picked again to move it (which the team may refuse: said at the field).
local function team_where(): Node
	local function making(): boolean
		return editing:get() == nil or team_home_gone()
	end
	return ui.column {
		id = "agent-edit-team-where",
		w_full = true,
		gap = "$space.2",
		ui.show(
			function(): boolean
				return #team_homes() > 0
			end,
			ds.Select {
				value = device,
				label = ui.t("agents.team.edit.device"),
				hint = ui.t("agents.team.edit.device_hint"),
				error = function(): string?
					local said = team_home_refused:get()
					return if said ~= "" then said else nil
				end,
				w_full = true,
				options = function(): { any }
					local options: { any } = {}
					for _, d in team_homes() do
						table.insert(options, {
							value = d.id,
							label = d.name or d.id,
							description = if d.online == false then ui.t("settings.devices.team.unreached") else nil,
						})
					end
					return options
				end,
			}
		),
		-- A new home for one that has chats already: what becomes of those is said before it is saved.
		ui.show(team_moving, ds.Text { ui.t("agents.team.edit.rehome_note"), style = "caption", tone = "secondary", wrap = true }),
		ui.show(function(): boolean
			return making() and #team_homes() == 0
		end, ds.Callout { tone = "warning", title = ui.t("agents.team.edit.no_device") :: any, body = ui.t("agents.team.edit.no_device_body") :: any }),
		-- With no other device to move it to, where it lives is only read.
		ui.show(
			function(): boolean
				return not making() and #team_homes() == 0
			end,
			ui.column {
				w_full = true,
				gap = "$space.1",
				field_label(ui.t("agents.team.edit.device")),
				ds.Text {
					function(): string
						return team.device_name(device:get()) or device:get()
					end,
					style = "body",
					literal = true,
				},
			}
		),
	}
end

-- Asks `call` of the team's device, and hands `settle` the list it answers with, or why there is none: the team's sentence, or nil where nothing answered in time. Only the latest question's answer is heard (`turn` names it).
local function ask_of_device(call: () -> any, turn: () -> boolean, settle: (list: { any }?, why: string?) -> ())
	local done = false
	local function once(list: { any }?, why: string?)
		if done or not turn() then
			return
		end
		done = true
		settle(list, why)
	end
	-- A window whose host can't ask the team (no such action) asks nothing.
	local ok, asked = pcall(call)
	if not ok then
		once(nil, parts.why(nil))
		return
	end
	asked:after(function(list: any)
		once(if type(list) == "table" then list else {}, nil)
	end, function(err: any)
		once(nil, parts.why(err))
	end)
	ui.after(OFFER_WAIT_MS, function()
		once(nil, nil)
	end)
end

-- Asks the team's device `on` which harnesses it offers.
local function ask_offer(on: string)
	offer_turn += 1
	local turn = offer_turn
	team_offered_models:set({ device = "", harness = "", state = "none", models = {} })
	if on == "" then
		team_offer:set({ device = "", state = "none", harnesses = {} })
		return
	end
	team_offer:set({ device = on, state = "asking", harnesses = {} })
	ask_of_device(function(): any
		return team.device_harnesses(on)
	end, function(): boolean
		return turn == offer_turn
	end, function(list: { any }?, why: string?)
		team_offer:set(if list then { device = on, state = "ready", harnesses = list } else { device = on, state = "failed", harnesses = {}, why = why })
	end)
end

-- Asks the team's device `on` which models its harness `harness` offers.
local function ask_models(on: string, harness: string)
	models_turn += 1
	local turn = models_turn
	team_offered_models:set({ device = on, harness = harness, state = "asking", models = {} })
	ask_of_device(function(): any
		return team.device_models(on, harness)
	end, function(): boolean
		return turn == models_turn
	end, function(list: { any }?, why: string?)
		team_offered_models:set(if list then { device = on, harness = harness, state = "ready", models = list } else { device = on, harness = harness, state = "failed", models = {}, why = why })
	end)
end

-- What the device was asked of the harness picked, once it is the one picked.
local function offered_models(): Offered?
	local offer, said = team_offer:get(), team_offered_models:get()
	return if said.device == offer.device and said.harness == trimmed(team_harness:get()) then said else nil
end

-- Whether harness and model are written out: the device didn't say what it offers. A model is also written out for a harness it doesn't list.
local function harness_written(): boolean
	return team_offer:get().state ~= "ready" and team_offer:get().state ~= "asking"
end
local function model_written(): boolean
	if harness_written() then
		return true
	end
	local said = offered_models()
	return said ~= nil and (said.state == "failed" or said.state == "unlisted")
end

-- The option for a value already set that the device doesn't name: kept, and said so.
local function kept_option(value: string, listed: { any }, on: string): any?
	if value == "" then
		return nil
	end
	for _, o in listed do
		if o.id == value then
			return nil
		end
	end
	return { value = value, label = value, description = ui.t("agents.team.edit.not_listed", { device = team.device_name(on) or on }) }
end

-- A new team agent always needs an explicit harness.
local function team_starts_with(): Node
	local function on(): string
		local offer = team_offer:get()
		return team.device_name(offer.device) or offer.device
	end
	local default_label = function(): string
		return ui.t("agents.team.edit.device_default"):get()
	end
	-- Why harness and model are written out, or what is being asked; nothing once the device said.
	local function status(): string
		local offer = team_offer:get()
		if offer.state == "asking" then
			return ui.t("agents.team.edit.asking", { device = on() }):get()
		elseif offer.state == "failed" then
			if offer.why == nil then
				return ui.t("agents.team.edit.offer_slow", { device = on() }):get()
			end
			return ui.t("agents.team.edit.offer_failed", { device = on(), why = offer.why }):get()
		elseif offer.state ~= "ready" then
			return ""
		end
		local said = offered_models()
		if not said then
			return ""
		elseif said.state == "asking" then
			return ui.t("agents.team.edit.asking_models", { device = on() }):get()
		elseif said.state == "unlisted" then
			return ui.t("agents.team.edit.harness_unlisted", { device = on() }):get()
		elseif said.state == "failed" then
			if said.why == nil then
				return ui.t("agents.team.edit.models_slow", { device = on() }):get()
			end
			return ui.t("agents.team.edit.models_failed", { device = on(), why = said.why }):get()
		end
		return ""
	end
	local harness_field = ui.show(
		harness_written,
		ds.TextField {
			value = team_harness,
			label = ui.t("agents.team.edit.harness"),
			placeholder = ui.t("agents.team.edit.choose_harness"),
			grow = 1,
		},
		ui.column {
			grow = 1,
			min_w = 0,
			ds.Select {
				value = team_harness,
				label = ui.t("agents.team.edit.harness"),
				w_full = true,
				disabled = function(): boolean
					return team_offer:get().state ~= "ready"
				end,
				options = function(): { any }
					local offer = team_offer:get()
					local options: { any } = { { value = "", label = if editing:get() then default_label() else ui.t("agents.team.edit.choose_harness"), disabled = true } }
					for _, h in offer.harnesses do
						local allowed = permitted(h.id)
						table.insert(options, {
							value = h.id,
							label = h.label or h.id,
							-- One the device refuses for a member's chat is shown, and not picked.
							disabled = not allowed or h.fits == false,
							description = if not allowed and (h.restricted or h.fits ~= false) then ui.t("agents.team.edit.restricted")
								elseif h.fits == false then ui.t("agents.team.edit.harness_unfit") else nil,
						})
					end
					local kept = kept_option(trimmed(team_harness:get()), offer.harnesses, offer.device)
					if kept then
						kept.disabled = true
						table.insert(options, kept)
					end
					return options
				end,
				on_change = function(value: any)
					if value ~= picked_harness then
						team_model:set("")
					end
					picked_harness = value
				end,
			},
		}
	)
	local model_field = ui.show(
		model_written,
		ds.TextField {
			value = team_model,
			label = ui.t("agents.edit.model"),
			placeholder = default_label,
			disabled = function(): boolean
				return trimmed(team_harness:get()) == ""
			end,
			grow = 1,
		},
		ui.column {
			grow = 1,
			min_w = 0,
			ds.Select {
				value = team_model,
				label = ui.t("agents.edit.model"),
				w_full = true,
				disabled = function(): boolean
					local said = offered_models()
					return not runnable(trimmed(team_harness:get())) or not said or said.state ~= "ready"
				end,
				options = function(): { any }
					local said = offered_models()
					local listed: { any } = if said and said.state == "ready" then said.models else {}
					local options: { any } = { { value = "", label = default_label() } }
					for _, m in listed do
						table.insert(options, { value = m.id, label = m.label or m.id })
					end
					local kept = if said and said.state == "ready" then kept_option(trimmed(team_model:get()), listed, said.device) else nil
					if kept then
						table.insert(options, kept)
					elseif trimmed(team_model:get()) ~= "" and #listed == 0 then
						-- Until the device said, a model already set shows as it is.
						table.insert(options, { value = team_model:get(), label = team_model:get() })
					end
					return options
				end,
			},
		}
	)
	return ui.column {
		id = "agent-edit-team-model",
		w_full = true,
		gap = "$space.2",
		ds.Text {
			function(): string
				local harness = trimmed(team_harness:get())
				local rule = ui.t("agents.team.edit.restricted"):get()
				if harness ~= "" and not runnable(harness) and editing:get() then
					return rule .. " " .. ui.t("agents.team.edit.legacy"):get()
				end
				return rule
			end,
			style = "caption",
			tone = "secondary",
			wrap = true,
		},
		ui.row {
			w_full = true,
			items = "start",
			gap = "$space.3",
			harness_field,
			model_field,
		},
		ui.show(function(): boolean
			return status() ~= ""
		end, ds.Text { status, style = "caption", tone = "secondary", wrap = true, literal = true }),
		ds.Text {
			(function(): string
				return if model_written() then ui.t("agents.team.edit.model_hint"):get() else ui.t("agents.team.edit.offer_hint", { device = on() }):get()
			end) :: any,
			style = "caption",
			tone = "tertiary",
			wrap = true,
			literal = true,
		},
	}
end

-- What one of the team's agents may reach in a member's chat: the member's connected apps it may read, and the MCP servers on its device it may call. Nothing named is nothing reached.
local function team_reach(): Node
	local list = ui.computed(function(): { integrations.App }
		return integrations.now:get().apps
	end)
	local function listed(): boolean
		local now = integrations.now:get()
		return now.available and #now.apps > 0
	end
	return ui.column {
		id = "agent-edit-team-reach",
		w_full = true,
		gap = "$space.4",
		ui.column {
			w_full = true,
			gap = "$space.2",
			ui.column {
				w_full = true,
				gap = "$space.1",
				field_label(ui.t("agents.team.edit.apps")),
				ds.Text { ui.t("agents.team.edit.apps_hint"), style = "caption", tone = "tertiary", wrap = true },
			},
			ui.show(
				listed,
				ui.each(list :: any, app_row, {
					key = function(a: integrations.App): string
						return a.id
					end,
					w_full = true,
					gap = "$space.2",
				}),
				ds.TokenField {
					value = team_apps,
					name = ui.t("agents.team.edit.apps"),
					placeholder = ui.t("agents.team.edit.apps_placeholder"),
					w_full = true,
				}
			),
		},
		ds.TokenField {
			value = team_servers,
			label = ui.t("agents.team.edit.servers"),
			hint = ui.t("agents.team.edit.servers_hint"),
			placeholder = ui.t("agents.team.edit.servers_placeholder"),
			w_full = true,
		},
	}
end

-- Its group, and the name of a new one when that is picked: built anew for each place it shows (folded away for one's own, in full for a team's).
local function group_fields(): Node
	return ui.column {
		w_full = true,
		gap = "$space.4",
		ds.Select {
			value = group,
			label = ui.t("agents.edit.group"),
			w_full = true,
			options = function(): { any }
				local options: { any } = { { value = "", label = ui.t("agents.edit.no_group") } }
				for _, g in if for_team:get() then team.groups:get() else roster.groups:get() do
					table.insert(options, { value = g.id, label = g.name })
				end
				table.insert(options, { value = NEW_GROUP, label = ui.t("agents.edit.new_group"), icon = "plus" })
				return options
			end,
		},
		ui.show(
			function(): boolean
				return group:get() == NEW_GROUP
			end,
			ds.TextField {
				value = new_group,
				label = ui.t("agents.edit.group_name"),
				w_full = true,
			}
		),
	}
end

function M.Dialog(): Node
	-- What keeps it from being saved is never folded away: the model unfolds when Cloud cannot run the one picked.
	ui.effect(function()
		if open:get() and not for_team:get() and cloud_issue() == ui.t("agents.cloud.bad_model"):get() and not more:peek() then
			more:set(true)
		end
	end)
	-- Neither an unfinished save nor a reserved Cloud id is transferable.
	ui.effect(function()
		if not open:get() then
			return
		end
		if for_team:get() then
			local now, id = team.now:get(), editing:get()
			local agent = team.agent(id)
			local allowed = if id then agent ~= nil and agent.canManage else now.admin
			if now.access == "member" and now.org == team_org and now.member == team_member and allowed then
				return
			end
		else
			local user = auth.user:get()
			if not user or user.id == owner then
				return
			end
		end
		edit_turn += 1
		saved = nil
		open:set(false)
		reservation:set(nil)
	end)
	-- Never silently change a selected Cloud machine to local execution.
	local destination = ui.computed(function(): string
		if not open:get() or for_team:get() or (editing:get() and place:get() ~= "cloud") or private.blocked(device:get()) then
			return ""
		end
		local user = auth.user:get()
		return if user then `{user.id}/{device:get()}` else ""
	end)
	local previous: string? = nil
	ui.effect(function()
		local target = destination:get()
		if previous ~= target then
			previous = target
			check_cloud(if target ~= "" then device:peek() else "")
		end
	end)
	ui.effect(function()
		if not open:get() or editing:get() ~= nil or for_team:get() then
			return
		end
		local at = place:get()
		if at == "sandbox" and sandbox_blocked() ~= nil then
			place:set("host")
		end
	end)
	ui.effect(function()
		if not open:get() then
			local back = lent
			if back then
				lent = nil
				look_at(back.device)
			end
			return
		end
		-- What a team's device offers is asked of it through the team (below), never of this computer's catalog.
		if for_team:get() then
			return
		end
		local on = device:get()
		local a = roster.agent(editing:get() or "")
		if place:get() == "cloud" then
			on = "cloud"
		elseif a then
			on = a.runDeviceId or a.homeDeviceId
		end
		if not lent then
			lent = { device = (store.catalog:peek() :: any).device }
		end
		look_at(if on ~= "" then on else nil)
	end)
	-- The team's device picked is asked what it offers when the editor opens on it, and again when another is picked.
	ui.effect(function()
		if not open:get() or not for_team:get() then
			offer_turn += 1
			models_turn += 1
			return
		end
		-- What the team said of the device picked before is said of that one only.
		team_home_refused:set("")
		ask_offer(device:get())
	end)
	-- And which models the harness picked has there, once it said it has that harness.
	ui.effect(function()
		local offer = team_offer:get()
		local harness = trimmed(team_harness:get())
		if not open:get() or not for_team:get() or offer.state ~= "ready" or harness == "" then
			return
		end
		local said = team_offered_models:peek()
		if said.device == offer.device and said.harness == harness then
			return
		end
		if runnable(harness) then
			ask_models(offer.device, harness)
		elseif listed_harness(offer, harness) then
			models_turn += 1
			team_offered_models:set({ device = offer.device, harness = harness, state = "blocked", models = {} })
		else
			models_turn += 1
			team_offered_models:set({ device = offer.device, harness = harness, state = "unlisted", models = {} })
		end
	end)
	return ds.Dialog {
		open = open,
		title = (function(): string
			if for_team:get() then
				return if editing:get() then ui.t("agents.team.edit.title_edit"):get() else ui.t("agents.team.edit.title_new"):get()
			end
			return if editing:get() then ui.t("agents.edit.title_edit"):get() else ui.t("agents.edit.title_new"):get()
		end) :: any,
		size = "md",
		confirm = {
			label = function(): string
				return if editing:get() then ui.t("common.save"):get() else ui.t("agents.edit.create"):get()
			end,
			keep_open = true,
			disabled = function(): boolean
				return cloud_issue() ~= nil or team_choice_blocked()
			end,
			busy = function(): boolean
				return busy:get()
			end,
			on_click = save,
		},
		ui.column {
			id = "agent-edit",
			w_full = true,
			gap = "$space.4",
			-- What matters most first: who it is and what it is for, then what it can start from, then how it looks; what is set seldom last, folded away.
			ds.TextField {
				value = name,
				label = ui.t("agents.edit.name"),
				placeholder = function(): string
					return ui.t("agents.edit.name_placeholder"):get()
				end,
				error = function(): string?
					return if unnamed:get() then ui.t("agents.edit.name_empty"):get() else nil
				end,
				autofocus = true,
				w_full = true,
			},
			ds.TextField {
				value = role,
				label = ui.t("agents.edit.role"),
				placeholder = function(): string
					return ui.t("agents.edit.role_placeholder"):get()
				end,
				w_full = true,
			},
			ui.show(function(): boolean
				return editing:get() == nil
			end, templates()),
			colours(),
			ds.TextArea {
				value = instructions,
				label = ui.t("agents.edit.instructions"),
				placeholder = ui.t("agents.edit.instructions_placeholder"),
				-- Counted as the engine and the edge count, out of what they take: past the last 2,000 it warns, past the end it is refused.
				count = {
					of = function(): number
						return units(instructions:get())
					end,
					soft = MAX_INSTRUCTIONS - 2000,
					max = MAX_INSTRUCTIONS,
					say = function(n: number): (string?, boolean?)
						return `{n}/{MAX_INSTRUCTIONS}`, n > MAX_INSTRUCTIONS - 2000 and n <= MAX_INSTRUCTIONS
					end,
				},
				rows = 5,
				max_rows = 12,
				w_full = true,
			},
			-- A team's agent has no folded part: where it runs, what it starts with and what it may reach are said in full.
			ui.show(function(): boolean
				return for_team:get()
			end, ui.column {
				w_full = true,
				gap = "$space.4",
				group_fields(),
				team_where(),
				team_starts_with(),
				-- What a team's agent may reach is never folded away: with nothing named it reaches nothing.
				team_reach(),
			}),
			-- Where it runs is set when it is made, and there is one chief: both stay in sight.
			ui.show(function(): boolean
				return not for_team:get()
			end, ui.column {
				w_full = true,
				gap = "$space.4",
				where(),
				ui.row {
					w_full = true,
					items = "center",
					gap = "$space.3",
					ui.column {
						grow = 1,
						min_w = 0,
						gap = "$space.1",
						ds.Text { ui.t("agents.edit.chief"), style = "body" },
						ds.Text { ui.t("agents.edit.chief_hint"), style = "caption", tone = "tertiary", wrap = true },
					},
					ds.Switch { value = chief, label = ui.t("agents.edit.chief") },
				},
			}),
			-- What is seldom looked at again stays folded away: its group, the model its chats start with, what it may do, its voice, apps and servers.
			ui.row {
				w_full = true,
				hidden = function(): boolean
					return for_team:get()
				end,
				ds.Button {
					(function(): string
						return ui.t(if more:get() then "agents.edit.less" else "agents.edit.more"):get()
					end) :: any,
					tone = "ghost",
					size = "sm",
					flush = "start",
					on_click = function()
						more:set(not more:peek())
					end,
				},
			},
			ui.show(
				function(): boolean
					return more:get() and not for_team:get()
				end,
				ui.column {
					id = "agent-edit-more",
					w_full = true,
					gap = "$space.4",
					group_fields(),
					starts_with(),
					may_do(),
					speaks(),
					ui.show(function(): boolean
						local now = integrations.now:get()
						return place:get() ~= "cloud" and now.available and #now.apps > 0
					end, apps()),
					ui.show(function(): boolean
						local now = mcp.now:get()
						return now.loaded and #now.servers > 0
					end, servers()),
					-- Who it is and how it works, as a file to keep or to hand on.
					ui.row {
						w_full = true,
						ds.Button {
							ui.t("agents.templates.save") :: any,
							tone = "ghost",
							size = "sm",
							flush = "start",
							on_click = export_template,
						},
					},
				}
			),
		},
	}
end

return M
