--!strict
-- A list of pull requests: one row each with its title, size, author, where it
-- stands and its number; pull requests built on one another marked with their
-- place in the stack; and the filters above it (whose, state, checks, review).
-- Words come from the caller's `say` (keys under the board's words); nothing
-- here talks to GitHub.

local git = require("@self/git")
local Badge = require("@self/badge")
local ListRow = require("@self/list_row").ListRow
local Text = require("@self/text")
local Tabs = require("@self/tabs")
local Select = require("@self/select")
local FadeText = require("@self/fade_text")
local EmptyState = require("@self/empty_state")
local people = require("@self/people")
local Tooltip = require("@self/tooltip")

local M = {}

export type Say = (key: string, args: { [string]: any }?) -> string

export type Item = {
	number: number,
	title: string,
	url: string,
	state: string?, -- "open" | "merged" | "closed"
	head: string?,
	base: string?,
	repository: string?,
	author: { login: string?, avatarUrl: string? }?,
	isDraft: boolean?,
	reviewDecision: string?,
	mergeability: string?,
	ci: { state: string? }?,
	additions: number?,
	deletions: number?,
}

local CI: { [string]: string } = { failed = "ci_failing", pending = "ci_pending", passed = "ci_passed" }

-- Where it stands in words, worst first: "Draft · Changes requested · CI failing".
function M.status(item: Item, say: Say): string
	local out = {}
	if item.isDraft then
		table.insert(out, say("status.draft"))
	end
	if item.reviewDecision == "changesRequested" then
		table.insert(out, say("status.changes"))
	end
	if item.mergeability == "conflicting" then
		table.insert(out, say("status.conflicts"))
	end
	if item.reviewDecision == "approved" then
		table.insert(out, say("status.approved"))
	end
	local ci = CI[(item.ci and item.ci.state) or ""]
	if ci then
		table.insert(out, say(`status.{ci}`))
	end
	return table.concat(out, " · ")
end

-- The one word a row shows: the worst that differs from a ready pull request
-- (a passing CI says nothing). The rest stays in its tooltip and name.
function M.headline(item: Item, say: Say): string
	local ci = (item.ci and item.ci.state) or ""
	if item.mergeability == "conflicting" then
		return say("status.conflicts")
	elseif ci == "failed" then
		return say("status.ci_failing")
	elseif item.reviewDecision == "changesRequested" then
		return say("status.changes")
	elseif item.isDraft then
		return say("status.draft")
	elseif ci == "pending" then
		return say("status.ci_pending")
	elseif item.reviewDecision == "approved" then
		return say("status.approved")
	end
	return ""
end

-- Every word of the query somewhere in the title, repository, number, status or author.
function M.matches(item: Item, query: string, say: Say): boolean
	local text = string.lower(`{item.title} {item.repository or ""} #{item.number} {M.status(item, say)} {(item.author and item.author.login) or ""}`)
	for word in string.gmatch(string.lower(query), "%S+") do
		if not string.find(text, word, 1, true) then
			return false
		end
	end
	return true
end

-- Pull requests built on one another: one whose base is another's branch sits above it.
-- Each one in a stack of two or more gets its place: 2 of 3, on #41.
export type Place = { at: number, of: number, on: number? }
function M.stacks(list: { Item }): { [string]: Place }
	local by_head: { [string]: Item } = {}
	for _, it in list do
		if it.head and it.state ~= "merged" and it.state ~= "closed" then
			by_head[it.head] = it
		end
	end
	local function below(it: Item): Item?
		local parent = if it.base then by_head[it.base] else nil
		return if parent and parent ~= it then parent else nil
	end
	local function walk(it: Item): (number, Item)
		local depth, at, seen = 1, it, { [it.url] = true }
		while true do
			local parent = below(at)
			if not parent or seen[parent.url] then
				return depth, at
			end
			seen[parent.url] = true
			depth += 1
			at = parent
		end
	end
	local tallest: { [string]: number } = {}
	local placed: { [string]: { depth: number, root: string, item: Item } } = {}
	for _, it in by_head do
		local depth, root = walk(it)
		placed[it.url] = { depth = depth, root = root.url, item = it }
		tallest[root.url] = math.max(tallest[root.url] or 0, depth)
	end
	local out: { [string]: Place } = {}
	for url, p in placed do
		local of = tallest[p.root] or 1
		if of >= 2 then
			local parent = below(p.item)
			out[url] = { at = p.depth, of = of, on = parent and parent.number }
		end
	end
	return out
end

local function stack_chip(place: Place?, say: Say): Node?
	if not place then
		return nil
	end
	return Badge.Badge {
		`{place.at}/{place.of}`,
		class = "github-board-stack",
		icon = "git-branch",
		size = "sm",
		tabular = true,
		label = if place.on then say("stack_on", { at = place.at, of = place.of, on = place.on }) else say("stack", { at = place.at, of = place.of }),
	}
end

local BADGE_STATES: { [string]: boolean } = { merged = true, closed = true }

export type RowProps = {
	item: Item,
	place: Place?,
	say: Say,
	chosen: () -> boolean,
	on_click: () -> (),
	-- The author's picture for a login and the address GitHub gave; nil draws initials.
	face: ((login: string, avatar: string?) -> string?)?,
}

function M.Row(props: RowProps): Node
	local item = props.item
	local login = item.author and item.author.login
	local s = M.status(item, props.say)
	local head = M.headline(item, props.say)
	local src = if login and props.face then props.face(login, item.author and item.author.avatarUrl) else nil
	local who: people.Who = {
		id = login or "someone",
		name = login or "someone",
		src = if src
			then function(): string?
				return src
			end
			else nil,
	}
	return ListRow {
		class = "github-board-row",
		label = `#{item.number} {item.title}`,
		selected = props.chosen,
		on_click = props.on_click,
		ui.column {
			w_full = true,
			px = "$space.4",
			py = "$space.3",
			gap = "$space.1",
			ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				FadeText { item.title, grow = 1, min_w = 0, text_size = "$font.size.md", weight = "$font.weight.medium", color = "$text.primary" },
				Badge.DiffStat { added = item.additions or 0, removed = item.deletions or 0 },
			},
			ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				ui.row {
					grow = 1,
					min_w = 0,
					gap = "$space.1",
					items = "center",
					ui.show(login ~= nil, people.face(who, 16)),
					Text {
						if head ~= "" then `{login or ""} · {head}` else (login or ""),
						style = "caption",
						tone = "tertiary",
						truncate = true,
						grow = 1,
						min_w = 0,
						tooltip = if s ~= "" and s ~= head then Tooltip { s } else nil,
					},
				},
				stack_chip(props.place, props.say),
				Badge.PullRequest { state = (if BADGE_STATES[item.state or ""] then item.state elseif item.isDraft then "draft" else "open") :: any, number = item.number },
			},
		},
	}
end

export type RowsProps = {
	items: { Item },
	query: string,
	say: Say,
	chosen: (item: Item) -> boolean,
	on_open: (item: Item) -> (),
	face: ((login: string, avatar: string?) -> string?)?,
	-- Title and body when nothing shows (the query is said apart by the list).
	empty: { string },
}

-- The rows with a rule between them, or what to do when none show.
function M.Rows(props: RowsProps): Node
	local list: { Node } = {}
	local places = M.stacks(props.items)
	for _, item in props.items do
		if M.matches(item, props.query, props.say) then
			if #list > 0 then
				table.insert(list, git.rule())
			end
			table.insert(list, M.Row {
				item = item,
				place = places[item.url],
				say = props.say,
				face = props.face,
				chosen = function(): boolean
					return props.chosen(item)
				end,
				on_click = function()
					props.on_open(item)
				end,
			})
		end
	end
	if #list == 0 then
		local q = props.query
		local said = if q ~= "" then { props.say("empty.nomatch_title", { q = q }), props.say("empty.nomatch_body") } else props.empty
		return ui.column {
			w_full = true,
			py = "$space.6",
			px = "$space.4",
			EmptyState { icon = if q ~= "" then "search" else "pull-request", title = said[1], body = said[2] },
		}
	end
	return ui.column { w_full = true, table.unpack(list) }
end

M.WHOSE = { "authored", "reviewing", "all" }
M.NARROW = {
	state = { "open", "merged", "closed", "all" },
	checks = { "any", "failing", "running", "passing" },
	review = { "any", "required", "approved", "changes" },
} :: { [string]: { string } }

export type FiltersProps = {
	say: Say,
	whose: State<string>,
	state: State<string?>,
	checks: State<string?>,
	review: State<string?>,
	on_whose: (value: string) -> (),
	on_narrow: (which: string, value: string) -> (),
}

-- Whose pull requests as tabs, and below them state, checks and review as small menus.
function M.Filters(props: FiltersProps): Node
	local say = props.say
	local options = {}
	for _, f in M.WHOSE do
		table.insert(options, { value = f, label = say(`filters.{f}`) })
	end
	local function narrow(which: string, value: any): Node
		local options = {}
		for _, k in M.NARROW[which] do
			table.insert(options, { value = k, label = say(`{which}.{k}`) })
		end
		-- Small selects, 28 high, sharing the row evenly: side by side in a narrow pane too.
		return ui.div {
			w = 0,
			grow = 1,
			min_w = 0,
			max_w = ui.raw(176, "the longest choice, Changes requested, with its chevron"),
			Select {
				value = value,
				options = options,
				name = say(`{which}.label`),
				size = "sm",
				w_full = true,
				on_change = function(v: any)
					props.on_narrow(which, v)
				end,
			},
		}
	end
	return ui.column {
		id = "github-board-filters",
		w_full = true,
		gap = "$space.2",
		Tabs {
			value = props.whose,
			options = options,
			label = say("filter"),
			on_change = function(f: any)
				props.on_whose(f)
			end,
		},
		ui.row {
			id = "github-board-narrow",
			w_full = true,
			gap = "$space.2",
			items = "center",
			narrow("state", props.state),
			narrow("checks", props.checks),
			narrow("review", props.review),
		},
	}
end

return M
