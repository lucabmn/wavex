--!strict
-- A new pull request in a chat's panel. The tab's data is the branch as Git
-- saw it when the person asked: { session, repo, head, remote, cwd, base,
-- upstream, ahead, base_ahead }. Nothing is pushed or created until the
-- person presses the button, and the form says beforehand what a push does.

local PrCreate = require("@ds/pr_create")

return function(wavex: any, pulls: any)
	local function say(key: string, args: { [string]: any }?): string
		return wavex.s(`pr.create.{key}`, args)
	end

	-- Whether the chat's folder is on this device, where the plugin's git runs.
	local function here(session: string?): boolean
		local s = if type(session) == "string" then wavex.sessions()[session] else nil
		local project = s and s.project and wavex.projects()[s.project]
		return type(project) == "table" and project.here == true
	end

	return ui.component(function(props: { tab: any }): Node
		local data = props.tab.data or {}
		local repo: string = data.repo or ""
		local head: string = data.head or ""
		local remote: string = data.remote or "origin"
		local key = `github.new_pr.{data.session or ""}.{repo}.{head}`
		local title = ui.state(`{key}.title`, "")
		local body = ui.state(`{key}.body`, "")
		local base = ui.state(`{key}.base`, "")
		local draft = ui.state(`{key}.draft`, false)
		local info = ui.use_state(nil :: any)
		local info_failed = ui.use_state(nil :: string?)
		local body_from = ui.use_state(nil :: string?)
		local pushed = ui.use_state(data.upstream == true and (data.ahead or 0) == 0)
		local step = ui.use_state(nil :: string?)
		local failed = ui.use_state(nil :: string?)
		local local_folder = here(data.session)

		local function base_of(name: string?): string
			return (name and string.match(name, "^[^/]+/(.+)$")) or name or ""
		end

		local function fill_from_commits(list: { any })
			-- Only empty fields are filled: anything there is the person's own.
			if title:peek() == "" then
				title:set(PrCreate.default_title(head, list))
			end
			if body:peek() == "" and body_from:peek() ~= "template" and #list > 0 then
				body:set(PrCreate.body_from_commits(list))
				body_from:set("commits")
			end
		end

		local function load_commits(into: string)
			if into == "" or into == head then
				return
			end
			if data.upstream == true then
				pulls.branch_commits(repo, into, head):after(fill_from_commits, function() end)
			elseif local_folder and type(data.cwd) == "string" then
				wavex.run("git", { "log", "--reverse", "--format=%s", `{remote}/{into}..HEAD` }, { cwd = data.cwd, timeout = 30 }):after(function(r: any)
					local list = {}
					if type(r) == "table" and r.status == 0 then
						for line in string.gmatch(r.stdout or "", "[^\n]+") do
							table.insert(list, { headline = line })
						end
					end
					fill_from_commits(list)
				end, function() end)
			end
			if title:peek() == "" then
				title:set(PrCreate.default_title(head, nil))
			end
		end

		pulls.new_pr_info(repo):after(function(value: any)
			info:set(value)
			if base:peek() == "" then
				local wanted = base_of(data.base)
				local known = false
				for _, b in value.branches do
					known = known or b == wanted
				end
				base:set(if known and wanted ~= head then wanted else (value.default or ""))
			end
			if value.template and body:peek() == "" then
				body:set(value.template)
				body_from:set("template")
			end
			load_commits(base:peek())
		end, function(why: string)
			info_failed:set(why)
		end)

		local function blocked(): string?
			local i = info:get()
			if info_failed:get() then
				return info_failed:get()
			end
			if head == "" or repo == "" then
				return say("no_branch")
			end
			if i and i.default and head == i.default then
				return say("on_default", { branch = head })
			end
			if not pushed:get() and not local_folder then
				return say("push_elsewhere", { branch = head })
			end
			return nil
		end

		local function open_created(out: any)
			local url = type(out) == "table" and out.html_url or nil
			local number = type(out) == "table" and out.number or nil
			local panel = wavex.context("panel")
			if url and number and panel then
				panel.open_tab {
					kind = "github-pr",
					title = title:peek(),
					icon = "pull-request",
					data = { url = url, number = number, session = data.session },
				}
			elseif url then
				wavex.open_url(url)
			end
			title:set("")
			body:set("")
		end

		local function create()
			failed:set(nil)
			local function post()
				step:set("creating")
				pulls.create_pr(repo, {
					title = title:peek(),
					body = body:peek(),
					head = head,
					base = base:peek(),
					draft = draft:peek(),
				}):after(function(out: any)
					step:set(nil)
					open_created(out)
				end, function(why: string)
					step:set(nil)
					failed:set(why)
				end)
			end
			if pushed:peek() then
				post()
				return
			end
			step:set("pushing")
			wavex.run("git", { "push", "-u", remote, "HEAD" }, { cwd = data.cwd, timeout = 240 }):after(function(r: any)
				if type(r) == "table" and r.status == 0 then
					pushed:set(true)
					post()
				else
					step:set(nil)
					local said = if type(r) == "table" then (if r.stderr and r.stderr ~= "" then r.stderr else r.stdout) else nil
					failed:set(say("push_failed", { why = string.gsub(tostring(said or ""), "%s+$", "") }))
				end
			end, function(why: any)
				step:set(nil)
				failed:set(say("push_failed", { why = wavex.reason(why) }))
			end)
		end

		local compare = if repo ~= "" and head ~= "" then `https://github.com/{repo}/compare/{head}?expand=1` else nil
		return ui.scroll {
			id = "github-new-pr",
			w_full = true,
			h_full = true,
			fade = { 16, 16 },
			fade_overflow = true,
			ui.column {
				w_full = true,
				px = "$space.6",
				py = "$space.6",
				PrCreate.Form {
					say = say,
					repo = repo,
					head = head,
					title = title,
					body = body,
					base = base,
					draft = draft,
					bases = function(): { string }?
						local i = info:get()
						return if i then i.branches else nil
					end,
					body_from = function(): string?
						return body_from:get()
					end,
					push = function(): any
						if pushed:get() then
							return nil
						end
						return { commits = if data.upstream == true then data.ahead else data.base_ahead, remote = remote }
					end,
					blocked = blocked,
				closed = function(): boolean
					local i = info:get()
					return head == "" or repo == "" or (i ~= nil and i.default == head)
				end,
					step = function(): string?
						return step:get()
					end,
					failed = function(): string?
						return failed:get()
					end,
					on_create = create,
					on_browser = if compare
						then function()
							wavex.open_url(compare)
						end
						else nil,
				},
			},
		}
	end)
end
