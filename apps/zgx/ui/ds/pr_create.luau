--!strict
-- A new pull request, written in the app: title, description, the branch it
-- goes into and whether it starts as a draft. When the branch isn't on GitHub
-- yet, the form says so before anything is pushed. Words come from the
-- caller's `say`; nothing here talks to GitHub or git.

local TextField = require("@self/text_field")
local TextArea = require("@self/text_area")
local Select = require("@self/select")
local Checkbox = require("@self/checkbox")
local Button = require("@self/button")
local Banner = require("@self/banner")
local Icon = require("@self/icon")
local progress = require("@self/progress")

local M = {}

export type Say = (key: string, args: { [string]: any }?) -> string

export type Commit = { headline: string }

-- "feat/settings-sync" -> "Settings sync"; one commit gives its own headline.
function M.default_title(branch: string, commits: { Commit }?): string
	if commits and #commits == 1 and commits[1].headline ~= "" then
		return commits[1].headline
	end
	local leaf = string.match(branch, "([^/]+)$") or branch
	leaf = string.gsub(leaf, "[-_]+", " ")
	leaf = string.gsub(leaf, "^%s+", "")
	if leaf == "" then
		return branch
	end
	return string.upper(string.sub(leaf, 1, 1)) .. string.sub(leaf, 2)
end

-- The description from the commits, oldest first, one line each.
function M.body_from_commits(commits: { Commit }): string
	local lines: { string } = {}
	for _, c in commits do
		if c.headline ~= "" then
			table.insert(lines, `- {c.headline}`)
		end
	end
	return table.concat(lines, "\n")
end

export type Push = { commits: number?, remote: string }

export type Props = {
	id: string?,
	say: Say,
	repo: string,
	head: string,
	title: State<string>,
	body: State<string>,
	base: State<string>,
	draft: State<boolean>,
	-- The branches it can go into; nil while they load.
	bases: () -> { string }?,
	-- Where the description came from: "template", "commits" or nil.
	body_from: () -> string?,
	-- What must be pushed first; nil when GitHub already has it all.
	push: () -> Push?,
	-- Why it can't be created yet (on the default branch, pushed from elsewhere).
	blocked: () -> string?,
	-- When nothing here can help (on the default branch): the fields step aside.
	closed: (() -> boolean)?,
	-- "pushing" | "creating" | nil
	step: () -> string?,
	failed: () -> string?,
	on_create: () -> (),
	on_browser: (() -> ())?,
}

local function chip(text: string, icon: Icon.Name?): Node
	return ui.row {
		shrink = 0,
		gap = "$space.1",
		items = "center",
		px = "$space.1",
		rounded = "$radius.sm",
		bg = "$wavex.settings.tint",
		if icon then Icon { name = icon, size = 12, color = "$text.secondary" } else nil,
		ui.text { text, literal = true, font = "$font.mono", text_size = "$font.size.xs", color = "$text.primary" },
	}
end

M.Form = ui.component(function(props: Props): Node
	local say = props.say
	local function busy(): boolean
		return props.step() ~= nil
	end
	local function can(): boolean
		return props.blocked() == nil and not busy() and string.match(props.title:get(), "%S") ~= nil and props.base:get() ~= ""
	end
	local function create()
		if can() then
			props.on_create()
		end
	end
	local head = ui.column {
		w_full = true,
		gap = "$space.2",
		ui.text { say("title"), text_size = "$font.size.xl", weight = "$font.weight.semibold", color = "$text.primary" },
		ui.row {
			w_full = true,
			gap = "$space.2",
			items = "center",
			wrap = true,
			chip(props.head, "git-branch"),
			ui.text { say("into"), text_size = "$font.size.sm", color = "$text.secondary" },
			ui.presence(function(): string
				return props.base:get()
			end, function(base: string): Node
				return if base ~= "" then chip(base, "git-branch") else ui.div {}
			end, { shrink = 0 }),
			ui.text { say("in_repo", { repo = props.repo }), literal = true, text_size = "$font.size.sm", color = "$text.secondary" },
		},
	}
	local notice = ui.presence(function(): string
		local why = props.blocked()
		if why then
			return "blocked:" .. why
		end
		local p = props.push()
		return if p then `push:{p.commits or 0}:{p.remote}` else ""
	end, function(key: string): Node
		if key == "" then
			return ui.div {}
		end
		local why = props.blocked()
		if why then
			return Banner.Callout {
				tone = "warning",
				title = why,
				edge = false,
			}
		end
		local p = props.push() :: Push
		return Banner.Callout {
			tone = "info",
			title = say("push_title", { branch = props.head }),
			body = say("push_body", { n = p.commits or 0, remote = p.remote, branch = props.head }),
			edge = false,
		}
	end, { w_full = true })
	local fields = ui.column {
		w_full = true,
		gap = "$space.4",
		TextField {
			value = props.title,
			label = say("title_label"),
			placeholder = say("title_placeholder"),
			size = "md",
			w_full = true,
			disabled = busy,
			autofocus = true,
			on_commit = function()
				create()
			end,
		},
		ui.column {
			w_full = true,
			gap = "$space.1",
			TextArea {
				value = props.body,
				name = say("body_label"),
				label = say("body_label"),
				placeholder = say("body_placeholder"),
				rows = 8,
				max_rows = 20,
				w_full = true,
				on_submit = function()
					create()
				end,
			},
			ui.show(function(): boolean
				return props.body_from() ~= nil
			end, ui.text {
				function(): string
					local from = props.body_from()
					return if from then say(`body_from.{from}`) else ""
				end,
				text_size = "$font.size.sm",
				color = "$text.secondary",
			}),
		},
		ui.presence(function(): string
			return if props.bases() then "ready" else "loading"
		end, function(key: string): Node
			if key == "loading" then
				return ui.row {
					w_full = true,
					gap = "$space.2",
					items = "center",
					h = 32,
					ui.text { say("bases_loading"), text_size = "$font.size.sm", color = "$text.secondary" },
				}
			end
			return Select {
				value = props.base,
				label = say("base_label"),
				size = "md",
				w = ui.raw(280, "a branch name like release/2026-12 with its chevron") :: any,
				disabled = busy,
				options = function(): { any }
					local out = {}
					for _, b in props.bases() or {} do
						if b ~= props.head then
							table.insert(out, { value = b, label = b })
						end
					end
					return out
				end,
			}
		end, { w_full = true }),
		Checkbox {
			value = props.draft,
			label = say("draft"),
			description = say("draft_body"),
			disabled = false,
		},
	}
	local failed = ui.show(function(): boolean
		return props.failed() ~= nil
	end, ui.text {
		function(): string
			return props.failed() or ""
		end,
		wrap = true,
		literal = true,
		text_size = "$font.size.sm",
		color = "$wavex.tone.danger.ink",
		role = "alert",
	})
	local foot = ui.row {
		w_full = true,
		gap = "$space.2",
		items = "center",
		if props.on_browser
			then Button {
				say("browser"),
				tone = "ghost",
				size = "md",
				flush = "start",
				on_click = props.on_browser,
			}
			else nil,
		ui.div { grow = 1 },
		ui.show(busy, progress.ProgressRing { size = 14, tone = "neutral", label = function(): string
			local step = props.step()
			return if step then say(`step.{step}`) else ""
		end }),
		Button {
			function(): string
				local step = props.step()
				if step then
					return say(`step.{step}`)
				end
				local draft = props.draft:get()
				if props.push() then
					return say(if draft then "push_create_draft" else "push_create")
				end
				return say(if draft then "create_draft" else "create")
			end,
			size = "md",
			disabled = function(): boolean
				return not can()
			end,
			on_click = create,
		},
	}
	return ui.column {
		id = props.id or "pr-create",
		class = "pr-create",
		role = "group",
		label = say("title"),
		w_full = true,
		max_w = ui.raw(720, "a description's comfortable line length") :: any,
		gap = "$space.6",
		head,
		ui.show(function(): boolean
			return props.blocked() ~= nil or props.push() ~= nil
		end, notice),
		ui.show(function(): boolean
			return not (props.closed and props.closed())
		end, ui.column { w_full = true, gap = "$space.6", fields, failed }),
		foot,
	}
end)

return M
