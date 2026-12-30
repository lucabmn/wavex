-- The pull request page's own building blocks (ds/pr_*), each in its states,
-- with made-up data. `github_pr_fixture.show` picks the block, `.case` its
-- state; `.width` narrows the pane, `.light` turns the theme light.
local ds = require("@ds")
ds.setup()
local Merge = require("@ds/pr_merge")
local Checks = require("@ds/pr_checks")
local Review = require("@ds/pr_review")
local Findings = require("@ds/pr_findings")
local Care = require("@ds/pr_care")
local Guide = require("@ds/pr_guide")
local Create = require("@ds/pr_create")
local git = require("@ds/git")

local show = ui.state("github_pr_fixture.show", "merge")
local case = ui.state("github_pr_fixture.case", "ready")
local width = ui.state("github_pr_fixture.width", 0)
local light = ui.state("github_pr_fixture.light", false)
local heard = ui.state("github_pr_fixture.heard", {} :: { string })

local function hear(what: string)
	local list = table.clone(heard:peek())
	table.insert(list, what)
	heard:set(list)
end

local WORDS: { [string]: string } = {
	["merge.conflicts"] = "Conflicts with {base}",
	["merge.draft"] = "Still a draft",
	["merge.unknown"] = "Checking whether it can merge",
	["merge.changes"] = "Changes requested",
	["merge.review_required"] = "Review required",
	["merge.reviews_required"] = "{n, plural, one {# review} other {# reviews}} required",
	["merge.failing"] = "Checks failing",
	["merge.waiting"] = "Waiting on checks",
	["merge.behind"] = "Behind {base}",
	["merge.rules"] = "Blocked by the branch's rules",
	["merge.blocked_label"] = "Can't merge yet: {why}",
	["merge.merge"] = "Merge",
	["merge.merging"] = "Merging…",
	["merge.updating"] = "Updating the branch…",
	["merge.auto_waiting"] = "Auto-merge on · {why}",
	["merge.more"] = "Merge options",
	["merge.update"] = "Update branch",
	["merge.update_body"] = "Bring in what's new on the base branch.",
	["merge.auto_on"] = "Enable auto-merge",
	["merge.auto_on_body"] = "{method} as soon as GitHub allows it.",
	["merge.auto_off"] = "Disable auto-merge",
	["merge.auto_off_body"] = "Wait for someone to merge it by hand.",
	["merge.force"] = "Merge without waiting",
	["merge.force_body"] = "Skips the base branch's rules. Only for people allowed to.",
	["merge.force_title"] = "Merge without waiting?",
	["merge.force_ask"] = "GitHub still says: {why}. You're allowed to skip the base branch's rules, so it merges anyway.",
	["merge.force_yes"] = "Merge anyway",
	["merge.cancel"] = "Cancel",
	["merge.working"] = "Working",
	["checks.loading"] = "Loading the log…",
	["checks.log_failed"] = "Couldn't load the log: {why}",
	["checks.where_failed"] = "Where it failed",
	["checks.log_end"] = "End of the log",
	["checks.log_end_only"] = "End of the log",
	["checks.log_empty"] = "The log is empty.",
	["checks.on_github"] = "Open on GitHub",
	["checks.on_github_failed"] = "Open on GitHub",
	["checks.show_log"] = "Show {name}'s log",
	["checks.hide_log"] = "Hide {name}'s log",
	["checks.rerun"] = "Re-run failed",
	["checks.rerunning"] = "Starting…",
	["review.title"] = "Your review",
	["review.waiting"] = "{n, plural, one {# comment waits} other {# comments wait}} to be sent with it.",
	["review.finish"] = "Finish review",
	["review.summary"] = "Summary",
	["review.summary_placeholder"] = "Sum up your review (optional)",
	["review.verdict"] = "Send it as",
	["review.as_comment"] = "Comment",
	["review.as_comment_body"] = "Feedback without a verdict.",
	["review.as_approve"] = "Approve",
	["review.as_approve_body"] = "It can be merged as it is.",
	["review.as_changes"] = "Request changes",
	["review.as_changes_body"] = "It needs changes first. Say which in the summary.",
	["review.discard"] = "Discard",
	["review.discard_ask"] = "Throw away this review and its comments?",
	["review.keep"] = "Keep",
	["review.later"] = "Later",
	["review.submit"] = "Submit review",
	["review.submitting"] = "Submitting…",
	["guide.source"] = "Worked out from the folders and commit messages. An agent didn't write this.",
	["guide.chapters"] = "{n, plural, one {# chapter} other {# chapters}}",
	["guide.chapter_n"] = "{n}/{total}",
	["guide.files_said"] = "{n, plural, one {One file} other {# files}}, {add} lines added and {del} removed.",
	["guide.commit_said"] = "Matches the commit “{headline}”.",
	["guide.where_said"] = "All in {dir}.",
	["guide.root_title"] = "Top level",
	["guide.docs_title"] = "Documentation",
	["guide.docs_said"] = "Read these for what the change means for its users.",
	["guide.tests_title"] = "Tests",
	["guide.tests_said"] = "Folded: open them to see how the change is checked.",
	["guide.generated_title"] = "Generated files",
	["guide.generated_said"] = "Folded: lockfiles and other files tools write.",
	["guide.fold"] = "Fold {title}",
	["guide.unfold"] = "Open {title}",
	["guide.running"] = "An agent is writing a guide, started {when}. What's below stays until it's done.",
	["guide.running_label"] = "Writing a guide",
	["guide.failed"] = "The guide couldn't be written: {why}",
	["guide.stale"] = "Written for an earlier version of this pull request.",
	["guide.write"] = "Write a guide",
	["guide.write_again"] = "Write again",
	["guide.try_again"] = "Try again",
	["guide.starting"] = "Starting…",
	["guide.stop"] = "Stop",
	["guide.choose_agent"] = "Choose the agent that writes it",
	["guide.other_title"] = "Other files",
	["guide.risk.medium"] = "Medium risk",
	["guide.risk.high"] = "High risk",
	["guide.line"] = "Line {n}",
	["guide.lines"] = "Lines {from}–{to}",
	["guide.old_side"] = "{range}, before",
	["guide.jump_label"] = "Show {range} of {path} in Files",
	["guide.open_file"] = "Show",
	["guide.open_label"] = "Show {path} in Files",
	["guide.seen_file"] = "Reviewed {path}",
	["guide.checks_title"] = "Try it yourself",
	["guide.keys_files"] = "files",
	["guide.keys_chapters"] = "chapters",
	["findings.title"] = "Review by an agent",
	["findings.none"] = "Not reviewed yet.",
	["findings.running"] = "Reviewing, started {when}",
	["findings.running_label"] = "Reviewing",
	["findings.failed"] = "The review failed: {why}",
	["findings.cancelled"] = "The review was cancelled.",
	["findings.done"] = "{n, plural, =0 {No findings} one {# finding} other {# findings}}, {open} open · {when}",
	["findings.clean"] = "Nothing to fix was found.",
	["findings.review"] = "Review",
	["findings.review_again"] = "Review again",
	["findings.starting"] = "Starting…",
	["findings.cancel_review"] = "Cancel",
	["findings.auto_label"] = "Auto review",
	["findings.auto.off"] = "Off",
	["findings.auto.once"] = "Once",
	["findings.auto.everyPush"] = "Every push",
	["findings.send_high"] = "Send {n, plural, one {the high finding} other {all # high findings}} to the chat",
	["findings.severity.high"] = "High",
	["findings.severity.medium"] = "Medium",
	["findings.severity.low"] = "Low",
	["findings.category.bug"] = "Bug",
	["findings.category.risk"] = "Risk",
	["findings.category.maintainability"] = "Maintainability",
	["findings.investigate"] = "Worth a look",
	["findings.send"] = "Send to chat",
	["findings.send_busy"] = "Sending…",
	["findings.post"] = "Post on GitHub",
	["findings.post_busy"] = "Posting…",
	["findings.dismiss"] = "Dismiss",
	["findings.dismiss_reason"] = "Why it doesn't apply",
	["findings.dismiss_placeholder"] = "Why it doesn't apply (later reviews read this)",
	["findings.cancel"] = "Cancel",
	["findings.reopen"] = "Reopen",
	["findings.reopen_busy"] = "Reopening…",
	["findings.state.sent"] = "Sent to the chat.",
	["findings.state.resolved"] = "Resolved.",
	["findings.state.irrelevant"] = "Dismissed.",
	["findings.state.irrelevant_why"] = "Dismissed: {why}",
	["findings.show_in_diff"] = "Show {where} in the diff",
	["findings.finding_label"] = "{severity}: {title}",
	["care.status.merged"] = "Merged",
	["care.status.closed"] = "Closed",
	["care.status.conflicts"] = "Conflicts with {base}",
	["care.status.failing"] = "Checks failing",
	["care.status.failing_one"] = "{name} failing",
	["care.status.failing_more"] = "{name} and {n} more failing",
	["care.status.changes"] = "Changes requested",
	["care.status.comments"] = "{n, plural, one {# comment} other {# comments}} to answer",
	["care.status.running"] = "Checks running",
	["care.status.draft"] = "Draft",
	["care.status.ready"] = "Ready to merge",
	["care.status.review"] = "Waiting for a review",
	["care.status.behind"] = "Behind {base}",
	["care.status.open"] = "Open",
	["care.chip.failing"] = "Failing",
	["care.chip.conflicts"] = "Conflicts",
	["care.chip.changes"] = "Changes",
	["care.chip.comments"] = "Comments",
	["care.chip.running"] = "Running",
	["care.chip.review"] = "Waiting",
	["care.chip.ready"] = "Ready",
	["care.chip.draft"] = "Draft",
	["care.chip.merged"] = "Merged",
	["care.chip_label"] = "Pull request #{number}: {status}",
	["care.number"] = "#{number}",
	["care.open_pr"] = "Open pull request #{number}",
	["care.ask"] = "Look after this pull request?",
	["care.ask_now"] = "Look after it? Yes starts the chat on it right away.",
	["care.stop"] = "Stop looking after it",
	["care.yes"] = "Yes",
	["care.always"] = "Always",
	["care.no"] = "No",
	["care.start"] = "Look after it",
	["care.review"] = "Review with an agent",
	["care.watching"] = "Looking after it",
	["care.woke.checks"] = "Woke for the checks {when}",
	["care.woke.reviews"] = "Woke for a review {when}",
	["care.woke.conflicts"] = "Woke for a conflict {when}",
	["care.resume"] = "Resume",
	["care.paused.limit"] = "Paused after {n} wakes",
	["care.paused.closed"] = "Paused: it's closed",
	["care.paused.signedOut"] = "Paused: GitHub isn't signed in",
	["care.paused.offline"] = "Paused: the device is offline",
	["care.paused.checkoutChanged"] = "Paused: the chat is on another branch now",
	["care.paused.checkoutUnavailable"] = "Paused: its folder can't be read right now",
	["care.paused.other"] = "Paused",
	["care.settings"] = "What wakes this chat",
	["care.settings_title"] = "What wakes this chat",
	["care.settings_body"] = "React wakes it, Keep as context tells it next time, Ignore drops it.",
	["care.event.checks"] = "Checks",
	["care.event.reviews"] = "Reviews",
	["care.event.conflicts"] = "Conflicts",
	["care.react"] = "React",
	["care.context"] = "Keep as context",
	["care.ignore"] = "Ignore",
	["care.line_label"] = "Pull request #{number}: {status}",
	["create.title"] = "New pull request",
	["create.into"] = "into",
	["create.in_repo"] = "in {repo}",
	["create.push_title"] = "{branch} isn't on GitHub yet",
	["create.push_body"] = "Creating the pull request first pushes {n, plural, =0 {the branch} one {its commit} other {its # commits}} to {remote}.",
	["create.title_label"] = "Title",
	["create.title_placeholder"] = "What this changes",
	["create.body_label"] = "Description",
	["create.body_placeholder"] = "Why, what, and how to try it",
	["create.body_from.template"] = "From the repository's template.",
	["create.body_from.commits"] = "From the branch's commits.",
	["create.base_label"] = "Into",
	["create.bases_loading"] = "Loading branches…",
	["create.draft"] = "Open as a draft",
	["create.draft_body"] = "Nobody is asked to review it until you mark it ready.",
	["create.browser"] = "Open on GitHub instead",
	["create.create"] = "Create pull request",
	["create.create_draft"] = "Create draft",
	["create.push_create"] = "Push and create",
	["create.push_create_draft"] = "Push and create draft",
	["create.step.pushing"] = "Pushing…",
	["create.step.creating"] = "Creating…",
	["create.on_default"] = "{branch} is the default branch. Start a branch for this work first.",
}
local locale = require("@ds/locale")
local function say(prefix: string): (key: string, args: { [string]: any }?) -> string
	return function(key: string, args: { [string]: any }?): string
		local text = WORDS[`{prefix}.{key}`] or `{prefix}.{key}`
		return (locale :: any).format(text, args)
	end
end

local METHODS = {
	{ value = "squash", label = "Squash and merge", description = "The 4 commits become one on main." },
	{ value = "merge", label = "Merge commit", description = "All 4 commits join main, with a merge commit." },
	{ value = "rebase", label = "Rebase and merge", description = "The 4 commits go onto main one by one." },
}

local MERGE_CASES: { [string]: { blocked: string?, kind: string?, auto: string?, update: boolean?, force: boolean?, busy: string? } } = {
	ready = {},
	checks = { blocked = "Waiting on checks", auto = "off", force = true },
	review = { blocked = "1 review required", auto = "off", force = true, update = true },
	conflicts = { blocked = "Conflicts with main", kind = "conflicts" },
	auto = { blocked = "Waiting on checks", auto = "on" },
	busy = { busy = "merge" },
	updating = { blocked = "Behind main", update = true, busy = "update" },
}

local method = ui.state("github_pr_fixture.method", "squash")

local MergeBlock = ui.component(function(): Node
	local c = MERGE_CASES[case:peek()] or {}
	local busy = ui.use_state(c.busy)
	local auto = ui.use_state(c.auto)
	return Merge.Merge {
		id = "pr-merge",
		methods = METHODS,
		method = method,
		blocked = function(): (string?, string?)
			return c.blocked, c.kind
		end,
		busy = function(): string?
			return busy:get()
		end,
		update = c.update == true,
		auto = if c.auto
			then function(): string?
				return auto:get()
			end
			else nil,
		force = c.force == true,
		say = say("merge"),
		stretch = width:peek() > 0 and width:peek() < 640,
		on_merge = function(how: string, force: boolean)
			hear(`merge:{how}:{force}`)
		end,
		on_update = function()
			hear("update")
		end,
		on_auto = function(enable: boolean, how: string)
			hear(`auto:{enable}:{how}`)
			auto:set(if enable then "on" else "off")
		end,
	}
end)
local function merge_block(): Node
	return MergeBlock {}
end

local LOG = table.concat({
	"2026-12-30T10:00:00.0000000Z Run cargo test --workspace",
	"2026-12-30T10:00:01.0000000Z    Compiling sample v0.1.0",
	"2026-12-30T10:00:40.0000000Z running 3 tests",
	"2026-12-30T10:00:40.1000000Z test merges_fields ... ok",
	"2026-12-30T10:00:40.2000000Z test keeps_newest ... FAILED",
	"2026-12-30T10:00:40.3000000Z thread 'keeps_newest' panicked at tests/merge.rs:12:5:",
	"2026-12-30T10:00:40.4000000Z assertion failed: left == right",
	"2026-12-30T10:00:41.0000000Z test result: FAILED. 2 passed; 1 failed",
	"2026-12-30T10:00:41.1000000Z ##[error]Process completed with exit code 101.",
}, "\n")

local ChecksBlock = ui.component(function(): Node
	local open = ui.use_state(true)
	local shown = ui.use_state(if case:peek() == "log" or case:peek() == "log_failed" then "1" else "")
	return Checks.Block {
		id = "pr-checks",
		list = {
			{ id = "2", name = "Lint", state = "passing", detail = "Passed", log = true, on_open = function() end },
			{ id = "1", name = "Tests (linux)", state = "failing", detail = "Failure", log = true, on_open = function() end },
			{ id = "3", name = "Build (windows)", state = "running", detail = "In progress", log = true },
		},
		open = open,
		shown = shown,
		say = say("checks"),
		log = function(c: any): any
			if case:peek() == "log_failed" then
				return { state = "failed", why = "HTTP 410: the log has expired" }
			end
			return if c.id == "1" then { state = "ready", text = LOG } else { state = "loading" }
		end,
		load = function(c: any)
			hear(`log:{c.id}`)
		end,
		rerun = function()
			hear("rerun")
		end,
		rerunning = function(): boolean
			return false
		end,
	}
end)

local FinishBlock = ui.component(function(): Node
	local body = ui.use_state("")
	local event = ui.use_state(if case:peek() == "changes" then "REQUEST_CHANGES" else "COMMENT")
	local open = ui.use_state(case:peek() ~= "closed")
	return Review.Finish {
		id = "pr-finish",
		count = function(): number
			return 3
		end,
		body = body,
		event = event,
		verdicts = case:peek() ~= "own",
		busy = function(): boolean
			return false
		end,
		said = function(): string?
			return if case:peek() == "failed" then "Couldn't submit the review: Pull request review thread line must be part of the diff" else nil
		end,
		say = say("review"),
		open = open,
		on_submit = function(e: string, b: string)
			hear(`submit:{e}:{b}`)
		end,
		on_discard = function()
			hear("discard")
		end,
	}
end)

local FINDINGS = {
	{ id = "f1", file = "src/sync/engine.rs", line = 58, severity = "high", category = "bug", confidence = "confirmed", title = "Two offline edits to one field lose the older one silently", body = "When both devices change the same field offline, the merge keeps the newest and drops the other without telling anyone.", suggestion = "if a.at == b.at { return Conflict(a, b) }", state = "open" },
	{ id = "f2", file = "src/sync/conflict.rs", line = 12, end_line = 18, severity = "medium", category = "risk", confidence = "investigate", title = "A conflict's clock comes from the device", body = "A device with a wrong clock wins every conflict.", state = "open" },
	{ id = "f3", file = "ui/settings/sync.luau", line = 40, severity = "low", category = "maintainability", confidence = "confirmed", title = "Two copies of the same label", state = "irrelevant", reason = "Kept on purpose for the narrow layout" },
}

local FindingsBlock = ui.component(function(): Node
	local auto = ui.use_state("once")
	local c = case:peek()
	local reviews = if c == "none" then {}
		elseif c == "running" then { { id = "r2", state = "running", started_at = 0, findings = {} } }
		elseif c == "failed" then { { id = "r2", state = "failed", error = "The agent stopped: out of credits", findings = {} } }
		elseif c == "clean" then { { id = "r2", state = "done", finished_at = 0, summary = "Small and well tested.", findings = {} } }
		else { { id = "r1", state = "done", finished_at = 0, summary = "The merge is right for disjoint fields; two cases on the same field need a look.", findings = FINDINGS } }
	return Findings.Panel {
		id = "pr-findings",
		reviews = function(): { any }
			return reviews
		end,
		say = say("findings"),
		actions = {
			busy = function(id: string): string?
				return if c == "sending" and id == "f1" then "send" else nil
			end,
			on_send = function(f: any)
				hear(`send:{f.id}`)
			end,
			on_post = function(f: any)
				hear(`post:{f.id}`)
			end,
			on_dismiss = function(f: any, why: string)
				hear(`dismiss:{f.id}:{why}`)
			end,
			on_reopen = function(f: any)
				hear(`reopen:{f.id}`)
			end,
			on_show = function(f: any)
				hear(`show:{f.id}`)
			end,
		},
		on_start = function()
			hear("start")
		end,
		on_cancel = function()
			hear("cancel")
		end,
		on_send_high = function(list: { any })
			hear(`send_high:{#list}`)
		end,
		starting = function(): boolean
			return false
		end,
		auto = auto,
		ago = function(): string
			return "2 minutes ago"
		end,
	}
end)

-- A guide an agent wrote for #42 (VERTRAG-GUIDE.md), in each state the tab knows.
local GUIDE_HEAD = "a1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6a7b8c9d0"
local WRITTEN = {
	state = "done",
	head_sha = GUIDE_HEAD,
	harness = "claude",
	summary = "Settings changed on one device now reach the others. The new sync engine merges each setting by field, so two devices that change different fields no longer overwrite each other; when both change the same field, Settings shows the conflict and lets you pick.",
	chapters = {
		{
			title = "The merge rule",
			body = "Start here. `merge_by_field` compares each field's last change and keeps the newer one, field by field. A whole record is only replaced when it is new on one side.",
			risk = "medium",
			files = {
				{ path = "src/sync/engine.rs", note = "The merge itself; read `merge_by_field` first.", lines = { { start = 12, ["end"] = 19, side = "new" } } },
				{ path = "src/sync/mod.rs", note = "Makes the engine reachable from the rest of the app.", lines = { { start = 10, ["end"] = 13, side = "new" } } },
			},
		},
		{
			title = "Conflicts",
			body = "When both devices changed the same field, `Conflict` keeps both values instead of choosing. Nothing is lost until the person picks one.",
			risk = "high",
			files = {
				{ path = "src/sync/conflict.rs", note = "Kept until resolved; nothing expires a conflict yet.", lines = { { start = 10, ["end"] = 21, side = "new" } } },
			},
		},
		{
			title = "What the person sees",
			body = "Settings lists open conflicts at the top of the Sync section, both values side by side.",
			files = {
				{ path = "ui/settings/sync.luau", note = "The conflict list and its two buttons.", lines = { { start = 12, ["end"] = 20, side = "new" } } },
				{ path = "ui/locales/en.json", note = "Words for the conflict list." },
			},
		},
		{
			title = "Tests",
			body = "The rules are covered for different fields and for one field changed twice. Three devices aren't tested yet.",
			risk = "low",
			files = {
				{ path = "tests/sync_conflict.rs", lines = { { start = 10, ["end"] = 21, side = "new" } } },
			},
		},
		{ title = "", body = "", files = { { path = "Cargo.lock" }, { path = "docs/sync.md" } } },
	},
	checks = {
		"Change the theme on one device and the font size on another; both devices should keep both changes.",
		"Change the same setting on two devices while one is offline; Settings should show one conflict with both values.",
		"Pick a value in the conflict list and check that the other device follows.",
	},
}

local function guide_case(c: string): any
	local older = table.clone(WRITTEN)
	older.head_sha = "0f9e8d7c6b5a0f9e8d7c6b5a0f9e8d7c6b5a0f9e"
	if c == "offer" or c == "worked" or c == "nocap" then
		return nil
	elseif c == "running" then
		return { state = "running", started_at = 0, chapters = {} }
	elseif c == "running_prev" then
		return { state = "running", started_at = 0, chapters = {}, previous = older }
	elseif c == "stale" then
		return older
	elseif c == "failed" then
		return { state = "failed", error = "The agent stopped: out of credits", chapters = {}, previous = older }
	elseif c == "failed_alone" then
		return { state = "failed", error = "The agent stopped: out of credits", chapters = {} }
	elseif c == "cancelled" then
		return { state = "cancelled", chapters = {} }
	end
	return WRITTEN
end

local GUIDE_FILES = {
	{ path = "src/sync/engine.rs", add = 84, del = 12 },
	{ path = "src/sync/conflict.rs", add = 61, del = 0, status = "added" },
	{ path = "src/sync/mod.rs", add = 4, del = 1 },
	{ path = "ui/settings/sync.luau", add = 120, del = 18 },
	{ path = "ui/locales/en.json", add = 9, del = 0 },
	{ path = "tests/sync_conflict.rs", add = 77, del = 0, status = "added" },
	{ path = "Cargo.lock", add = 40, del = 12 },
	{ path = "docs/sync.md", add = 22, del = 3 },
}

local GuideBlock = ui.component(function(): Node
	local c = case:peek()
	local g = guide_case(c)
	local seen = ui.use_state({ ["src/sync/mod.rs"] = true } :: { [string]: boolean })
	local cursor = ui.use_state(nil :: string?)
	local open = ui.use_state({} :: { [string]: boolean })
	local harness = ui.use_state("auto")
	-- As the PR page does: a key moves keyboard focus to the cursor's file.
	local keyed = false
	local function took_keys(): boolean
		local was = keyed
		keyed = false
		return was
	end
	local block_ref = ui.ref()
	local reveal = { offset = ui.use_state(0), frame = block_ref }
	local worked = Guide.chapters(GUIDE_FILES, { { headline = "A sync engine that merges by field" } }, say("guide"))
	local shown = Guide.readable(g)
	local order = if shown then Guide.written_order(shown) else Guide.order(worked)
	local bar = Guide.Bar {
		say = say("guide"),
		status = function(): string
			return Guide.status(g, GUIDE_HEAD)
		end,
		source = say("guide")("source"),
		chapters = function(): number
			return if shown then #(shown.chapters or {}) else #worked
		end,
		written = function(): string
			return "Written by Claude 3 minutes ago."
		end,
		started = function(): string
			return "a minute ago"
		end,
		error = function(): string
			return if g and g.error then g.error else ""
		end,
		on_write = if c == "nocap" then nil else function()
			hear(`write:{harness:peek()}`)
		end,
		on_stop = function()
			hear("stop")
		end,
		starting = function(): boolean
			return false
		end,
		harness = harness,
		harnesses = if c == "models"
			then {
				{ value = "auto", label = "Let Wavex choose", description = "The agent your reviews use" },
				{ value = "claude", label = "Claude", heading = true },
				{ value = "claude/opus", label = "Opus 5.5", name = "Claude: Opus 5.5" },
				{ value = "claude/sonnet", label = "Sonnet 5.6", name = "Claude: Sonnet 5.6" },
				{ value = "codex", label = "Codex", heading = true },
				{ value = "codex/astra", label = "GPT-6.3 Astra", name = "Codex: GPT-6.3 Astra" },
			}
			else {
				{ value = "auto", label = "Let Wavex choose", description = "The agent your reviews use" },
				{ value = "claude", label = "Claude" },
				{ value = "codex", label = "Codex" },
			},
		trail = if width:peek() > 0 and width:peek() < 640 then nil else Guide.keys(say("guide")),
	}
	local content = if shown
		then Guide.Written {
			id = "pr-guide-written",
			guide = shown,
			say = say("guide"),
			seen = function(path: string): boolean
				return seen:get()[path] == true
			end,
			on_seen = function(path: string, on: boolean)
				local now = table.clone(seen:peek())
				now[path] = on
				seen:set(now)
				hear(`seen:{path}:{on}`)
			end,
			on_jump = function(path: string, line: any)
				hear(`jump:{path}:{if line then line.start else "file"}`)
			end,
			cursor = cursor,
			reveal = reveal,
			keyed = took_keys,
		}
		else Guide.Guide {
			id = "pr-guide-worked",
			chapters = worked,
			say = say("guide"),
			open = open,
			cursor = cursor,
			reveal = reveal,
			keyed = took_keys,
			diff = function(path: string): Node
				return ui.text { path, literal = true, text_size = "$font.size.sm", color = "$text.secondary" }
			end,
		}
	return ui.column {
		id = "pr-guide-block",
		ref = block_ref,
		w_full = true,
		gap = "$space.6",
		focusable = true,
		on_key = function(e: any): boolean?
			local k = string.lower(e.key or "")
			if not (k == "j" or k == "k" or k == "n" or k == "p") then
				return nil
			end
			local to = Guide.step(order, cursor:peek(), if k == "j" or k == "n" then 1 else -1, k == "n" or k == "p")
			if to then
				if not shown then
					Guide.open_for(worked, open, to)
				end
				keyed = true
				cursor:set(to)
				hear(`cursor:{to}`)
			end
			return true
		end,
		bar,
		content,
	}
end)

local PR = { repo = "example/atlas", number = 42, title = "Sync settings across devices", state = "open", base_ref = "main", head_ref = "feat/settings-sync", checks = "failing", failing = { "Tests (linux)" }, merge = "clean", review = "required", unresolved = 0, ready = false }

local CARE_CASES: { [string]: any } = {
	ask = { care = "ask", pr = PR },
	ask_calm = { care = "ask", pr = { repo = "example/atlas", number = 42, state = "open", checks = "pending", merge = "clean", review = "required" } },
	on = { care = "on", pr = PR, last_wake = { at = 0, reason = "checks" }, wakes = 1, wake_limit = 5 },
	paused = { care = "on", pr = PR, paused = "limit", wakes = 5, wake_limit = 5 },
	moved = { care = "on", pr = PR, paused = "checkoutChanged", wakes = 1, wake_limit = 5 },
	unreadable = { care = "on", pr = PR, paused = "checkoutUnavailable", wakes = 1, wake_limit = 5 },
	paused_unknown = { care = "on", pr = PR, paused = "somethingNew", wakes = 1, wake_limit = 5 },
	ready = { care = "on", pr = { repo = "example/atlas", number = 42, state = "open", checks = "passing", merge = "clean", review = "approved", ready = true } },
	conflicts = { care = "off", pr = { repo = "example/atlas", number = 42, state = "open", checks = "passing", merge = "conflicts", base_ref = "main", review = "approved" } },
}

local CareBlock = ui.component(function(): Node
	local now = ui.use_state(CARE_CASES[case:peek()] or CARE_CASES.ask)
	local function care(): any
		local c = table.clone(now:get())
		c.chat_id = "c1"
		return c
	end
	local chips: { Node } = {}
	for _, key in { "failing", "ready", "waiting", "conflicts" } do
		local pr = if key == "failing" then PR
			elseif key == "ready" then { number = 7, state = "open", checks = "passing", merge = "clean", ready = true }
			elseif key == "waiting" then { number = 8, state = "open", checks = "passing", merge = "blocked", review = "required" }
			else { number = 9, state = "open", merge = "conflicts", base_ref = "main" }
		table.insert(chips, Care.Chip {
			pr = function(): any
				return pr
			end,
			say = say("care"),
		})
	end
	return ui.column {
		w_full = true,
		gap = "$space.6",
		ui.column {
			w_full = true,
			px = "$space.3",
			Care.Line {
				care = care,
				say = say("care"),
				on_care = function(c: string)
					hear(`care:{c}`)
					local next_now = table.clone(now:peek())
					next_now.care = if c == "always" then "on" else c
					next_now.paused = if c == "off" then nil else next_now.paused
					now:set(next_now)
				end,
				on_resume = function()
					hear("resume")
				end,
				on_reactions = function(r: any)
					hear(`reactions:{r.checks}:{r.reviews}:{r.conflicts}`)
				end,
				on_open = function()
					hear("open")
				end,
				on_review = function()
					hear("review")
				end,
				ago = function(): string
					return "4 minutes ago"
				end,
			},
		},
		ui.row { id = "pr-chips", gap = "$space.2", items = "center", table.unpack(chips) },
	}
end)

local CREATE_CASES: { [string]: any } = {
	pushed = { body = "## Why\n\n## What\n\n## How to try it\n", from = "template" },
	push = { push = { commits = 3, remote = "origin" }, from = "commits" },
	blocked = { blocked = true },
	creating = { step = "creating", from = "template" },
	pushing = { push = { commits = 3, remote = "origin" }, step = "pushing", from = "commits" },
	failed = { failed = "GitHub said: A pull request already exists for example:feat/settings-sync.", from = "template" },
	loading = { loading = true, from = "commits" },
}
local CreateBlock = ui.component(function(): Node
	local c = CREATE_CASES[case:peek()] or CREATE_CASES.pushed
	local commits = { { headline = "Merge settings by field" }, { headline = "Show conflicts in Settings" }, { headline = "Test the merge rules" } }
	local title = ui.use_state(Create.default_title("feat/settings-sync", commits))
	local body = ui.use_state(c.body or Create.body_from_commits(commits))
	local base = ui.use_state("main")
	local draft = ui.use_state(false)
	return Create.Form {
		say = say("create"),
		repo = "example/atlas",
		head = if c.blocked then "main" else "feat/settings-sync",
		title = title,
		body = body,
		base = base,
		draft = draft,
		bases = function(): { string }?
			return if c.loading then nil else { "main", "release/2026-12", "feat/settings-sync" }
		end,
		body_from = function(): string?
			return c.from
		end,
		push = function(): any
			return c.push
		end,
		blocked = function(): string?
			return if c.blocked then say("create")("on_default", { branch = "main" }) else nil
		end,
		closed = function(): boolean
			return c.blocked == true
		end,
		step = function(): string?
			return c.step
		end,
		failed = function(): string?
			return c.failed
		end,
		on_create = function()
			hear(`create:{title:peek()}:{base:peek()}:{draft:peek()}`)
		end,
		on_browser = function()
			hear("browser")
		end,
	}
end)

-- What the blocks' plain functions answer, for ui/tests/github_pr.test.luau, which can't load them itself.
local function echo(key: string, args: { [string]: any }?): string
	local keys: { string } = {}
	for k in args or {} do
		table.insert(keys, k)
	end
	table.sort(keys)
	local out = key
	for _, k in keys do
		out ..= ` {k}={tostring((args :: any)[k])}`
	end
	return out
end
local function answers(): { [string]: any }
	local why = function(s: any): string
		local w, kind = Merge.reason(s, echo)
		return `{w or "nil"}|{kind or "nil"}`
	end
	local log = table.concat({
		"2026-12-30T10:00:00.0000000Z \27[32mRun cargo test\27[0m",
		"line a",
		"line b",
		"test keeps_newest ... FAILED",
		"thread 'keeps_newest' panicked at tests/merge.rs:12:5:",
		"##[error]Process completed with exit code 101.",
	}, "\n")
	local e = Checks.excerpt(log)
	local clean = Checks.excerpt("all 12 passed\n0 failed\nfailed: 0")
	local chapters = Guide.chapters({
		{ path = "src/sync/engine.rs", add = 120, del = 4 },
		{ path = "src/sync/conflict.rs", add = 40, del = 0, status = "added" },
		{ path = "ui/settings/sync.luau", add = 300, del = 20 },
		{ path = "tests/merge.rs", add = 80, del = 0 },
		{ path = "Cargo.lock", add = 12, del = 3 },
		{ path = "docs/sync.md", add = 9, del = 0 },
	}, { { headline = "A sync engine that merges by field" } }, echo)
	local keys: { string } = {}
	for _, c in chapters do
		table.insert(keys, `{c.key}:{c.kind}:{#c.files}`)
	end
	local sorted: { string } = {}
	for _, f in Findings.sorted({
		{ id = "a", severity = "low", state = "open" },
		{ id = "b", severity = "high", state = "irrelevant" },
		{ id = "c", severity = "high", state = "open" },
		{ id = "d", severity = "medium", state = "open" },
	} :: any) do
		table.insert(sorted, f.id)
	end
	local function kind(pr: any): string
		return (Care.status(pr, echo))
	end
	return {
		merge = {
			why({ mergeable = "CONFLICTING", mergeStateStatus = "DIRTY", draft = true, base = "main" }),
			why({ mergeStateStatus = "CLEAN" }),
			why({ mergeStateStatus = "BLOCKED", reviewDecision = "REVIEW_REQUIRED", required = 1, approvals = 0 }),
			why({ mergeStateStatus = "BLOCKED", checks = "failing" }),
			why({ mergeStateStatus = "BLOCKED", checks = "pending" }),
			why({ mergeStateStatus = "BEHIND", base = "main" }),
		},
		excerpt = {
			first = e.fail and e.fail.first or 0,
			line = e.fail and e.fail.lines[1] or "",
			total = e.total,
			clean_fail = clean.fail ~= nil,
			clean_tail = #clean.tail,
		},
		chapters = table.concat(keys, ","),
		kinds = { Guide.kind("Cargo.lock"), Guide.kind("ui/tests/sync.test.luau"), Guide.kind("docs/sync.md"), Guide.kind("src/a.rs") },
		sorted = table.concat(sorted, ""),
		status = {
			kind({ number = 1, state = "open", checks = "failing" }),
			kind({ number = 1, state = "open", checks = "passing", ready = true }),
			kind({ number = 1, state = "open", review = "required" }),
			kind({ number = 1, state = "open", merge = "conflicts", checks = "failing" }),
		},
		title = { Create.default_title("feat/settings-sync", nil), Create.default_title("fix/x", { { headline = "Fix the login loop" } }) },
		body = Create.body_from_commits({ { headline = "One" }, { headline = "" }, { headline = "Two" } }),
		-- What the guide's line says for each guide, which it reads, and how it splits `code` out of plain words.
		guide = {
			status = table.concat({
				Guide.status(nil, GUIDE_HEAD),
				Guide.status(guide_case("running_prev"), GUIDE_HEAD),
				Guide.status(guide_case("failed"), GUIDE_HEAD),
				Guide.status(guide_case("done"), GUIDE_HEAD),
				Guide.status(guide_case("stale"), GUIDE_HEAD),
				Guide.status(guide_case("cancelled"), GUIDE_HEAD),
				Guide.status(guide_case("done"), nil),
			}, ","),
			reads = table.concat({
				tostring(Guide.readable(guide_case("running")) ~= nil),
				tostring(Guide.readable(guide_case("running_prev")) ~= nil),
				tostring(Guide.readable(guide_case("failed_alone")) ~= nil),
			}, ","),
			spans = (function(): string
				local out: { string } = {}
				for _, sp in Guide.spans("Read `merge_by_field` first, then `` and `open") do
					table.insert(out, `{if sp.code then "c" else "p"}[{sp.text}]`)
				end
				return table.concat(out, "")
			end)(),
			steps = (function(): string
				local order = Guide.written_order(WRITTEN)
				local out: { string } = {}
				local at: string? = nil
				for _, move in { { 1, false }, { 1, false }, { 1, true }, { -1, true }, { -1, true }, { -1, false } } do
					at = Guide.step(order, at, move[1], move[2]) or at
					table.insert(out, at or "nil")
				end
				return table.concat(out, ",")
			end)(),
		},
		-- What git.checks_block, git_changes' rows and the checks here turn their chevron to.
		fold = `open:{git.fold_angle(true)},folded:{git.fold_angle(false)}`,
	}
end
local answered = ui.state("github_pr_fixture.answers", nil :: any)

local BLOCKS: { [string]: () -> Node } = {
	answers = function(): Node
		answered:set(answers())
		return ui.div {}
	end,
	create = function(): Node
		return CreateBlock {}
	end,
	merge = merge_block,
	checks = function(): Node
		return ChecksBlock {}
	end,
	finish = function(): Node
		return FinishBlock {}
	end,
	findings = function(): Node
		return FindingsBlock {}
	end,
	care = function(): Node
		return CareBlock {}
	end,
	guide = function(): Node
		return GuideBlock {}
	end,
}

return ui.presence(function(): string
	return `{show:get()}|{case:get()}|{width:get()}|{light:get()}`
end, function(): Node
	local w = width:peek()
	return ui.column {
		id = "root",
		w_full = true,
		h_full = true,
		items = "center",
		theme = if light:peek() then "wavex-light" else "wavex-dark",
		bg = "$wavex.window",
		ui.column {
			id = "pane",
			w = if w > 0 then ui.raw(w, "a side pane's width") else nil,
			w_full = w == 0,
			h_full = true,
			px = "$space.6",
			py = "$space.6",
			gap = "$space.4",
			ui.column { w_full = true, items = if show:peek() == "merge" then "end" else "stretch", (BLOCKS[show:peek()] or merge_block)() },
		},
	}
end, { w_full = true, h_full = true })
