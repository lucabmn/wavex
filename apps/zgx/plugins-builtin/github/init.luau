--!strict

local wavex = require("./wavex")("github")
local Badge = require("./badge")
local CardRow = require("./card_row")
local pulls = require("./pulls")(wavex)
local watch = require("./watch")(wavex, pulls)
local care = require("./care")(wavex)
local CareUi = require("@ds/pr_care")
local function care_say(key: string, args: { [string]: any }?): string
	return wavex.s(`pr.care.{key}`, args)
end
-- The watch's record in the words of the chip.
local function chip_pr(r: any): any
	if type(r) ~= "table" or (r.state ~= "open" and r.state ~= "draft") then
		return nil
	end
	local checks = if r.ci == "passed" then "passing" elseif r.ci == "failed" then "failing" elseif r.ci == "pending" then "pending" else "none"
	local review = if r.review == "reviewRequired" then "required" elseif r.review then r.review else "none"
	return {
		number = r.number,
		title = r.title,
		url = r.url,
		state = "open",
		base_ref = r.base,
		head_ref = r.head,
		checks = checks,
		merge = r.merge,
		review = review,
		ready = r.merge == "clean" and checks ~= "failing" and checks ~= "pending" and review ~= "required" and review ~= "changesRequested",
	}
end
local function open_pr(panel: any, id: string, now: any)
	if now and now.url and panel then
		wavex.open({ session = id })
		panel.open_tab {
			kind = "github-pr",
			title = if now.title and now.title ~= "" then now.title else `#{now.number}`,
			icon = "pull-request",
			data = { url = now.url, number = now.number, session = id },
		}
	end
end
-- Keep watching pull requests even if neither view has opened.
local viewer: (({ tab: any }) -> Node)? = nil
local board: (({ page: any, panel: any? }) -> Node)? = nil
require("./notices")(wavex, watch)

wavex.place {
	at = ".session-title",
	after = function(): Node
		local id = wavex.need("session").id
		local pr = watch.pr(id)
		local panel = wavex.context("panel")
		return ui.show(function(): boolean
			return pr() ~= nil
		end, ui.row {
			gap = "$space.1",
			align = "center",
			shrink = 0,
			Badge {
				words = wavex,
				pr = pr,
				on_open = function()
					open_pr(panel, id, pr())
				end,
			},
			-- From the watch every row already has: a device runs one care watch at a time,
			-- and that one belongs to the chat on screen.
			CareUi.Chip {
				say = care_say,
				pr = function(): any
					return chip_pr(pr())
				end,
			},
		})
	end,
}

wavex.place {
	at = ".session-card-end",
	after = function(): Node
		local pr = watch.pr(wavex.need("session").id)
		return ui.show(function(): boolean
			return pr() ~= nil
		end, CardRow(pr))
	end,
}

-- The quiet line above the composer of the chat that owns a pull request; only on a device that knows pr_care.
wavex.place {
	at = "#chat-composer",
	before = function(): Node
		local id = wavex.need("session").id
		local panel = wavex.context("panel")
		local cared, again = care.watch_care(id)
		local function set(fields: { [string]: any })
			care.set_care(id, fields, again, function(why: string)
				wavex.toast(why)
			end)
		end
		return ui.show(function(): boolean
			local c = cared()
			return care.available() and type(c) == "table" and type(c.pr) == "table"
		end, CareUi.Line {
			care = cared,
			say = care_say,
			on_care = function(what: string)
				if what == "always" then
					care.call("pr_care.set_settings", { default = "always" }, function()
						set({ care = "on" })
					end, function(why: string)
						wavex.toast(why)
					end)
				else
					set({ care = what })
				end
			end,
			on_resume = function()
				set({ resume = true })
			end,
			on_reactions = function(r: { [string]: string })
				set({ reactions = r })
			end,
			on_open = function()
				local c = cared()
				open_pr(panel, id, c and c.pr)
			end,
			-- An agent reviews the pull request; its findings show on the PR page, which opens.
			on_review = function()
				local c = cared()
				local pr = c and c.pr
				if type(pr) ~= "table" or not pr.number then
					return
				end
				local repo = pr.repo
				if type(repo) ~= "string" or repo == "" then
					local owner, name = pulls.parse(pr.url or "")
					repo = if owner then `{owner}/{name}` else nil
				end
				if not repo then
					return
				end
				local s = (wavex.sessions() or {})[id]
				local project = if s and type(s.project) == "string" then s.project else nil
				care.start_review({ kind = "pr", repo = repo, number = pr.number }, project, function()
					wavex.toast(care_say("review_started"))
					open_pr(panel, id, pr)
				end, function(why: string)
					wavex.toast(why)
				end)
			end,
			ago = function(ms: number): string
				local s = math.max(0, os.time() - ms // 1000)
				if s < 60 then
					return wavex.s("time.just_now")
				elseif s < 3600 then
					return wavex.s("time.minutes", { n = s // 60 })
				elseif s < 86400 then
					return wavex.s("time.hours", { n = s // 3600 })
				end
				return wavex.s("time.days", { n = s // 86400 })
			end,
		})
	end,
}

local GitSlot = require("./git_slot")(wavex, watch)
wavex.place {
	at = "slot:git.branch",
	after = GitSlot.build,
}

require("./git_history")(wavex, pulls)

wavex.place {
	at = "slot:wavex.panel.details",
	after = function(): Node
		return require("./panel_row")(wavex, watch)()
	end,
}

wavex.tab("github-pr", function(tab: any): Node
	local Viewer = viewer or require("./viewer")(wavex, pulls, care)
	viewer = Viewer
	return Viewer { tab = tab }
end)

local new_pr: (({ tab: any }) -> Node)? = nil
wavex.tab("github-new-pr", function(tab: any): Node
	local Form = new_pr or require("./new_pr")(wavex, pulls)
	new_pr = Form
	return Form { tab = tab }
end)

wavex.page {
	id = "pulls",
	title = wavex.t("page.pulls"),
	icon = "pull-request",
	build = function(page: any): Node
		local Board = board or require("./board")(wavex, pulls)
		board = Board
		return Board { page = page, panel = wavex.context("panel") }
	end,
}
