local ds = require("@ds")
local locale = require("@ds/locale")
local sessions = require("@account/sessions")
local projects = require("@account/projects")
local host = require("@app/screens/settings/host")

local M = {}
local opened = ui.state("project_git_open", false)
local source = ui.state("project_git_source", nil :: sessions.Project?)

local function word(key: string, args: { [string]: any }?): string
	return locale.s(`settings.projects.git.{key}`, args)
end

function M.open(p: sessions.Project)
	source:set(p)
	opened:set(true)
end

local function caption(label: () -> string): Node
	return ds.Text { label, style = "caption", tone = "secondary", wrap = true, selectable = true, literal = true }
end

local function contents(): Node
	local project = source:peek() :: sessions.Project
	local original = ui.use_state(nil :: any)
	local devices = ui.computed(function(): { sessions.Device }
		return sessions.computers(sessions.devices:get(), true)
	end)

	local function card(d: sessions.Device, _i: number, device: State<sessions.Device>): Node
		local is_source = d.id == project.device
		local status = ui.use_state(nil :: any)
		local path = ui.use_state("")
		local busy = ui.use_state(false)
		local notice = ui.use_state("")
		local problem = ui.use_state("")
		local review = ui.use_state(nil :: any)
		-- Dialog-local only. A poll carries the request ID, never the user code.
		local login = ui.use_state(nil :: any)
		local https_ready = false
		local polling = false
		local function check_login()
			local active = login:peek()
			if not active or not opened:peek() or polling then return end
			polling = true
			projects.git(d.id, "loginStatus", { flow = active.flow }):after(function(result: any)
				polling = false
				if not login:peek() or login:peek().flow ~= active.flow or result.pending then return end
				login:set(nil)
				https_ready = result.signedIn == true
				notice:set(word(if result.signedIn then "ready" else "unsigned"))
			end, function()
				polling = false
				if login:peek() and login:peek().flow == active.flow then
					login:set(nil)
					problem:set(word("expired"))
				end
			end)
		end
		ui.every(3000, function()
			local active = login:peek()
			if active and (not opened:peek() or os.time() >= active.until_time) then
				login:set(nil)
				problem:set(word("expired"))
			else
				check_login()
			end
			return true
		end)
		local function offline(): boolean
			return not device:get().here and device:get().online == false
		end
		local function checkout(): any
			if status:get() then
				return status:get()
			end
			if is_source then
				return { space = project.id, path = project.path }
			end
			local repo = if original:get() then original:get().repository else project.repository
			for _, p in sessions.projects:get() do
				if repo and p.device == d.id and p.repository == repo then
					return { space = p.id, path = p.path }
				end
			end
			return nil
		end
		local function run(action: string, args: any)
			if busy:peek() or offline() then
				return
			end
			review:set(nil)
			busy:set(true)
			notice:set("")
			problem:set("")
			projects.git(d.id, action, args):after(function(result: any)
				busy:set(false)
				if action == "login" then
					if type(result.code) == "string" and string.match(result.code, "^[A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9]%-[A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9]$")
						and type(result.flow) == "string" and result.flow ~= "" then
						login:set({ code = result.code, flow = result.flow, until_time = os.time() + 600 })
					else
						problem:set(word("expired"))
					end
				elseif action == "auth" then
					notice:set(word(if result.signedIn then "signed" else "unsigned"))
				else
					status:set(result)
					if is_source then
						original:set(result)
					end
					if action ~= "status" then
						notice:set(word("updated"))
					end
				end
			end, function(err: any)
				busy:set(false)
				local msg = if type(err) == "string" then err elseif type(err) == "table" or type(err) == "userdata" then err.message else nil
				problem:set(if type(msg) == "string" and #msg > 0 and #msg <= 220 and msg ~= "failed" then msg else word("failed"))
				if action == "status" or action == "pull" or action == "push" or action == "fetch" then
					status:set(nil)
					if is_source then
						original:set(nil)
					end
				end
			end)
		end

		local function disabled(action: string): boolean
			if busy:get() or offline() or review:get() then
				return true
			end
			if login:get() then return action ~= "auth" end
			if action == "clone" or action == "attach" then
				return not original:get() or (action == "clone" and not original:get().origin)
					or not string.find(path:get(), "%S") or (action == "attach" and path:get() == "~")
			elseif action == "fetch" or action == "pull" or action == "push" then
				local s = status:get()
				if not s or not s.tracking then
					return true
				end
				if action == "pull" then
					return s.dirty or s.ahead > 0 or s.behind == 0
				elseif action == "push" then
					return s.dirty or s.behind > 0 or s.ahead == 0
				end
			end
			return false
		end

		local function button(action: string): Node
			return ds.Button {
				word(action),
				size = "sm",
				tone = if action == "auth" or action == "login" then "ghost" else "secondary",
				disabled = function(): boolean
					return disabled(action)
				end,
				on_click = function()
					if disabled(action) then
						return
					end
					if action == "auth" and login:peek() then
						check_login()
						return
					end
					local link = action == "clone" or action == "attach"
					local s = if link then original:peek() else checkout()
					local args = if link then { space = project.id, repository = s.repository, origin = s.origin, path = path:peek() } else s or {}
					if action == "clone" and https_ready then
						-- Only a newly confirmed GitHub clone uses the HTTPS helper.
						-- Existing checkouts keep their own remote configuration.
						local slug = string.match(s.origin, "^git@github%.com:(.+)$") or string.match(s.origin, "^ssh://git@github%.com/(.+)$")
						if slug then args.origin = "https://github.com/" .. slug end
					end
					if action == "status" or action == "fetch" or action == "auth" then
						run(action, args)
					else
						review:set({ action = action, args = args, text = word(action .. "_review", {
							device = device:peek().name, path = args.path, origin = args.origin,
							branch = args.branch, head = string.sub(args.head or "", 1, 8),
						}) })
					end
				end,
			}
		end

		-- Subscribe only to the checkout ID. Updating the source summary must
		-- not dispose an in-flight status request on another computer.
		local owner = ui.computed(function(): string
			local c = checkout()
			return if c and not offline() then c.space else ""
		end)
		ui.effect(function()
			local space = owner:get()
			if space ~= "" and not busy:peek() and not review:peek() and not status:peek() then
				run("status", { space = space })
			end
		end)

		return ds.Settings.Group {
			ui.column {
				w_full = true, gap = "$space.2", p = "$space.3",
				role = "group", label = function(): string return device:get().name end,
				ui.row {
					w_full = true, gap = "$space.2", items = "center",
					ds.Text { function(): string return device:get().name end, style = "label", grow = 1, min_w = 0, literal = true },
					caption(function(): string
						return if offline() then word("offline") elseif checkout() then word("linked") else word("unlinked")
					end),
				},
				ui.show(function(): boolean return checkout() ~= nil end, function(): Node
					return ui.column {
						w_full = true, gap = "$space.2",
						caption(function(): string
							local c = checkout()
							return if c then c.path else ""
						end),
						ui.show(function(): boolean return status:get() ~= nil end, function(): Node
							return ui.column {
								w_full = true, gap = "$space.1",
								caption(function(): string
									local s = status:get()
									if not s then return "" end
									local summary = { s.branch, string.sub(s.head, 1, 8), word(if s.dirty then "dirty" else "clean") }
									if s.tracking then
										table.insert(summary, word("counts", { ahead = s.ahead, behind = s.behind }))
										if s.ahead > 0 and s.behind > 0 then table.insert(summary, word("diverged")) end
									end
									return table.concat(summary, " · ")
								end),
								caption(function(): string
									local s = status:get()
									if not s then return "" end
									if not s.origin then return word("noorigin") end
									return if s.tracking then s.origin else s.origin .. " · " .. word("upstream")
								end),
							}
						end),
						ui.row { gap = "$space.2", button("status"), button("fetch"), button("pull"), button("push") },
					}
				end),
				ui.show(function(): boolean return checkout() == nil and not offline() end, function(): Node
					return ui.column {
						w_full = true, gap = "$space.2",
						caption(function(): string return word(if original:get() then "folder" else "wait") end),
						ds.TextField {
							value = path, name = word("destination"), placeholder = word("destination"),
							size = "sm", w_full = true, disabled = function(): boolean return busy:get() or review:get() ~= nil end,
						},
						ui.row { gap = "$space.2", button("clone"), button("attach") },
					}
				end),
				ui.show(function(): boolean return not offline() end, function(): Node
					return ui.row { gap = "$space.1", button("auth"), button("login") }
				end),
				ui.show(function(): boolean return login:get() ~= nil end, function(): Node
					return ui.column {
						w_full = true, gap = "$space.2",
						caption(function(): string return word("login_started", { device = device:get().name }) end),
						ui.row {
							items = "center", gap = "$space.3",
							ds.Text { function(): string return if login:get() then login:get().code else "" end,
								style = "mono", selectable = true, literal = true },
							ds.Button { "github.com/login/device", size = "sm", on_click = function()
								host.invoke("open_url", "https://github.com/login/device")
							end },
						},
					}
				end),
				ui.show(function(): boolean return review:get() ~= nil end, function(): Node
					return ui.column {
						w_full = true, gap = "$space.2",
						ds.Text { function(): string return if review:get() then review:get().text else "" end, style = "body", wrap = true, literal = true },
						ui.row {
							gap = "$space.2",
							ds.Button { word("cancel"), size = "sm", tone = "secondary", on_click = function() review:set(nil) end },
							ds.Button { word("confirm"), size = "sm", disabled = offline, on_click = function()
								local pending = review:peek()
								if pending then run(pending.action, pending.args) end
							end },
						},
					}
				end),
				ui.show(function(): boolean return busy:get() or notice:get() ~= "" end, function(): Node
					return caption(function(): string return if busy:get() then word("working") else notice:get() end)
				end),
				ui.show(function(): boolean return problem:get() ~= "" end, function(): Node
					return ds.Text { function(): string return problem:get() end, style = "caption", tone = "danger", wrap = true, literal = true }
				end),
			},
		}
	end
	return ui.each(devices, card, { key = function(d: sessions.Device): string return d.id end, w_full = true, gap = "$space.3" })
end

function M.dialog(): Node
	return ds.Dialog {
		open = opened,
		size = "lg",
		title = function(): string
			local p = source:get()
			return word("title") .. (if p then " · " .. p.name else "")
		end,
		body = ui.t("settings.projects.git.intro"),
		cancel = ui.t("settings.projects.git.done"),
		build = contents,
	}
end

return M
