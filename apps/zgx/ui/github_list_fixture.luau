-- The pull request list's building block (ds/pr_list) with made-up data: the
-- filters, a stack of three, a draft in trouble, a merged and a closed one.
-- `github_list_fixture.case` picks the data (mixed, empty, filtered),
-- `.query` searches, `.width` narrows the pane, `.light` turns the theme light.
local ds = require("@ds")
ds.setup()
local PrList = require("@ds/pr_list")
local git = require("@ds/git")
local Text = require("@ds/text")
local SearchField = require("@ds/search_field")
local control = require("@ds/control")
local locale = require("@ds/locale")

local case = ui.state("github_list_fixture.case", "mixed")
local width = ui.state("github_list_fixture.width", 0)
local light = ui.state("github_list_fixture.light", false)
local heard = ui.state("github_list_fixture.heard", {} :: { string })

local function hear(what: string)
	local list = table.clone(heard:peek())
	table.insert(list, what)
	heard:set(list)
end

local WORDS: { [string]: string } = {
	["filter"] = "Filter",
	["filters.authored"] = "Authored",
	["filters.reviewing"] = "Reviewing",
	["filters.all"] = "All",
	["search"] = "Search pull requests",
	["status.draft"] = "Draft",
	["status.changes"] = "Changes requested",
	["status.conflicts"] = "Merge conflicts",
	["status.approved"] = "Approved",
	["status.ci_failing"] = "CI failing",
	["status.ci_pending"] = "CI pending",
	["status.ci_passed"] = "CI passed",
	["empty.all_title"] = "No open pull requests",
	["empty.all_body"] = "This repository has no open pull requests. New ones will appear here.",
	["empty.nomatch_title"] = "Nothing matches “{q}”",
	["empty.nomatch_body"] = "Try another word, or another filter.",
	["empty.filtered_title"] = "Nothing with these filters",
	["empty.filtered_body"] = "Try another state, or Any checks and Any review.",
	["count"] = "{shown} of {total}",
	["state.label"] = "State",
	["state.open"] = "Open",
	["state.merged"] = "Merged",
	["state.closed"] = "Closed",
	["state.all"] = "Any state",
	["checks.label"] = "Checks",
	["checks.any"] = "Any checks",
	["checks.failing"] = "Checks failing",
	["checks.running"] = "Checks running",
	["checks.passing"] = "Checks passing",
	["review.label"] = "Review",
	["review.any"] = "Any review",
	["review.required"] = "Needs review",
	["review.approved"] = "Approved",
	["review.changes"] = "Changes requested",
	["stack"] = "Stacked: {at} of {of}",
	["stack_on"] = "Stacked: {at} of {of}, on #{on}",
}
local function say(key: string, args: { [string]: any }?): string
	return (locale :: any).format(WORDS[key] or key, args)
end

local function pr(n: number, title: string, who: string, more: { [string]: any }): PrList.Item
	local it: any = { number = n, title = title, url = `https://github.com/example/atlas/pull/{n}`, state = "open", repository = "example/atlas", author = { login = who } }
	for k, v in more do
		it[k] = v
	end
	return it
end

local MIXED: { PrList.Item } = {
	pr(45, "Show sync conflicts in Settings", "jun", { isDraft = true, reviewDecision = "changesRequested", mergeability = "conflicting", ci = { state = "failed" }, additions = 120, deletions = 18, head = "feat/conflict-ui", base = "main" }),
	pr(43, "Settings page for sync", "mira", { ci = { state = "pending" }, additions = 64, deletions = 4, head = "feat/sync-ui", base = "feat/sync-engine" }),
	pr(42, "Merge edits field by field", "mira", { reviewDecision = "approved", ci = { state = "passed" }, additions = 149, deletions = 13, head = "feat/sync-engine", base = "feat/sync-store" }),
	pr(41, "A store for synced settings", "mira", { reviewDecision = "approved", ci = { state = "passed" }, additions = 88, deletions = 2, head = "feat/sync-store", base = "main" }),
	pr(40, "Faster cold start on Windows", "kai", { reviewDecision = "approved", ci = { state = "passed" }, additions = 31, deletions = 57, head = "perf/cold-start", base = "main" }),
	pr(39, "Fix the login loop after a token expires", "noor", { state = "merged", ci = { state = "passed" }, additions = 12, deletions = 9 }),
	pr(37, "Try a second theme engine", "kai", { state = "closed", additions = 410, deletions = 0 }),
}

local CASES: { [string]: { items: { PrList.Item }, query: string?, state: string? } } = {
	mixed = { items = MIXED },
	search = { items = MIXED, query = "sync" },
	nomatch = { items = MIXED, query = "billing" },
	empty = { items = {} },
	filtered = { items = {}, state = "merged" },
}

local Board = ui.component(function(): Node
	local c = CASES[case:peek()] or CASES.mixed
	local whose = ui.use_state("all")
	local state = ui.use_state((c.state or "open") :: string?)
	local checks = ui.use_state("any" :: string?)
	local review = ui.use_state("any" :: string?)
	local query = ui.use_state(c.query or "")
	local open = ui.use_state(nil :: string?)
	return ui.column {
		w_full = true,
		gap = "$space.5",
		Text { "Pull requests", style = "title", heading = 1 },
		PrList.Filters {
			say = say,
			whose = whose,
			state = state,
			checks = checks,
			review = review,
			on_whose = function(v: string)
				hear(`whose:{v}`)
				whose:set(v)
			end,
			on_narrow = function(which: string, v: string)
				hear(`{which}:{v}`)
				;(({ state = state, checks = checks, review = review }) :: any)[which]:set(v)
			end,
		},
		ui.column {
			id = "github-board-list",
			w_full = true,
			gap = "$space.3",
			git.card(
				ui.div {
					w_full = true,
					shrink = 0,
					p = "$space.1",
					theme = { radius = { md = control.nest(git.RADIUS, git.EDGE, "$space.1") } },
					SearchField { value = query, placeholder = say("search"), name = say("search"), size = "sm", quiet = true, w_full = true },
				},
				{
					ui.presence(function(): string
						return query:get()
					end, function(q: string): Node
						return PrList.Rows {
							items = c.items,
							query = q,
							say = say,
							empty = if c.state then { say("empty.filtered_title"), say("empty.filtered_body") } else { say("empty.all_title"), say("empty.all_body") },
							chosen = function(item: PrList.Item): boolean
								return open:get() == item.url
							end,
							on_open = function(item: PrList.Item)
								hear(`open:{item.number}`)
								open:set(item.url)
							end,
						}
					end, { w_full = true }),
				}
			),
			Text { say("count", { shown = #c.items, total = #c.items }), style = "caption", tone = "tertiary" },
		},
	}
end)

-- The stack's places as the list works them out, for the test: "41:1/3,42:2/3 on 41,…".
local answered = ui.state("github_list_fixture.answers", nil :: any)
local function places(): string
	local found = PrList.stacks(MIXED)
	local out: { string } = {}
	for _, it in MIXED do
		local p = found[it.url]
		if p then
			table.insert(out, `{it.number}:{p.at}/{p.of}{if p.on then ` on {p.on}` else ""}`)
		end
	end
	table.sort(out)
	return table.concat(out, ",")
end

return ui.presence(function(): string
	return `{case:get()}|{width:get()}|{light:get()}`
end, function(): Node
	answered:set({ stacks = places(), status = PrList.status(MIXED[1], say) })
	local w = width:peek()
	return ui.column {
		id = "root",
		w_full = true,
		h_full = true,
		items = "center",
		theme = if light:peek() then "wavex-light" else "wavex-dark",
		bg = "$wavex.window",
		ui.scroll {
			w = if w > 0 then ui.raw(w, "a side pane's width") else nil,
			w_full = w == 0,
			h_full = true,
			fade = { 16, 16 },
			fade_overflow = true,
			ui.column {
				id = "pane",
				w_full = true,
				px = if w > 0 and w < 640 then "$space.4" else "$space.6",
				py = "$space.6",
				Board {},
			},
		},
	}
end, { w_full = true, h_full = true })
