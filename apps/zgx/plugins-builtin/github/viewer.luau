--!strict

local git = require("@ds/git")
local Changes = require("@ds/git_changes")
local Badge = require("@ds/badge")
local Button = require("@ds/button")
local IconButton = require("@ds/icon_button").IconButton
local Markdown = require("@ds/markdown")
local Html = require("./html")
local Lightbox = require("@ds/lightbox")
local Links = require("@ds/links")
local MenuAt = require("@ds/menu_at")
local Inline = require("@ds/inline_block")
local comment = require("@ds/comment")
local Settings = require("@ds/settings")
local banner = require("@ds/banner")
local TextArea = require("@ds/text_area")
local RadioGroup = require("@ds/radio")
local Switch = require("@ds/switch")
local ProgressRing = require("@ds/progress").ProgressRing
local Menu = require("@ds/menu")
local Glass = require("@ds/glass")
local people = require("@ds/people")
local progress = require("@ds/progress")
local EmptyState = require("@ds/empty_state")
local Icon = require("@ds/icon")
local PrMerge = require("@ds/pr_merge")
local PrChecks = require("@ds/pr_checks")
local PrReview = require("@ds/pr_review")
local PrGuide = require("@ds/pr_guide")
local PrFindings = require("@ds/pr_findings")
local Checkbox = require("@ds/checkbox")
local Kbd = require("@ds/kbd")

export type Detail = {
	title: string,
	body: string,
	url: string,
	number: number,
	author: { login: string? }?,
	baseRefName: string?,
	headRefName: string?,
	state: string?,
	isDraft: boolean?,
	createdAt: string?,
	reviewDecision: string?,
	additions: number?,
	deletions: number?,
	ci: { state: string?, totalCount: number? }?,
	statusCheckRollup: { Check }?,
	files: { { path: string, additions: number?, deletions: number?, status: string? } }?,
	headRefOid: string?,
	baseRefOid: string?,
	comments: { Comment }?,
	reviews: { Comment }?,
	reviewThreads: { Thread }?,
	viewerLogin: string?,
	id: string?,
	mergeable: string?,
	mergeStateStatus: string?,
	merged: boolean?,
	mergedAt: string?,
	mergedBy: { login: string? }?,
	closedAt: string?,
	isCrossRepository: boolean?,
	viewerDidAuthor: boolean?,
	commitCount: number?,
	repo: { squash: boolean?, merge: boolean?, rebase: boolean?, deleteOnMerge: boolean?, permission: string? }?,
}
export type Comment = { id: string?, author: { login: string? }?, body: string?, state: string?, createdAt: string?, submittedAt: string?, url: string?, replyTo: any?, viewerDidAuthor: boolean? }
export type Thread = { id: string, path: string, line: number?, originalLine: number?, diffSide: string?, isResolved: boolean?, isOutdated: boolean?, comments: { Comment } }
export type Check = { name: string?, context: string?, status: string?, conclusion: string?, state: string?, detailsUrl: string?, targetUrl: string?, job: number?, run: number? }

local MAX_LINES = 2000
local NARROW, SPLIT = 640, 880

local T: any = nil

local function reason(err: any): string
	return if type(err) == "table" and err.message then tostring(err.message) else tostring(err)
end

local UTC_OFFSET = os.time() - os.time(os.date("!*t") :: any)
local function epoch(iso: string?): number?
	local y, mo, d, h, mi, se = string.match(iso or "", "^(%d+)-(%d+)-(%d+)T(%d+):(%d+):(%d+)")
	if not y then
		return nil
	end
	local t = os.time({ year = tonumber(y) :: number, month = tonumber(mo) :: number, day = tonumber(d) :: number, hour = tonumber(h) :: number, min = tonumber(mi) :: number, sec = tonumber(se) :: number })
	return t + UTC_OFFSET
end

local function ago(at: number?): string
	if not at then
		return ""
	end
	local s = math.max(0, os.time() - at)
	if s < 60 then
		return T.s("time.just_now")
	elseif s < 3600 then
		return T.s("time.minutes", { n = s // 60 })
	elseif s < 86400 then
		return T.s("time.hours", { n = s // 3600 })
	end
	return T.s("time.days", { n = s // 86400 })
end

local face_of: ((login: string) -> () -> string?)? = nil

local function who(author: { login: string?, avatarUrl: string? }?): people.Who
	local login = (author and author.login) or T.s("people.someone")
	local own = author and type(author.avatarUrl) == "string" and string.match(author.avatarUrl, "^https://avatars%.githubusercontent%.com/") and author.avatarUrl or nil
	local src = if own
		then function(): string?
			return own
		end
		elseif face_of and author and author.login then face_of(login)
		else nil
	return { id = login, name = login, src = src }
end

local function state_of(d: Detail): string
	local s = string.lower(d.state or "open")
	if d.isDraft and s == "open" then
		return "draft"
	end
	return if s == "merged" or s == "closed" then s else "open"
end

local function review_of(d: Detail): string
	local r = string.lower((string.gsub(d.reviewDecision or "", "_", "")))
	return if r == "approved" then "approved" elseif r == "changesrequested" then "changes" else "pending"
end

local function check_status(c: Check): string
	for _, v in { c.conclusion, c.state, c.status } do
		if v and v ~= "" then
			return string.upper(v)
		end
	end
	return ""
end

local function humanize(raw: string): string
	local text = string.lower((string.gsub(raw, "_", " ")))
	if text == "" then
		return T.s("checks.not_reported")
	end
	return string.upper(string.sub(text, 1, 1)) .. string.sub(text, 2)
end

local function style(raw: string): (string, string)
	local key = string.gsub(string.upper(raw), " ", "_")
	if key == "SUCCESS" then
		return T.s("checks.passed"), "passing"
	elseif key == "FAILURE" or key == "ERROR" or key == "TIMED_OUT" or key == "ACTION_REQUIRED" then
		return humanize(raw), "failing"
	elseif key == "IN_PROGRESS" or key == "PENDING" or key == "QUEUED" or key == "WAITING" then
		return humanize(raw), "running"
	end
	return humanize(raw), "other"
end

local function checks_of(wavex: any, d: Detail): { PrChecks.Check }
	local out: { PrChecks.Check } = {}
	for _, c in d.statusCheckRollup or {} do
		local label, kind = style(check_status(c))
		local link = if c.detailsUrl and c.detailsUrl ~= "" then c.detailsUrl else c.targetUrl
		local name = if c.name and c.name ~= "" then c.name elseif c.context and c.context ~= "" then c.context else T.s("checks.check")
		table.insert(out, {
			id = if c.job then tostring(c.job) else name,
			log = c.job ~= nil,
			job = c.job,
			run = c.run,
			finished = string.upper(c.status or "COMPLETED") == "COMPLETED",
			name = name,
			state = kind,
			detail = label,
			link = if link and link ~= "" then (if kind == "failing" then T.s("checks.see_failed") else T.s("checks.details")) else "",
			on_open = if link and link ~= ""
				then function()
					wavex.open_url(link)
				end
				else nil,
		})
	end
	return out
end

local asked_size: { [string]: { w: number?, h: number? } } = {}
local function note_size(img: Html.Image)
	if img.w or img.h then
		asked_size[img.src] = { w = img.w, h = img.h }
	end
end

local function is_svg(src: string): boolean
	local lower = string.lower(src)
	return string.match(lower, "%.svg$") ~= nil or string.match(lower, "%.svg[?#]") ~= nil
end

local BADGE_H = 28
local function picture_size(src: string): (number?, number?)
	local a = asked_size[src]
	if a then
		return a.w, a.h
	end
	if is_svg(src) then
		return nil, BADGE_H
	end
	return nil, nil
end

local function picture(src: string): string?
	return if string.match(src, "^https://") then src else nil
end

local LinePicture = ui.component(function(props: { img: Html.Image }): Node
	local img = props.img
	local natural = ui.use_state({ w = 0, h = 0 })
	local function src(): string
		local dark = string.find(ui.theme.kind(), "dark", 1, true) ~= nil
		local chosen = (if dark then img.dark else img.light) or img.src
		return picture(chosen) or ""
	end
	local function size(): (number, number)
		local n = natural:get()
		local aspect = if n.h > 0 then n.w / n.h else 0
		if img.w and img.h then
			return img.w, img.h
		elseif img.w then
			return img.w, if aspect > 0 then img.w / aspect else 0
		elseif img.h then
			return img.h * aspect, img.h
		elseif is_svg(img.src) then
			return BADGE_H * aspect, BADGE_H
		end
		return n.w, n.h
	end
	local link = img.href
	return ui.div {
		class = "github-line-picture",
		relative = true,
		shrink = 1,
		min_w = 0,
		max_w = "100%",
		ui.image {
			src = src,
			aria_hidden = true,
			absolute = true,
			left = 0,
			top = 0,
			w = 1,
			h = 1,
			opacity = 0,
			pointer_events = "none",
			on_load = function(s: { w: number, h: number })
				if s.w > 0 and s.h > 0 and (s.w ~= natural:peek().w or s.h ~= natural:peek().h) then
					natural:set({ w = s.w, h = s.h })
				end
			end,
		},
		ui.div {
			w = function(): number
				local w = size()
				return w
			end,
			h = function(): number
				local _, h = size()
				return h
			end,
			max_w = "100%",
			cursor = if link then "pointer" else "zoom_in",
			role = if link then "link" else "button",
			label = if link then (if img.alt ~= "" then img.alt else nil) else T.s("viewer.pictures.view", { name = if img.alt ~= "" then img.alt else T.s("viewer.pictures.image") }),
			focusable = true,
			on_click = function()
				if link then
					Links.open(link)
					return
				end
				local n = natural:peek()
				local shown = src()
				Lightbox.open({ { src = shown, name = if img.alt ~= "" then img.alt else "image", w = n.w, h = n.h } }, 1, `github:{shown}`)
			end,
			ui.image { src = src, aria_hidden = true, w_full = true, h_full = true, fit = "contain" },
		},
	}
end)

export type Window = { key: string, view: any, offset: State<number> }
local segments: (list: { Html.Segment }, window: Window?) -> { Node }
local Details = ui.component(function(props: { seg: Html.Segment }): Node
	local seg = props.seg
	local open = ui.use_state(seg.open == true)
	local summary = if seg.summary and seg.summary ~= "" then seg.summary else T.s("viewer.details")
	local bold = if string.find(summary, "**", 1, true) then summary else `**{summary}**`
	local plain = string.gsub(summary, "[%*`_%[%]]", "")
	return ui.column {
		class = "github-details",
		w_full = true,
		min_w = 0,
		gap = "$space.2",
		ui.row {
			w_full = true,
			gap = "$space.1",
			items = "center",
			cursor = "pointer",
			role = "button",
			label = function(): string
				return T.s(if open:get() then "viewer.pictures.hide" else "viewer.pictures.show", { name = plain })
			end,
			expanded = open,
			focusable = true,
			rounded = "$radius.md",
			hover = { bg = "$hover" },
			on_click = function()
				open:set(not open:peek())
			end,
			on_key = function(e: KeyEvent): boolean?
				if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
					open:set(not open:peek())
					return true
				end
				return nil
			end,
			ui.div {
				w = 16,
				h = 16,
				shrink = 0,
				items = "center",
				justify = "center",
				git.chevron(function(): number
					return if open:get() then 0 else -90
				end, 14),
			},
			ui.column { grow = 1, min_w = 0, Markdown { text = bold, image = picture, image_size = picture_size } },
		},
		ui.presence(function(): string?
			return if open:get() then "open" else nil
		end, function(): Node
			return ui.column {
				w_full = true,
				min_w = 0,
				gap = "$space.3",
				pl = ui.raw(20, "the chevron's box and its gap"),
				table.unpack(segments(seg.body or {})),
			}
		end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 } }),
	}
end)

function segments(list: { Html.Segment }, window: Window?): { Node }
	local out: { Node } = {}
	for i, seg in list do
		local w = if window then { key = `{window.key}:{i}`, view = window.view, offset = window.offset } else nil
		local words = seg.text or ""
		local text: any = if w then function(): string
			return words
		end else words
		if seg.kind == "md" then
			table.insert(out, Markdown { text = text, image = picture, image_size = picture_size, window = w })
		elseif seg.kind == "small" then
			table.insert(out, Markdown { text = text, small = true, image = picture, image_size = picture_size, window = w })
		elseif seg.kind == "images" then
			local row: { Node } = {}
			for _, img in seg.items or {} do
				table.insert(row, LinePicture { img = img })
			end
			table.insert(out, ui.row { class = "github-pictures", w_full = true, flex_wrap = true, gap = "$space.1", items = "center", table.unpack(row) })
		elseif seg.kind == "details" then
			table.insert(out, Details { seg = seg })
		end
	end
	return out
end

local parsed: { [string]: { Html.Segment } } = {}
local parsed_n = 0
local function read(text: string): { Html.Segment }
	local found = parsed[text]
	if found then
		return found
	end
	if parsed_n >= 64 then
		parsed, parsed_n = {}, 0
	end
	local segs = Html.segments(text, note_size)
	parsed[text] = segs
	parsed_n += 1
	return segs
end

local function prose(text: string, size: ("md" | "sm")?, window: Window?): Node
	return ui.column {
		w_full = true,
		min_w = 0,
		gap = "$space.3",
		theme = if size
			then { wavex = { prose = { size = `\{font.size.{size}\}`, line = `\{font.line.{size}\}` } } }
			else nil,
		table.unpack(segments(read(text), window)),
	}
end

local CommentBox = ui.component(function(props: {
	send: (body: string, failed: (why: string) -> ()) -> (),
	anchor: string?,
	verdict: ((event: string, body: string, failed: (why: string) -> ()) -> ())?,
	busy: (() -> string?)?,
	narrow: boolean?,
}): Node
	local draft = ui.use_state("")
	local said = ui.use_state(nil :: string?)
	local function fail_with(body: string): (why: string) -> ()
		return function(why: string)
			draft:set(body)
			said:set(why)
		end
	end
	local function send()
		local body = draft:peek()
		if string.match(body, "%S") == nil then
			return
		end
		draft:set("")
		said:set(nil)
		props.send(body, fail_with(body))
	end
	local function empty(): boolean
		return string.match(draft:get(), "%S") == nil
	end
	local function busy(): string?
		return if props.busy then props.busy() else nil
	end
	local narrow = props.narrow == true
	local reviewing = props.verdict ~= nil
	local comment = Button {
		T.t("viewer.comment"),
		tone = if reviewing then "ghost" else nil,
		w_full = narrow and reviewing,
		disabled = empty,
		on_click = send,
	}
	local buttons: { Node } = { comment }
	if reviewing then
		local function verdict(event: string)
			return function()
				local body = draft:peek()
				draft:set("")
				said:set(nil);
				(props.verdict :: any)(event, body, fail_with(body))
			end
		end
		local changes = Button {
			function(): string
				return if busy() == "REQUEST_CHANGES" then T.s("viewer.requesting_changes") else T.s("viewer.request_changes")
			end,
			tone = "secondary",
			w_full = narrow,
			disabled = function(): boolean
				return busy() ~= nil or empty()
			end,
			on_click = verdict("REQUEST_CHANGES"),
		}
		local approve = Button {
			function(): string
				return if busy() == "APPROVE" then T.s("viewer.approving") else T.s("viewer.approve")
			end,
			w_full = narrow,
			disabled = function(): boolean
				return busy() ~= nil
			end,
			on_click = verdict("APPROVE"),
			Icon { name = "check", size = 16 },
		}
		buttons = if narrow then { approve, changes, comment } else { comment, changes, approve }
	end
	local said_line = ui.text {
		function(): string
			local why = said:get()
			return if why then T.s("viewer.couldnt_send", { why = why }) else ""
		end,
		grow = 1,
		min_w = 0,
		wrap = true,
		text_size = "$font.size.sm",
		color = "$danger",
	}
	return ui.column {
		id = props.anchor,
		class = "github-comment-box",
		w_full = true,
		gap = "$space.3",
		TextArea { value = draft, placeholder = T.s(if reviewing then "viewer.leave_review" else "viewer.leave_comment"), name = T.s("viewer.comment"), rows = 3, max_rows = 8, w_full = true, on_submit = send },
		if narrow and reviewing
			then ui.column { w_full = true, gap = "$space.2", said_line, table.unpack(buttons) }
			else ui.row { w_full = true, gap = "$space.2", items = "center", said_line, table.unpack(buttons) },
	}
end)

local CommentBody = ui.component(function(props: {
	id: string,
	body: string,
	editing: State<string>,
	confirming: State<string>,
	draft: State<string>,
	save: (text: string) -> (),
	remove: () -> (),
}): Node
	local function cancel()
		props.editing:set("")
		props.confirming:set("")
	end
	local function save()
		local text = props.draft:peek()
		if string.match(text, "%S") == nil then
			return
		end
		props.editing:set("")
		if text ~= props.body then
			props.save(text)
		end
	end
	return ui.presence(function(): string
		if props.editing:get() == props.id then
			return "edit"
		end
		return if props.confirming:get() == props.id then "confirm" else "read"
	end, function(key: string): Node
		if key == "edit" then
			return ui.column {
				w_full = true,
				gap = "$space.2",
				TextArea { value = props.draft, name = T.s("viewer.edit_comment"), rows = 3, max_rows = 12, w_full = true, autofocus = true, on_submit = save },
				ui.row {
					w_full = true,
					gap = "$space.2",
					items = "center",
					justify = "end",
					Button { T.t("viewer.cancel"), tone = "ghost", size = "sm", on_click = cancel },
					Button {
						T.t("viewer.save"),
						size = "sm",
						disabled = function(): boolean
							return string.match(props.draft:get(), "%S") == nil
						end,
						on_click = save,
					},
				},
			}
		elseif key == "confirm" then
			return ui.column {
				w_full = true,
				gap = "$space.2",
				prose(props.body, "md"),
				ui.row {
					w_full = true,
					gap = "$space.2",
					items = "center",
					ui.text { T.t("viewer.delete_ask"), grow = 1, text_size = "$font.size.sm", color = "$text.secondary" },
					Button { T.t("viewer.cancel"), tone = "ghost", size = "sm", on_click = cancel },
					Button {
						T.t("viewer.delete"),
						label = T.s("viewer.delete_comment"),
						tone = "danger",
						size = "sm",
						on_click = function()
							cancel()
							props.remove()
						end,
					},
				},
			}
		end
		return prose(props.body, "md")
	end, { w_full = true })
end)

local ThreadBlock = ui.component(function(props: {
	t: Thread,
	wavex: any,
	gh: any,
	url: string,
	ctx: git.BlockCtx,
	replies: { { body: string, at: number } },
	me: people.Who,
	reply: (text: string, failed: (why: string) -> ()) -> (),
	resolve: (now: boolean, failed: (why: string) -> ()) -> (),
	edits: { [string]: string },
	deleted: { [string]: boolean },
	edit: (id: string, body: string) -> (),
	remove: (id: string) -> (),
}): Node
	local t = props.t
	local draft = ui.use_state("")
	local resolved = ui.use_state(t.isResolved == true)
	local editing = ui.use_state("")
	local confirming = ui.use_state("")
	local edit_draft = ui.use_state("")
	local comments: { any } = {}
	for _, c in t.comments or {} do
		if c.id and props.deleted[c.id] then
			continue
		end
		local link = c.url
		local body = (c.id and props.edits[c.id]) or c.body or ""
		local actions: { comment.Action } = {}
		if c.viewerDidAuthor and c.id then
			local id = c.id
			table.insert(actions, {
				icon = "pen",
				label = T.s("viewer.edit"),
				on_click = function()
					edit_draft:set(body)
					confirming:set("")
					editing:set(id)
				end,
			})
			table.insert(actions, {
				icon = "trash-bin-minimalistic",
				label = T.s("viewer.delete"),
				danger = true,
				on_click = function()
					editing:set("")
					confirming:set(id)
				end,
			})
		end
		if link and link ~= "" then
			table.insert(actions, {
				icon = "arrow-up-right",
				label = T.s("viewer.open_github"),
				role = "link",
				on_click = function()
					props.wavex.open_url(link)
				end,
			})
		end
		table.insert(comments, {
			author = who(c.author),
			at = epoch(c.createdAt) or os.time(),
			body = body,
			content = if c.id
				then CommentBody {
					id = c.id,
					body = body,
					editing = editing,
					confirming = confirming,
					draft = edit_draft,
					save = function(text: string)
						props.edit(c.id, text)
					end,
					remove = function()
						props.remove(c.id)
					end,
				}
				else prose(body, "md"),
			actions = actions,
		})
	end
	for _, r in props.replies do
		table.insert(comments, { author = props.me, at = r.at, body = r.body, content = prose(r.body, "md"), actions = {} })
	end
	return ui.div {
		class = "github-thread",
		w_full = true,
		Inline.Thread {
			inset = props.ctx.inset,
			joined = props.ctx.joined,
			location = `{t.path}:{t.line or t.originalLine or "?"}{if t.isOutdated then ` · {T.s("viewer.outdated")}` else ""}`,
			resolved = resolved,
			draft = draft,
			me = props.me,
			comments = comments,
			on_reply = function(text: string)
				props.reply(text, function()
					draft:set(text)
				end)
			end,
			on_resolve = function(now: boolean)
				resolved:set(now)
				props.resolve(now, function()
					resolved:set(not now)
				end)
			end,
		},
	}
end)

local function by_file(diff: string): { [string]: { lines: { git.Line }, status: string, cut: boolean } }
	local raw: { [string]: { string } } = {}
	local status: { [string]: string } = {}
	local current: { string }? = nil
	local path: string? = nil
	for line in string.gmatch(diff .. "\n", "([^\n]*)\n") do
		local named = string.match(line, "^diff %-%-git a/.- b/(.+)$")
		if named then
			path = named
			current = {}
			raw[named] = current :: { string }
			status[named] = "modified"
		elseif current and path then
			if #current == 0 and string.sub(line, 1, 2) ~= "@@" then
				if string.match(line, "^new file mode") then
					status[path] = "added"
				elseif string.match(line, "^deleted file mode") then
					status[path] = "deleted"
				elseif string.match(line, "^rename from") then
					status[path] = "renamed"
				end
			else
				table.insert(current, line)
			end
		end
	end
	local out: { [string]: { lines: { git.Line }, status: string, cut: boolean } } = {}
	for p, lines in raw do
		if lines[#lines] == "" then
			table.remove(lines)
		end
		local parsed = git.parse(lines, MAX_LINES)
		out[p] = { lines = parsed, status = status[p], cut = #lines > MAX_LINES }
	end
	return out
end

return function(wavex: any, pulls: any, care: any?): (props: { tab: any }) -> Node
	T = wavex
	Links.opener = function(url: string): boolean
		wavex.open_url(url)
		return true
	end
	Links.system = false
	Links.can_copy = false
	face_of = function(login: string): () -> string?
		local src = if #login <= 39 and string.match(login, "^%w[%w%-]*$") then `https://github.com/{login}.png?size=96` else nil
		return function(): string?
			return src
		end
	end
	local checks_open = ui.persist("github_checks_open", false)
	local method = ui.persist("github_merge_method", "squash")
	-- A review in progress, by pull request: its line comments and summary, kept across tabs and restarts.
	local drafts = ui.persist("github_review_drafts", {} :: { [string]: any })
	local function say(prefix: string): (key: string, args: { [string]: any }?) -> string
		return function(key: string, args: { [string]: any }?): string
			return wavex.s(`pr.{prefix}.{key}`, args)
		end
	end
	local me_login = ui.persist("github_me", "")

	return ui.component(function(props: { tab: any }): Node
		local data = props.tab.data or {}
		local url = data.url
		local gh = pulls
		local detail = ui.use_state(nil :: Detail?)
		local failed = ui.use_state(nil :: string?)
		local loading = ui.use_state(true)
		local version = ui.use_state(0)
		local tab = ui.use_state("summary")
		local width = ui.use_state(0)
		local scroll = ui.use_state(0)
		local page_ref = ui.ref()
		local resized_to = 0
		local settle_stop: (() -> ())? = nil
		local locale = ui.shared("wavex.locale", "en")
		local diffs = ui.use_state(nil :: { [string]: any }?)
		local diff_failed = ui.use_state(nil :: string?)
		local asked_diff = false
		local chosen = ui.use_state("")
		local open = ui.use_state({} :: { [string]: boolean })
		local folded = ui.use_state({} :: { [string]: boolean })
		local filter = ui.use_state("")
		local list_offset = ui.use_state(0)
		local pane_offset = ui.use_state(0)
		local list_frame: any = nil
		local pane_frame: any = nil
		local composing = ui.use_state("")
		local new_draft = ui.use_state("")
		local said = ui.use_state(nil :: string?)
		local delete_after = ui.use_state(true)
		local acting = ui.use_state(nil :: string?)
		local act_failed = ui.use_state(nil :: { what: string, why: string }?)
		local after_note = ui.use_state(nil :: string?)
		local pending = ui.use_state({} :: { any })
		local check_shown = ui.use_state("")
		local keys: ((e: any) -> boolean?)? = nil
		local guide_open = ui.use_state({} :: { [string]: boolean })
		local finding_busy = ui.use_state({} :: { [string]: string })
		local review_starting = ui.use_state(false)
		local review_auto = ui.use_state("off")
		local review_failed = ui.use_state(nil :: string?)
		local session = data.session
		local project_id = (function(): string?
			if type(data.project) == "string" then
				return data.project
			end
			local s = if type(session) == "string" then (wavex.sessions() or {})[session] else nil
			return if s and type(s.project) == "string" then s.project else nil
		end)()
		local reviews_of: () -> { any } = function(): { any }
			return {}
		end
		local reviews_again: () -> () = function() end
		do
			local owner, name, number = pulls.parse(url or "")
			if care and owner and number then
				reviews_of, reviews_again = care.watch_reviews(`{owner}/{name}`, number)
			end
		end
		-- The guide an agent writes for it (VERTRAG-GUIDE.md), asked of the chat's device, which holds the project.
		local guide_of: () -> any = function(): any
			return nil
		end
		local guide_again: () -> () = function() end
		do
			local owner, name, number = pulls.parse(url or "")
			if care and owner and number then
				guide_of, guide_again = care.watch_guide(`{owner}/{name}`, number, if type(session) == "string" then session else nil)
			end
		end
		local guide_starting = ui.use_state(false)
		local guide_said = ui.use_state(nil :: string?)
		-- The file J, K, N and P moved to in the guide.
		local guide_cursor = ui.use_state(nil :: string?)
		-- Set when a key moved the cursor: the guide then takes keyboard focus to that file.
		local guide_keyed = false
		local function guide_took_keys(): boolean
			local was = guide_keyed
			guide_keyed = false
			return was
		end
		-- What the guide and the keys step through now: set where the guide is drawn.
		local guide_nav: { order: { { path: string, chapter: string } }, computed: { PrGuide.Chapter }? }? = nil
		-- A line the guide asked Files to show: brought into view once and lit while it stands.
		local jump = ui.use_state(nil :: { path: string, key: string, seq: number, side: string, from: number, to: number }?)
		local jumps = 0
		local function jump_at(): { path: string, key: string, seq: number }?
			return jump:get()
		end
		local function guide_marks(path: string, key: string): string?
			local j = jump:get()
			if not j or j.path ~= path or string.sub(key, 1, 1) ~= (if j.side == "old" then "o" else "n") then
				return nil
			end
			local n = tonumber(string.sub(key, 2)) or 0
			return if n >= j.from and n <= j.to then "lit" else nil
		end
		-- The agent that writes guides, the last one chosen.
		local kept_harness = wavex.store("guide_harness", "auto")
		local harness_now = ui.use_state(kept_harness:peek())
		local guide_harness: any = {
			get = function(_self: any): string
				return harness_now:get()
			end,
			peek = function(_self: any): string
				return harness_now:peek()
			end,
			set = function(_self: any, v: string)
				harness_now:set(v)
				kept_harness:set(v)
			end,
		}
		-- The models of the two agents that write guides (the engine takes no other), asked
		-- once the guide is open; until they come, or where they don't, the menu names only the agents.
		local guide_models = ui.use_state({} :: { [string]: { { id: string, label: string } } })
		local guide_models_asked = false
		local function ask_guide_models()
			if guide_models_asked or not care then
				return
			end
			guide_models_asked = true
			for _, pair in { { "claude", "claude-code" }, { "codex", "codex" } } do
				local asked, task = pcall(wavex.models, pair[2])
				if asked and task then
					task:after(function(list: any)
						local rows: { { id: string, label: string } } = {}
						for _, m in (if type(list) == "table" then list else {}) do
							if type(m) == "table" and type(m.id) == "string" and m.id ~= "" then
								table.insert(rows, { id = m.id, label = if type(m.label) == "string" and m.label ~= "" then m.label else m.id })
							end
						end
						local now = table.clone(guide_models:peek())
						now[pair[1]] = rows
						guide_models:set(now)
					end, function() end)
				end
			end
		end
		local function guide_choices(): { PrGuide.Harness }
			local known = guide_models:get()
			local out: { PrGuide.Harness } = {
				{ value = "auto", label = T.s("pr.guide.harness.auto"), description = T.s("pr.guide.harness.auto_said") },
			}
			for _, h in { "claude", "codex" } do
				local name = T.s(`pr.guide.harness.{h}`)
				local list = known[h]
				if list and #list > 0 then
					table.insert(out, { value = h, label = name, heading = true })
					for _, m in list do
						table.insert(out, { value = `{h}/{m.id}`, label = m.label, name = T.s("pr.guide.harness.model_name", { harness = name, model = m.label }) })
					end
				else
					table.insert(out, { value = h, label = name })
				end
			end
			return out
		end
		-- What the engine last said; only a choice that differs from it is written back.
		local review_auto_known = ui.use_state(nil :: string?)
		if care and project_id then
			care.review_settings(project_id, function(s: any)
				local auto = if type(s) == "table" and type(s.auto) == "string" then s.auto else "off"
				review_auto_known:set(auto)
				review_auto:set(auto)
			end)
		end
		ui.effect(function()
			local auto = review_auto:get()
			local known = review_auto_known:peek()
			if care and project_id and known ~= nil and auto ~= known then
				review_auto_known:set(auto)
				care.set_review_settings(project_id, { auto = auto }, function(why: string)
					review_failed:set(why)
					review_auto_known:set(known)
					review_auto:set(known)
				end)
			end
		end)
		local function busy_on(id: string, what: string?)
			local now = table.clone(finding_busy:peek())
			now[id] = what
			finding_busy:set(now)
		end
		local function latest_review(): any
			return reviews_of()[1]
		end
		local finding_actions: PrFindings.Actions
		finding_actions = {
			busy = function(id: string): string?
				return finding_busy:get()[id]
			end,
			on_send = function(f: any)
				local r = latest_review()
				if not (care and r) then
					return
				end
				busy_on(f.id, "send")
				care.send(r.id, { f.id }, session, function()
					busy_on(f.id, nil)
					reviews_again()
				end, function(why: string)
					busy_on(f.id, nil)
					review_failed:set(why)
				end)
			end,
			on_post = function(f: any)
				local d = detail:peek()
				if not d or not f.line then
					return
				end
				busy_on(f.id, "post")
				local text = `**{f.title}**\n\n{f.body or ""}`
				if f.suggestion and f.suggestion ~= "" then
					text ..= `\n\n\`\`\`suggestion\n{f.suggestion}\n\`\`\``
				end
				gh.line_comment(url, { path = f.file, line = f.line, side = if f.side == "old" then "LEFT" else "RIGHT", commit = d.headRefOid or "" }, text):after(function()
					busy_on(f.id, nil)
					refresh()
				end, function(why: any)
					busy_on(f.id, nil)
					review_failed:set(T.s("pr.findings.post_failed", { why = reason(why) }))
				end)
			end,
			on_dismiss = function(f: any, why: string)
				local r = latest_review()
				if not (care and r) then
					return
				end
				busy_on(f.id, "dismiss")
				care.triage(r.id, f.id, "irrelevant", if string.match(why, "%S") then why else nil, function()
					busy_on(f.id, nil)
					reviews_again()
				end, function(e: string)
					busy_on(f.id, nil)
					review_failed:set(e)
				end)
			end,
			on_reopen = function(f: any)
				local r = latest_review()
				if not (care and r) then
					return
				end
				busy_on(f.id, "reopen")
				care.triage(r.id, f.id, "open", nil, function()
					busy_on(f.id, nil)
					reviews_again()
				end, function(e: string)
					busy_on(f.id, nil)
					review_failed:set(e)
				end)
			end,
			on_show = function(f: any)
				chosen:set(f.file)
				open:set({ [f.file] = true })
				tab:set("code")
			end,
		}
		local function agent_review(d: Detail): Node
			return ui.show(function(): boolean
				return care ~= nil and care.available()
			end, ui.column {
				w_full = true,
				gap = "$space.2",
				PrFindings.Panel {
					id = "github-pr-findings",
					reviews = reviews_of,
					say = say("findings"),
					actions = finding_actions,
					render = function(text: string): Node
						return prose(text, "sm")
					end,
					on_start = function()
						local owner, name, number = pulls.parse(url or "")
						if not (care and owner and number) or review_starting:peek() then
							return
						end
						review_starting:set(true)
						review_failed:set(nil)
						care.start_review({ kind = "pr", repo = `{owner}/{name}`, number = number }, project_id, function()
							review_starting:set(false)
							reviews_again()
						end, function(why: string)
							review_starting:set(false)
							review_failed:set(why)
						end)
					end,
					on_cancel = function(r: any)
						if care then
							care.cancel_review(r.id, reviews_again, function(why: string)
								review_failed:set(why)
							end)
						end
					end,
					on_send_high = function(list: { any })
						local r = latest_review()
						if not (care and r) then
							return
						end
						local ids: { string } = {}
						for _, f in list do
							table.insert(ids, f.id)
							busy_on(f.id, "send")
						end
						care.send(r.id, ids, session, function()
							for _, id in ids do
								busy_on(id, nil)
							end
							reviews_again()
						end, function(why: string)
							for _, id in ids do
								busy_on(id, nil)
							end
							review_failed:set(why)
						end)
					end,
					starting = function(): boolean
						return review_starting:get()
					end,
					auto = if project_id then review_auto else nil,
					ago = function(ms: number): string
						return ago(ms // 1000)
					end,
				},
				ui.show(function(): boolean
					return review_failed:get() ~= nil
				end, ui.text {
					function(): string
						return review_failed:get() or ""
					end,
					wrap = true,
					text_size = "$font.size.sm",
					color = "$wavex.tone.danger.ink",
				}),
			})
		end
		local viewed_local = ui.use_state({} :: { [string]: boolean })
		local range = ui.use_state(nil :: { from: number, to: number }?)
		local range_diff = ui.use_state(nil :: { [string]: any }?)
		local range_failed = ui.use_state(nil :: string?)
		local review_open = ui.use_state(false)
		local review_event = ui.use_state("COMMENT")
		local review_busy = ui.use_state(false)
		local review_said = ui.use_state(nil :: string?)
		local review_body = ui.use_state(((drafts:peek() or {})[url or ""] or {}).body or "")
		local function review_list(): { any }
			local mine = (drafts:get() or {})[url or ""]
			return (mine and mine.comments) or {}
		end
		local function put_review(comments: { any }?, body: string?)
			if type(url) ~= "string" then
				return
			end
			local all = table.clone(drafts:peek() or {})
			local mine = table.clone(all[url] or {})
			if comments then
				mine.comments = comments
			end
			if body then
				mine.body = body
			end
			all[url] = if #(mine.comments or {}) == 0 and string.match(mine.body or "", "%S") == nil then nil else mine
			drafts:set(all)
		end
		ui.effect(function()
			local body = review_body:get()
			local mine = (drafts:peek() or {})[url or ""]
			if ((mine and mine.body) or "") ~= body then
				put_review(nil, body)
			end
		end)
		local function is_viewed(path: string): boolean
			local mine = viewed_local:get()[path]
			if mine ~= nil then
				return mine
			end
			local d = detail:get()
			for _, f in (d and d.files) or {} do
				if f.path == path then
					return (f :: any).viewed == true
				end
			end
			return false
		end
		local check_logs = ui.use_state({} :: { [string]: any })
		local sent = 0
		local function me(): people.Who
			local d = detail:peek()
			local login = (d and d.viewerLogin) or me_login:peek()
			if login and login ~= "" then
				return who({ login = login })
			end
			return { id = "you", name = T.s("people.you"), unknown = true }
		end
		local function learn(reply: any)
			local by = type(reply) == "table" and ((reply.author and reply.author.login) or (reply.user and reply.user.login)) or nil
			if type(by) == "string" and by ~= "" and by ~= me_login:peek() then
				me_login:set(by)
			end
		end
		local function hold(entry: any): number
			sent += 1
			entry.seq = sent
			entry.at = os.time()
			local list = table.clone(pending:peek())
			table.insert(list, entry)
			pending:set(list)
			return sent
		end
		local function release(keep: (entry: any) -> boolean)
			local list: { any } = {}
			for _, e in pending:peek() do
				if keep(e) then
					table.insert(list, e)
				end
			end
			if #list ~= #pending:peek() then
				pending:set(list)
			end
		end

		local function load(refresh: boolean)
			if type(url) ~= "string" then
				failed:set(T.s("viewer.no_pr"))
				loading:set(false)
				return
			end
			loading:set(true)
			local upto = sent
			gh.pr(url, refresh, function(kept: Detail)
				if not detail:peek() then
					detail:set(kept)
					version:set(version:peek() + 1)
				end
			end):after(function(d: Detail)
				release(function(e: any): boolean
					return e.seq > upto
				end)
				failed:set(nil)
				loading:set(false)
				local before = detail:peek()
				if before and ui.json.encode(before) == ui.json.encode(d) then
					return
				end
				detail:set(d)
				version:set(version:peek() + 1)
			end, function(err: any)
				failed:set(reason(err))
				loading:set(false)
			end)
		end
		local function refresh()
			load(true)
		end
		local function act(what: string, task: any, done: ((value: any) -> ())?)
			if acting:peek() then
				return
			end
			acting:set(what)
			act_failed:set(nil)
			after_note:set(nil)
			task:after(function(value: any)
				if done then
					done(value)
				end
				acting:set(nil)
				load(true)
			end, function(why: any)
				acting:set(nil)
				act_failed:set({ what = what, why = reason(why) })
			end)
		end
		load(false)

		local function send(entry: any, ask: any, failed_with: (why: string) -> ())
			local n = hold(entry)
			ask:after(function(reply: any)
				learn(reply)
				refresh()
			end, function(err: any)
				release(function(e: any): boolean
					return e.seq ~= n
				end)
				failed_with(reason(err))
			end)
		end
		local function comment_on_pr(body: string, failed_with: (why: string) -> ())
			send({ kind = "comment", body = body }, gh.comment(url, body), failed_with)
		end

		local function load_diff()
			local d = detail:peek()
			if asked_diff or not d then
				return
			end
			asked_diff = true
			diff_failed:set(nil)
			gh.diff(url, { head = d.headRefOid, base = d.baseRefOid }):after(function(text: any)
				diffs:set(by_file(if type(text) == "string" then text else ""))
			end, function(err: any)
				asked_diff = false
				diff_failed:set(reason(err))
			end)
		end
		ui.effect(function()
			local t = tab:get()
			if (t == "code" or t == "guide") and detail:get() then
				load_diff()
			end
		end)

		local function current(): { [string]: any }?
			return if range:get() then range_diff:get() else diffs:get()
		end
		local function current_failed(): string?
			return if range:get() then range_failed:get() else diff_failed:get()
		end

		local function load_range()
			local d = detail:peek()
			local r = range:peek()
			if not d or not r then
				return
			end
			local list = (d :: any).commits or {}
			local to = list[r.to]
			local before = if r.from > 1 then list[r.from - 1] else nil
			local from_oid = if before then before.oid else d.baseRefOid
			if not to or not from_oid then
				return
			end
			range_diff:set(nil)
			range_failed:set(nil)
			gh.compare(url, from_oid, to.oid):after(function(text: any)
				if range:peek() == r then
					range_diff:set(by_file(if type(text) == "string" then text else ""))
				end
			end, function(err: any)
				if range:peek() == r then
					range_failed:set(reason(err))
				end
			end)
		end

		local function files_of(d: Detail): { Changes.File }
			local out: { Changes.File } = {}
			if range:peek() then
				local known = range_diff:peek() or {}
				local order: { string } = {}
				local listed: { [string]: boolean } = {}
				for _, f in d.files or {} do
					if known[f.path] then
						table.insert(order, f.path)
						listed[f.path] = true
					end
				end
				for path in known do
					if not listed[path] then
						table.insert(order, path)
					end
				end
				for _, path in order do
					local add, del = 0, 0
					for _, l in known[path].lines do
						add += if l.kind == "+" then 1 else 0
						del += if l.kind == "-" then 1 else 0
					end
					table.insert(out, Changes.file(path, known[path].status, add, del))
				end
				return out
			end
			local known = diffs:peek() or {}
			for _, f in d.files or {} do
				local seen = known[f.path]
				table.insert(out, Changes.file(f.path, f.status or (if seen then seen.status else "modified"), f.additions or 0, f.deletions or 0))
			end
			return out
		end

		local function open_file(path: string)
			local d = detail:peek()
			local gone = false
			for _, f in (d and d.files) or {} do
				gone = gone or (f.path == path and f.status == "deleted")
			end
			local link = gh.file_url(url, path, d and (if gone then d.baseRefOid else d.headRefOid))
			if link then
				wavex.open_url(link)
			end
		end

		local function blocks_under(path: string, key: string): { git.Block }?
			local out: { git.Block } = {}
			local d = detail:get()
			for _, t in (d and d.reviewThreads) or {} do
				if t.path == path and t.line then
					local side = if string.upper(t.diffSide or "RIGHT") == "LEFT" then "o" else "n"
					if `{side}{t.line}` == key then
						local replies: { any } = {}
						local edits: { [string]: string } = {}
						local deleted: { [string]: boolean } = {}
						local mine: { [string]: boolean } = {}
						for _, c in t.comments or {} do
							if c.id then
								mine[c.id] = true
							end
						end
						local moved = {}
						for _, e in pending:get() do
							if e.kind == "reply" and e.thread == t.id then
								table.insert(replies, e)
							elseif e.kind == "edit" and mine[e.id] then
								edits[e.id] = e.body
								table.insert(moved, e.seq)
							elseif e.kind == "delete" and mine[e.id] then
								deleted[e.id] = true
								table.insert(moved, e.seq)
							end
						end
						local left = #replies
						for _, c in t.comments or {} do
							left += if c.id and deleted[c.id] then 0 else 1
						end
						if left == 0 then
							continue
						end
						table.insert(out, {
							kind = `thread:{t.id}:{#(t.comments or {})}:{#replies}:{table.concat(moved, ".")}:{t.isResolved == true}`,
							build = function(ctx: git.BlockCtx): Node
								return ThreadBlock {
									t = t,
									wavex = wavex,
									gh = gh,
									url = url,
									ctx = ctx,
									replies = replies,
									me = me(),
									reply = function(text: string, undo: (why: string) -> ())
										said:set(nil)
										send({ kind = "reply", thread = t.id, body = text }, gh.reply(url, t.id, text), function(why: string)
											undo(why)
											said:set(why)
										end)
									end,
									edits = edits,
									deleted = deleted,
									edit = function(id: string, body: string)
										said:set(nil)
										send({ kind = "edit", id = id, body = body }, gh.edit(id, body, true), function(why: string)
											said:set(why)
										end)
									end,
									remove = function(id: string)
										said:set(nil)
										send({ kind = "delete", id = id }, gh.delete(id, true), function(why: string)
											said:set(why)
										end)
									end,
									resolve = function(now: boolean, undo: (why: string) -> ())
										said:set(nil)
										gh.resolve(url, t.id, now):after(function()
											refresh()
										end, function(err: any)
											undo(reason(err))
											said:set(reason(err))
										end)
									end,
								}
							end,
						})
					end
				end
			end
			for _, e in pending:get() do
				if e.kind == "thread" and e.path == path and e.key == key then
					local author, at, body = me(), e.at, e.body
					table.insert(out, {
						kind = `pending:{e.seq}`,
						build = function(ctx: git.BlockCtx): Node
							return ui.div {
								class = "github-thread",
								w_full = true,
								Inline.InlineBlock {
									inset = ctx.inset,
									joined = ctx.joined,
									ui.row { w_full = true, min_w = 0, comment.Location(e.where) },
									comment.CommentCard { author = author, at = at, body = body, content = prose(body, "md"), actions = {} },
								},
							}
						end,
					})
				end
			end
			do
				local r = latest_review()
				for _, f in (r and r.findings) or {} do
					local side = if f.side == "old" then "o" else "n"
					if f.state == "open" and f.file == path and f.line and `{side}{f.line}` == key then
						table.insert(out, {
							kind = `finding:{f.id}`,
							build = function(ctx: git.BlockCtx): Node
								return ui.div {
									class = "github-finding",
									w_full = true,
									PrFindings.Inline { f = f, say = say("findings"), actions = finding_actions, inset = ctx.inset, joined = ctx.joined, render = function(text: string): Node
										return prose(text, "sm")
									end },
								}
							end,
						})
					end
				end
			end
			for i, r in review_list() do
				if r.path == path and r.key == key then
					local body = r.body
					table.insert(out, {
						kind = `review:{i}:{r.at}`,
						build = function(ctx: git.BlockCtx): Node
							return ui.div {
								class = "github-review-pending",
								w_full = true,
								Inline.InlineBlock {
									inset = ctx.inset,
									joined = ctx.joined,
									ui.row {
										w_full = true,
										min_w = 0,
										gap = "$space.2",
										items = "center",
										comment.Location(r.where),
										Badge.Badge { T.s("pr.review.pending"), size = "sm" },
									},
									comment.CommentCard {
										author = me(),
										at = r.at,
										body = body,
										content = prose(body, "md"),
										actions = {
											{
												icon = "trash-bin-minimalistic",
												label = T.s("pr.review.remove"),
												danger = true,
												on_click = function()
													local list: { any } = {}
													for j, other in review_list() do
														if j ~= i then
															table.insert(list, other)
														end
													end
													put_review(list)
												end,
											},
										},
									},
								},
							}
						end,
					})
				end
			end
			local at = `{path}|{key}`
			if composing:get() == at then
				local number = tonumber(string.sub(key, 2)) :: number
				local side = if string.sub(key, 1, 1) == "o" then "LEFT" else "RIGHT"
				table.insert(out, {
					kind = "composer",
					build = function(ctx: git.BlockCtx): Node
						return ui.div {
							class = "github-writer",
							w_full = true,
							PrReview.LineComposer {
								inset = ctx.inset,
								joined = ctx.joined,
								reveal = ctx.reveal,
								location = `{path}:{number}{if side == "LEFT" then T.s("pr.review.old_side") else ""}`,
								value = new_draft,
								say = say("review"),
								reviewing = function(): boolean
									return #review_list() > 0
								end,
								on_add = function(text: string)
									composing:set("")
									new_draft:set("")
									local list = table.clone(review_list())
									table.insert(list, { path = path, key = key, line = number, side = side, body = text, where = `{path}:{number}`, at = os.time() })
									put_review(list)
								end,
								on_now = function(text: string)
									composing:set("")
									new_draft:set("")
									said:set(nil)
									local now = detail:peek()
									local ask = gh.line_comment(url, { path = path, line = number, side = side, commit = (now and now.headRefOid) or "" }, text)
									send({ kind = "thread", path = path, key = key, where = `{path}:{number}`, body = text }, ask, function(why: string)
										new_draft:set(text)
										composing:set(at)
										said:set(why)
									end)
								end,
								on_cancel = function()
									composing:set("")
									new_draft:set("")
								end,
							},
						}
					end,
				})
			end
			return if #out > 0 then out else nil
		end

		local function lines_of(f: Changes.File): { git.Line }?
			local known = current()
			local entry = known and known[f.path]
			return if entry then entry.lines else nil
		end

		local function diff_state(f: Changes.File): string
			if current_failed() then
				return "failed"
			end
			local known = current()
			if not known then
				return "loading"
			end
			local entry = known[f.path]
			if not entry or #entry.lines == 0 then
				return "empty"
			end
			return if entry.cut then "cut" else "ready"
		end
		local function has_foot(f: Changes.File): boolean
			return diff_state(f) ~= "ready"
		end
		local function retry_diff()
			if range:peek() then
				load_range()
			else
				load_diff()
			end
		end
		local function foot(f: Changes.File): Node
			return ui.switch(function(): string
				return diff_state(f)
			end, {
				loading = ui.row { gap = "$space.2", items = "center", progress.ProgressRing { size = 14, tone = "neutral", label = T.s("viewer.loading") }, ui.text { T.t("viewer.code.loading"), text_size = "$font.size.sm", color = "$text.tertiary" } },
				failed = ui.row {
					gap = "$space.2",
					items = "center",
					ui.text {
						function(): string
							return T.s("pr.diff.failed", { why = current_failed() or "" })
						end,
						text_size = "$font.size.sm",
						color = "$danger",
						wrap = true,
						shrink = 1,
						min_w = 0,
					},
					Button { T.t("viewer.try_again"), tone = "ghost", size = "sm", on_click = retry_diff },
				},
				empty = ui.row { gap = "$space.3", items = "center", ui.text { T.t("viewer.code.empty"), text_size = "$font.size.sm", color = "$text.tertiary" }, nil },
				cut = ui.row { gap = "$space.3", items = "center", ui.text { T.s("viewer.code.cut", { n = Changes.count(MAX_LINES) }), text_size = "$font.size.sm", color = "$text.tertiary" } },
				ready = ui.div {},
			} :: any)
		end

		local function file_link(path: string): Node
			return IconButton {
				icon = "arrow-up-right",
				label = T.s("viewer.code.open_file", { path = path }),
				role = "link",
				size = "sm",
				tone = "quiet",
				on_click = function()
					open_file(path)
				end,
			}
		end

		local function failure(): Node
			return ui.show(function(): boolean
				return said:get() ~= nil
			end, banner.Callout {
				tone = "danger",
				title = T.s("viewer.code.send_failed"),
				body = function(): string
					return said:get() or ""
				end,
				on_dismiss = function()
					said:set(nil)
				end,
			})
		end

		-- Marks a file reviewed (and GitHub's "viewed" with it), or not; a reviewed file folds and the next one opens.
		local function set_viewed(path: string, on: boolean, files: { Changes.File }, split: boolean)
			local mine = table.clone(viewed_local:peek())
			mine[path] = on
			viewed_local:set(mine)
			local d = detail:peek()
			if d and d.id and not range:peek() then
				gh.viewed(d.id, path, on):after(function() end, function(why: any)
					local back = table.clone(viewed_local:peek())
					back[path] = not on
					viewed_local:set(back)
					said:set(T.s("pr.diff.viewed_failed", { why = reason(why) }))
				end)
			end
			if not on then
				return
			end
			local next_path: string? = nil
			local passed = false
			for _, f in files do
				if passed and not is_viewed(f.path) then
					next_path = f.path
					break
				end
				passed = passed or f.path == path
			end
			if split then
				if next_path then
					chosen:set(next_path)
					pane_offset:set(0)
				end
			else
				local now = table.clone(open:peek())
				now[path] = nil
				if next_path then
					now[next_path] = true
				end
				open:set(now)
			end
		end

		local function reviewed_box(f: Changes.File, files: { Changes.File }, split: boolean): Node
			return ui.div {
				shrink = 0,
				pl = "$space.1",
				Checkbox {
					value = function(): boolean
						return is_viewed(f.path)
					end,
					name = T.s("pr.diff.reviewed_file", { path = f.path }),
					bare = true,
					on_change = function(on: boolean)
						set_viewed(f.path, on, files, split)
					end,
				},
			}
		end

		-- Moves to the next or previous file, or to the next or previous file with comments.
		local function step(files: { Changes.File }, by: number, commented: boolean, split: boolean)
			if #files == 0 then
				return
			end
			local d = detail:peek()
			local talked: { [string]: boolean } = {}
			for _, t in (d and d.reviewThreads) or {} do
				talked[t.path] = true
			end
			for _, r in review_list() do
				talked[r.path] = true
			end
			local here = 0
			local current_path = chosen:peek()
			if not split then
				for path, on in open:peek() do
					if on then
						current_path = path
					end
				end
			end
			for i, f in files do
				if f.path == current_path then
					here = i
				end
			end
			local i = here
			for _ = 1, #files do
				i += by
				if i < 1 or i > #files then
					return
				end
				if not commented or talked[files[i].path] then
					break
				end
			end
			if commented and not talked[files[i].path] then
				return
			end
			local path = files[i].path
			if split then
				chosen:set(path)
				pane_offset:set(0)
			else
				open:set({ [path] = true })
			end
		end
		keys = function(e: any): boolean?
			if e.cmd or e.ctrl or e.alt then
				return nil
			end
			-- In the guide: J and K to the next and previous file, N and P to the next and previous chapter.
			if tab:peek() == "guide" then
				local k = string.lower(e.key or "")
				local nav = guide_nav
				if not nav or not (k == "j" or k == "k" or k == "n" or k == "p") then
					return nil
				end
				local to = PrGuide.step(nav.order, guide_cursor:peek(), if k == "j" or k == "n" then 1 else -1, k == "n" or k == "p")
				if to then
					if nav.computed then
						PrGuide.open_for(nav.computed, guide_open, to)
					end
					guide_keyed = true
					guide_cursor:set(to)
				end
				return true
			end
			if tab:peek() ~= "code" then
				return nil
			end
			local d = detail:peek()
			if not d then
				return nil
			end
			local files = files_of(d)
			local split = width:peek() >= SPLIT
			local k = string.lower(e.key or "")
			if k == "j" or k == "k" then
				step(files, if k == "j" then 1 else -1, false, split)
				return true
			elseif k == "n" or k == "p" then
				step(files, if k == "n" then 1 else -1, true, split)
				return true
			end
			return nil
		end

		local function finish_review(d: Detail): Node
			return ui.show(function(): boolean
				return #review_list() > 0
			end, PrReview.Finish {
				id = "github-pr-finish",
				count = function(): number
					return #review_list()
				end,
				body = review_body,
				event = review_event,
				verdicts = not d.viewerDidAuthor,
				busy = function(): boolean
					return review_busy:get()
				end,
				said = function(): string?
					return review_said:get()
				end,
				say = say("review"),
				open = review_open,
				on_submit = function(event: string, body: string)
					if review_busy:peek() then
						return
					end
					local threads: { any } = {}
					for _, r in review_list() do
						table.insert(threads, { path = r.path, line = r.line, side = r.side, body = r.body })
					end
					review_busy:set(true)
					review_said:set(nil)
					gh.submit_review(d.id or "", event, body, threads):after(function()
						review_busy:set(false)
						review_open:set(false)
						review_body:set("")
						put_review({}, "")
						load(true)
					end, function(why: any)
						review_busy:set(false)
						review_said:set(T.s("pr.review.couldnt", { why = reason(why) }))
					end)
				end,
				on_discard = function()
					review_open:set(false)
					review_body:set("")
					put_review({}, "")
				end,
			})
		end

		local function toolbar(d: Detail, files: { Changes.File }, narrow: boolean): Node
			local commits = (d :: any).commits or {}
			local r = range:peek()
			local range_text = if r
				then (if r.from == r.to then T.s("pr.diff.one_commit", { short = (commits[r.from] or {}).short or "" }) else T.s("pr.diff.commits_range", { from = r.from, to = r.to, total = #commits }))
				else T.s("pr.diff.all_commits", { n = #commits })
			local parts: { Node } = {
				ui.text {
					function(): string
						local n = 0
						for _, f in files do
							n += if is_viewed(f.path) then 1 else 0
						end
						return T.s("pr.diff.reviewed_count", { n = n, total = #files })
					end,
					id = "github-pr-reviewed",
					tabular = true,
					text_size = "$font.size.sm",
					color = "$text.secondary",
					shrink = 0,
				},
				ui.text { "·", text_size = "$font.size.sm", color = "$text.tertiary", aria_hidden = true },
				Button {
					range_text,
					id = "github-pr-range",
					tone = "ghost",
					size = "xs",
					label = T.s("pr.diff.choose_range", { now = range_text }),
					on_click = function()
						tab:set("commits")
					end,
				},
			}
			if r then
				table.insert(parts, Button {
					T.s("pr.diff.show_all"),
					tone = "ghost",
					size = "xs",
					on_click = function()
						range:set(nil)
						range_diff:set(nil)
					end,
				})
			end
			table.insert(parts, ui.div { grow = 1 })
			if not narrow then
				table.insert(parts, ui.row {
					gap = "$space.1",
					items = "center",
					shrink = 0,
					aria_hidden = true,
					Kbd { keys = "J", look = "plain", size = "sm", tone = "quiet" },
					Kbd { keys = "K", look = "plain", size = "sm", tone = "quiet" },
					ui.text { T.s("pr.diff.keys_files"), text_size = "$font.size.xs", color = "$text.tertiary" },
					ui.div { w = "$space.2" },
					Kbd { keys = "N", look = "plain", size = "sm", tone = "quiet" },
					Kbd { keys = "P", look = "plain", size = "sm", tone = "quiet" },
					ui.text { T.s("pr.diff.keys_comments"), text_size = "$font.size.xs", color = "$text.tertiary" },
				})
			end
			return ui.row { id = "github-pr-diff-bar", w_full = true, gap = "$space.2", items = "center", flex_wrap = narrow, table.unpack(parts) }
		end

		local function code(d: Detail, split: boolean): Node
			local files = files_of(d)
			if #files == 0 and not range:peek() then
				return EmptyState { icon = "document", title = T.s("viewer.code.no_files_title"), body = T.s("viewer.code.no_files_body"), size = "sm", fill = true }
			end
			if #files > 0 and (chosen:peek() == "" or not table.find((function(): { string }
				local paths: { string } = {}
				for _, f in files do
					table.insert(paths, f.path)
				end
				return paths
			end)(), chosen:peek())) then
				chosen:set(files[1].path)
				if not split then
					open:set({ [files[1].path] = true })
				end
			end
			local after = blocks_under
			local function on_comment(path: string, key: string)
				if range:peek() then
					said:set(T.s("pr.diff.comment_on_all"))
					return
				end
				composing:set(`{path}|{key}`)
			end
			local function box(f: Changes.File): Node
				return reviewed_box(f, files, split)
			end
			local head = ui.column { w_full = true, gap = "$space.3", toolbar(d, files, not split), finish_review(d) }
			if #files == 0 then
				return ui.column { id = "github-pr-code", w_full = true, gap = "$space.3", head, ui.column { w_full = true, px = "$space.3", py = "$space.3", foot(Changes.file("", "modified", 0, 0)) } }
			end
			if not split then
				return ui.column {
					id = "github-pr-code",
					w_full = true,
					grow = 1,
					min_h = 0,
					gap = "$space.3",
					head,
					failure(),
					Changes.panel {
						files = files,
						filter = filter,
						narrow = true,
						marks = guide_marks,
						at = jump_at,
						folded = folded,
						open = open,
						box = box,
						lines = lines_of,
						foot = foot,
						foot_when = has_foot,
						after = after,
						on_comment = on_comment,
						reveal = {
							offset = list_offset,
							frame = function()
								return list_frame
							end,
						},
						offset = list_offset,
						on_frame = function(el)
							list_frame = el
						end,
						row_class = "github-file",
					},
				}
			end
			local by_path: { [string]: Changes.File } = {}
			for _, f in files do
				by_path[f.path] = f
			end
			local diff = ui.presence(function(): string
				return chosen:get()
			end, function(path: string): Node
				local f = by_path[path] or files[1]
				return git.frame {
					fill = true,
					git.diff_head(
						{ path = f.path, status = f.status, add = f.add, del = f.del },
						ui.row {
							gap = "$space.2",
							items = "center",
							Checkbox {
								value = function(): boolean
									return is_viewed(f.path)
								end,
								label = T.s("pr.diff.reviewed"),
								name = T.s("pr.diff.reviewed_file", { path = f.path }),
								on_change = function(on: boolean)
									set_viewed(f.path, on, files, true)
								end,
							},
							file_link(f.path),
						}
					),
					git.rule(),
					ui.presence(function(): string
						local known = current()
						if current_failed() or not known then
							return "waiting"
						end
						local entry = known[f.path]
						return if entry and #entry.lines > 0 then "ready" else "waiting"
					end, function(key: string): Node
						if key == "waiting" then
							return ui.column { w_full = true, px = "$space.3", py = "$space.3", foot(f) }
						end
						return Changes.list {
							id = "github-pr-diff",
							marks = guide_marks,
							at = jump_at,
							files = { f },
							bare = true,
							columns = 2,
							lines = lines_of,
							foot = foot,
							foot_when = has_foot,
							after = after,
							on_comment = on_comment,
							reveal = {
								offset = pane_offset,
								frame = function()
									return pane_frame
								end,
							},
							offset = pane_offset,
							on_frame = function(el)
								pane_frame = el
							end,
						}
					end, { w_full = true, grow = 1, min_h = 0 }),
				}
			end, { w_full = true, h_full = true, enter = { opacity = { 0, 1 }, duration = 100 }, exit = { opacity = 0, duration = 50 }, mode = "wait" })
			return ui.column {
				id = "github-pr-code",
				w_full = true,
				grow = 1,
				min_h = 0,
				gap = "$space.3",
				head,
				failure(),
				ui.row {
					w_full = true,
					grow = 1,
					min_h = 0,
					gap = "$space.4",
					items = "stretch",
					ui.column {
						w = ui.raw(300, "the gallery's file list beside a diff"),
						shrink = 0,
						min_h = 0,
						Changes.panel {
							files = files,
							filter = filter,
							folded = folded,
							chosen = chosen,
							box = box,
							on_choose = function(f: Changes.File)
								chosen:set(f.path)
								pane_offset:set(0)
							end,
							offset = list_offset,
							row_class = "github-file",
						},
					},
					ui.column { grow = 1, min_w = 0, min_h = 0, diff },
				},
			}
		end

		local function pick_commit(i: number, extend: boolean)
			local r = range:peek()
			local next_range = if extend and r then { from = math.min(r.from, i), to = math.max(r.to, i) } else { from = i, to = i }
			range:set(next_range)
			load_range()
		end

		local function commits_tab(d: Detail): Node
			local list = (d :: any).commits or {}
			if #list == 0 then
				return EmptyState { icon = "git-commit", title = T.s("pr.commits.none_title"), body = T.s("pr.commits.none_body"), size = "sm" }
			end
			local rows: { Node } = {}
			for i, c in list do
				local when = ago(epoch(c.at))
				table.insert(rows, Settings.Row {
					label = c.headline,
					description = T.s("pr.commits.row", { short = c.short or "", who = c.author or T.s("people.someone"), when = when }),
					control = ui.row {
						gap = "$space.2",
						items = "center",
						Badge.DiffStat { added = c.additions or 0, removed = c.deletions or 0 },
						Checkbox {
							value = function(): boolean
								local r = range:get()
								return r ~= nil and i >= r.from and i <= r.to
							end,
							name = T.s("pr.commits.pick", { headline = c.headline }),
							bare = true,
							on_change = function(on: boolean)
								local r = range:peek()
								if on then
									pick_commit(i, r ~= nil)
								elseif r and r.from == r.to then
									range:set(nil)
									range_diff:set(nil)
								elseif r then
									range:set(if i == r.from then { from = r.from + 1, to = r.to } elseif i == r.to then { from = r.from, to = r.to - 1 } else { from = r.from, to = i - 1 })
									load_range()
								end
							end,
						},
					},
				})
			end
			return ui.column {
				id = "github-pr-commits",
				w_full = true,
				gap = "$space.3",
				ui.row {
					w_full = true,
					gap = "$space.2",
					items = "center",
					ui.text {
						function(): string
							local r = range:get()
							return if r then T.s("pr.commits.picked", { from = r.from, to = r.to, total = #list }) else T.s("pr.commits.hint")
						end,
						grow = 1,
						min_w = 0,
						wrap = true,
						text_size = "$font.size.sm",
						color = "$text.secondary",
					},
					ui.show(function(): boolean
						return range:get() ~= nil
					end, Button {
						T.s("pr.commits.show"),
						size = "sm",
						on_click = function()
							tab:set("code")
						end,
					}),
					ui.show(function(): boolean
						return range:get() ~= nil
					end, Button {
						T.s("pr.commits.clear"),
						tone = "ghost",
						size = "sm",
						on_click = function()
							range:set(nil)
							range_diff:set(nil)
						end,
					}),
				},
				Settings.Group(rows :: any),
			}
		end
		local guide_worked: (d: Detail, chapters: { PrGuide.Chapter }, narrow: boolean, page: Inline.Reveal) -> Node
		local function guide_tab(d: Detail, narrow: boolean): Node
			local files: { PrGuide.File } = {}
			for _, f in d.files or {} do
				table.insert(files, { path = f.path, status = f.status, add = f.additions, del = f.deletions })
			end
			local commits: { PrGuide.Commit } = {}
			for _, c in (d :: any).commits or {} do
				table.insert(commits, { headline = c.headline, short = c.short })
			end
			if #files == 0 then
				return EmptyState { icon = "document", title = T.s("viewer.code.no_files_title"), body = T.s("viewer.code.no_files_body"), size = "sm" }
			end
			local chapters = PrGuide.chapters(files, commits, say("guide"))
			local page: Inline.Reveal = { offset = scroll, frame = page_ref }
			ask_guide_models()
			local owner, name, number = pulls.parse(url or "")
			local repo = if owner then `{owner}/{name}` else nil
			local chat = if type(session) == "string" then session else nil
			-- The latest guide as the device said it; a failed watch reads as none.
			local function latest(): PrGuide.Written?
				local v = guide_of()
				return if type(v) == "table" and type(v.state) == "string" then v else nil
			end
			local function status(): string
				return PrGuide.status(latest(), d.headRefOid)
			end
			local function shown(): PrGuide.Written?
				return PrGuide.readable(latest())
			end
			-- A button only where the chat's device writes guides and the pull request is a project's here.
			local writes = care ~= nil and repo ~= nil and number ~= nil and project_id ~= nil
			local function write()
				if not (care and repo and number) or guide_starting:peek() then
					return
				end
				local h = guide_harness:peek()
				local harness, model = string.match(h, "^(%a+)/(.+)$")
				guide_starting:set(true)
				guide_said:set(nil)
				care.start_guide({ repo = repo, number = number, project_id = project_id, chat_id = chat, harness = harness or (if h ~= "auto" then h else nil), model = model }, function()
					guide_starting:set(false)
					guide_again()
				end, function(why: string)
					guide_starting:set(false)
					guide_said:set(why)
				end)
			end
			local function stop()
				if care and repo and number then
					care.cancel_guide(repo, number, chat, guide_again, function(why: string)
						guide_said:set(why)
					end)
				end
			end
			local function jump_to(path: string, line: PrGuide.WrittenLine?)
				jumps += 1
				chosen:set(path)
				open:set({ [path] = true })
				pane_offset:set(0)
				jump:set(if line
					then { path = path, key = `{if line.side == "old" then "o" else "n"}{line.start}`, seq = jumps, side = line.side, from = line.start, to = line["end"] }
					else nil)
				tab:set("code")
			end
			local bar = PrGuide.Bar {
				id = "github-pr-guide-bar",
				say = say("guide"),
				status = status,
				source = T.s("pr.guide.source"),
				chapters = function(): number
					local w = shown()
					return if w then #(w.chapters or {}) else #chapters
				end,
				written = function(): string
					local w = shown()
					local h = if w and type(w.harness) == "string" then w.harness else ""
					local who = if h == "claude" or h == "codex" then T.s(`pr.guide.harness.{h}`) else h
					local when = if w and w.finished_at then ago(w.finished_at // 1000) else ""
					return T.s(if who ~= "" then "pr.guide.written_by" else "pr.guide.written", { who = who, when = when })
				end,
				started = function(): string
					local g = latest()
					return if g and g.started_at then ago(g.started_at // 1000) else ""
				end,
				error = function(): string
					local g = latest()
					return if g and type(g.error) == "string" and g.error ~= "" then g.error else T.s("pr.guide.no_reason")
				end,
				can_write = function(): boolean
					return writes and care ~= nil and care.guide_known() == true
				end,
				on_write = if writes then write else nil,
				on_stop = if writes then stop else nil,
				starting = function(): boolean
					return guide_starting:get()
				end,
				harness = guide_harness,
				harnesses = guide_choices,
				trail = if narrow then nil else PrGuide.keys(say("guide")),
			}
			local content = ui.presence(function(): string
				local w = shown()
				return if w then `written|{w.finished_at or ""}|{w.head_sha or ""}` else "worked"
			end, function(key: string): Node
				local w = shown()
				if key == "worked" or not w then
					guide_nav = { order = PrGuide.order(chapters), computed = chapters }
					return guide_worked(d, chapters, narrow, page)
				end
				guide_nav = { order = PrGuide.written_order(w), computed = nil }
				return PrGuide.Written {
					id = "github-pr-guide-written",
					guide = w,
					say = say("guide"),
					narrow = narrow,
					seen = is_viewed,
					on_seen = function(path: string, on: boolean)
						set_viewed(path, on, files_of(d), width:peek() >= SPLIT)
						if on then
							guide_keyed = true
							guide_cursor:set(PrGuide.step(guide_nav and guide_nav.order or {}, path, 1) or path)
						end
					end,
					on_jump = jump_to,
					cursor = guide_cursor,
					reveal = page,
					keyed = guide_took_keys,
				}
			end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 160 }, exit = { opacity = 0, duration = 80 }, mode = "wait" })
			return ui.column {
				id = "github-pr-guide-tab",
				w_full = true,
				gap = "$space.6",
				ui.column {
					w_full = true,
					gap = "$space.1",
					bar,
					ui.show(function(): boolean
						return guide_said:get() ~= nil
					end, ui.text {
						function(): string
							return guide_said:get() or ""
						end,
						id = "github-pr-guide-said",
						wrap = true,
						text_size = "$font.size.sm",
						color = "$wavex.tone.danger.ink",
					}),
				},
				content,
			}
		end

		-- The guide worked out from folders and commits, with each chapter's changes under it.
		guide_worked = function(d: Detail, chapters: { PrGuide.Chapter }, narrow: boolean, page: Inline.Reveal): Node
			local by_path: { [string]: any } = {}
			for _, f in d.files or {} do
				by_path[f.path] = f
			end
			return PrGuide.Guide {
				id = "github-pr-guide",
				chapters = chapters,
				say = say("guide"),
				open = guide_open,
				narrow = narrow,
				cursor = guide_cursor,
				reveal = page,
				keyed = guide_took_keys,
				diff = function(path: string): Node
					local f = by_path[path] or {}
					local file = { path = path, status = f.status or "modified", add = f.additions or 0, del = f.deletions or 0 }
					return ui.presence(function(): string
						if diff_failed:get() then
							return "failed"
						end
						local known = diffs:get()
						if not known then
							return "loading"
						end
						return if known[path] and #known[path].lines > 0 then "ready" else "empty"
					end, function(key: string): Node
						if key ~= "ready" then
							local shown = Changes.file(path, file.status, file.add, file.del)
							return git.card(git.diff_head(file, file_link(path)), { ui.column { w_full = true, px = "$space.3", py = "$space.3", foot(shown) } })
						end
						return git.diff(file, diffs:peek()[path].lines, {
							narrow = narrow,
							actions = file_link(path),
							after = function(k: string): { git.Block }?
								return blocks_under(path, k)
							end,
							on_comment = function(k: string)
								composing:set(`{path}|{k}`)
							end,
						})
					end, { w_full = true })
				end,
			}
		end

		local function verdicts(d: Detail): Node?
			local last: { [string]: Comment } = {}
			local order: { string } = {}
			local reviews = table.clone(d.reviews or {})
			table.sort(reviews, function(a: Comment, b: Comment): boolean
				return (a.submittedAt or a.createdAt or "") < (b.submittedAt or b.createdAt or "")
			end)
			for _, r in reviews do
				local login = (r.author and r.author.login) or T.s("people.someone")
				local s = string.upper(r.state or "")
				local held = last[login]
				if not held then
					table.insert(order, login)
				end
				if not held or s ~= "COMMENTED" or string.upper(held.state or "") == "COMMENTED" then
					last[login] = r
				end
			end
			if #order == 0 then
				return nil
			end
			local rows: { Node } = {}
			for _, login in order do
				local r = last[login]
				local s = string.upper(r.state or "")
				local verdict = if s == "APPROVED" then "approved" elseif s == "CHANGES_REQUESTED" then "changes" elseif s == "PENDING" then "pending" else "commented"
				local said_as = T.s(if s == "APPROVED" then "viewer.verdict.approved" elseif s == "CHANGES_REQUESTED" then "viewer.verdict.changes" elseif s == "DISMISSED" then "viewer.verdict.dismissed" else "viewer.verdict.commented")
				local when = ago(epoch(r.submittedAt or r.createdAt))
				table.insert(rows, Settings.Row {
					label = login,
					description = if when ~= "" then T.s("viewer.verdict.when", { verdict = said_as, when = when }) else said_as,
					lead = people.face(who({ login = login }), 32),
					badge = Badge.Review { state = verdict :: any, size = "sm" },
				})
			end
			return Settings.Group(rows :: any)
		end

		local function may_write(d: Detail): boolean
			local p = d.repo and d.repo.permission
			return p == "ADMIN" or p == "MAINTAIN" or p == "WRITE"
		end

		local function standing(d: Detail): (Node, boolean)
			local base = d.baseRefName or "main"
			local m = string.upper(d.mergeStateStatus or "")
			local review = string.upper(d.reviewDecision or "")
			local function row(label: string, description: string, icon: string, tone: string?, control: Node?): Node
				return Settings.Row { label = label, description = description, lead = git.glyph(icon, tone), control = control }
			end
			local function act_button(what: string, label: string, busy_label: string, task: () -> any): Node
				return Button {
					function(): string
						return if acting:get() == what then busy_label else label
					end,
					tone = "secondary",
					size = "sm",
					disabled = function(): boolean
						return acting:get() ~= nil
					end,
					on_click = function()
						act(what, task())
					end,
				}
			end
			if d.isDraft or m == "DRAFT" then
				local control = if may_write(d) or d.viewerDidAuthor
					then act_button("ready", T.s("viewer.merge.ready"), T.s("viewer.merge.marking_ready"), function(): any
						return gh.ready(d.id or "", true)
					end)
					else nil
				return row(T.s("viewer.merge.draft_title"), T.s("viewer.merge.draft_body"), "pen", nil, control), false
			elseif string.upper(d.mergeable or "") == "CONFLICTING" or m == "DIRTY" then
				return row(T.s("viewer.merge.conflicts_title", { base = base }), T.s("viewer.merge.conflicts_body", { base = base }), "danger-triangle", "danger"), false
			elseif m == "BEHIND" then
				local control = if may_write(d)
					then act_button("update", T.s("viewer.merge.update"), T.s("viewer.merge.updating"), function(): any
						return gh.update_branch(d.id or "")
					end)
					else nil
				return row(T.s("viewer.merge.behind_title", { base = base }), T.s("viewer.merge.behind_body", { base = base }), "clock-circle", "warning", control), false
			elseif m == "BLOCKED" then
				local why: { string } = {}
				if review == "CHANGES_REQUESTED" then
					table.insert(why, T.s("viewer.merge.why.changes"))
				elseif review == "REVIEW_REQUIRED" then
					table.insert(why, T.s("viewer.merge.why.review"))
				end
				local ci = (d.ci and d.ci.state) or ""
				if ci == "failed" then
					table.insert(why, T.s("viewer.merge.why.check_failed"))
				elseif ci == "pending" then
					table.insert(why, T.s("viewer.merge.why.checks_running"))
				end
				local said = if #why > 0 then table.concat(why, T.s("viewer.merge.why.join")) else T.s("viewer.merge.why.rules")
				return row(T.s("viewer.merge.not_yet_title"), T.s("viewer.merge.not_yet_body", { said = said }), "clock-circle", "warning"), false
			elseif m == "UNKNOWN" or m == "" then
				return row(T.s("viewer.merge.checking_title"), T.s("viewer.merge.checking_body"), "clock-circle", nil), false
			elseif m == "UNSTABLE" then
				return row(T.s("viewer.merge.ready_title"), T.s("viewer.merge.unstable_body"), "check-circle", "warning"), true
			end
			local approvers: { string } = {}
			local seen: { [string]: boolean } = {}
			for _, r in d.reviews or {} do
				local login = r.author and r.author.login
				if login and string.upper(r.state or "") == "APPROVED" and not seen[login] then
					seen[login] = true
					table.insert(approvers, login)
				end
			end
			local parts: { string } = {}
			if #approvers > 0 then
				local names = if #approvers == 1 then approvers[1] else table.concat(approvers, T.s("viewer.merge.names_join"), 1, #approvers - 1) .. T.s("viewer.merge.names_last") .. approvers[#approvers]
				table.insert(parts, T.s("viewer.merge.approved_by", { names = names }))
			end
			if ((d.ci and d.ci.state) or "") == "passed" then
				table.insert(parts, T.s("viewer.merge.every_check"))
			end
			table.insert(parts, T.s("viewer.merge.no_conflicts", { base = base }))
			local text = table.concat(parts, T.s("viewer.merge.parts_join"))
			local first = utf8.char(utf8.codepoint(text, 1))
			return row(T.s("viewer.merge.ready_title"), string.upper(first) .. string.sub(text, #first + 1) .. T.s("viewer.merge.ready_end"), "check-circle", "success"), true
		end

		local function merge_section(d: Detail, narrow: boolean): Node
			local base = d.baseRefName or "main"
			local state = string.upper(d.state or "OPEN")
			local TITLED = { merge = true, force = true, auto = true, close = true, reopen = true, draft = true, ready = true, update = true }
			local function failure(): Node
				return ui.show(function(): boolean
					return act_failed:get() ~= nil
				end, banner.Callout {
					tone = "danger",
					title = function(): string
						local f = act_failed:get()
						return if f then T.s(if TITLED[f.what] then `viewer.merge.couldnt.{f.what}` else "viewer.merge.couldnt.other") else ""
					end,
					body = function(): string
						local f = act_failed:get()
						return if f then f.why else ""
					end,
				})
			end
			if d.merged or state == "MERGED" then
				local by = d.mergedBy and d.mergedBy.login
				local when = ago(epoch(d.mergedAt))
				local body = if by and when ~= "" then T.s("viewer.merge.merged_by_when", { by = by, when = when }) elseif by then T.s("viewer.merge.merged_by", { by = by }) elseif when ~= "" then T.s("viewer.merge.merged_when", { when = when }) else T.s("viewer.merge.merged_plain")
				return ui.column {
					id = "github-pr-merge",
					w_full = true,
					gap = "$space.3",
					banner.Callout { tone = "success", icon = "git-merge", title = T.s("viewer.merge.merged_title", { number = d.number, base = base }), body = body },
					ui.show(function(): boolean
						return after_note:get() ~= nil
					end, ui.text {
						function(): string
							return after_note:get() or ""
						end,
						text_size = "$font.size.sm",
						color = "$text.tertiary",
						wrap = true,
					}),
				}
			elseif state == "CLOSED" then
				local when = ago(epoch(d.closedAt))
				local may = may_write(d) or d.viewerDidAuthor == true
				return ui.column {
					id = "github-pr-merge",
					w_full = true,
					gap = "$space.3",
					banner.Callout {
						tone = "neutral",
						icon = "close-circle",
						title = T.s("viewer.merge.closed_title"),
						body = if when ~= "" then T.s("viewer.merge.closed_when", { when = when }) else T.s("viewer.merge.closed_plain"),
						action = if may
							then {
								label = T.s("viewer.merge.reopen"),
								on_click = function()
									act("reopen", gh.reopen(d.id or ""))
								end,
							}
							else nil,
					},
					failure(),
				}
			end
			local row = standing(d)
			local writer = may_write(d)
			local rows: { Node } = { row }
			if writer and not d.isCrossRepository and d.headRefName then
				table.insert(rows, Settings.Row {
					label = T.s("viewer.merge.delete_branch"),
					description = T.s("viewer.merge.delete_branch_body", { branch = d.headRefName }),
					control = Switch { value = delete_after, label = T.s("viewer.merge.delete_branch") },
				})
			end
			local parts: { Node } = { Settings.Section { title = T.s("viewer.merge.title"), Settings.Group(rows :: any) } }
			table.insert(parts, failure())
			if writer then
				local n = d.commitCount or 0
				local repo = d.repo or {}
				local methods: { PrMerge.Method } = {}
				if repo.squash ~= false then
					table.insert(methods, { value = "squash", label = T.s("viewer.merge.squash"), description = T.s("viewer.merge.squash_body", { n = n, base = base }) })
				end
				if repo.merge ~= false then
					table.insert(methods, { value = "merge", label = T.s("viewer.merge.merge_commit"), description = T.s("viewer.merge.merge_commit_body") })
				end
				if repo.rebase ~= false then
					table.insert(methods, { value = "rebase", label = T.s("viewer.merge.rebase"), description = T.s("viewer.merge.rebase_body", { base = base }) })
				end
				local allowed = false
				for _, o in methods do
					allowed = allowed or o.value == method:peek()
				end
				if not allowed and methods[1] then
					method:set(methods[1].value)
				end
				local ci = (d.ci and d.ci.state) or ""
				local approvals = 0
				for _, r in d.reviews or {} do
					approvals += if string.upper(r.state or "") == "APPROVED" then 1 else 0
				end
				local why, kind = PrMerge.reason({
					mergeStateStatus = d.mergeStateStatus,
					mergeable = d.mergeable,
					reviewDecision = d.reviewDecision,
					draft = d.isDraft,
					checks = if ci == "failed" then "failing" elseif ci == "pending" then "pending" elseif ci == "passed" then "passing" else "none",
					base = base,
					approvals = approvals,
				}, say("merge"))
				local function merge_now(how: string, force: boolean)
					local deleting = delete_after:peek() and not d.isCrossRepository
					act(if force then "force" else "merge", gh.merge(d.url or url, d, how, deleting), function(result: any)
						if deleting and type(result) == "table" and result.deleted == false then
							after_note:set(T.s("viewer.merge.branch_kept", { branch = d.headRefName, why = result.why or T.s("gh.said_no") }))
						end
					end)
				end
				local auto_on = d.autoMerge ~= nil
				table.insert(parts, PrMerge.Merge {
					id = "github-pr-merge-button",
					methods = methods,
					method = method,
					blocked = function(): (string?, string?)
						return why, kind
					end,
					busy = function(): string?
						return acting:get()
					end,
					update = d.canUpdate == true or string.upper(d.mergeStateStatus or "") == "BEHIND",
					auto = if (repo.autoMerge and d.canAutoMerge) or auto_on
						then function(): string?
							return if auto_on then "on" else "off"
						end
						else nil,
					force = d.canBypass == true,
					say = say("merge"),
					stretch = narrow,
					on_merge = merge_now,
					on_update = function()
						act("update", gh.update_branch(d.id or ""))
					end,
					on_auto = function(enable: boolean, how: string)
						act("auto", gh.auto_merge(d.id or "", enable, how))
					end,
				})
			end
			return ui.column { id = "github-pr-merge", w_full = true, gap = "$space.4", table.unpack(parts) }
		end

		local function summary(d: Detail, narrow: boolean): Node
			local list = checks_of(wavex, d)
			local any_failed = false
			for _, c in list do
				any_failed = any_failed or c.state == "failing"
			end
			local ci = (d.ci and d.ci.state) or ""
			local runs: { number } = {}
			local seen_run: { [number]: boolean } = {}
			for _, c in list do
				local r = (c :: any).run
				if c.state == "failing" and r and not seen_run[r] then
					seen_run[r] = true
					table.insert(runs, r)
				end
			end
			local block = ui.column {
				id = "github-pr-checks",
				w_full = true,
				PrChecks.Block {
					list = list,
					open = checks_open,
					shown = check_shown,
					summary = if #list == 0 then T.s(if ci == "noChecks" then "checks.none" else "checks.unavailable") else nil,
					empty = T.s(if ci == "noChecks" then "checks.none_body" else "checks.unavailable_body"),
					say = say("checks"),
					log = function(c: any): any
						return check_logs:get()[c.id] or { state = "loading" }
					end,
					load = function(c: any)
						local known = check_logs:peek()[c.id]
						if known and known.state ~= "failed" then
							return
						end
						local function put(v: any)
							local now = table.clone(check_logs:peek())
							now[c.id] = v
							check_logs:set(now)
						end
						put({ state = "loading" })
						gh.job_log(url, c.job, c.finished):after(function(text: string)
							put({ state = "ready", text = text })
						end, function(why: any)
							put({ state = "failed", why = reason(why) })
						end)
					end,
					rerun = if #runs > 0 and (may_write(d) or d.viewerDidAuthor)
						then function()
							check_logs:set({})
							act("rerun", gh.task(function(resolve, reject)
								local left = #runs
								for _, r in runs do
									gh.rerun_failed(url, r):after(function()
										left -= 1
										if left == 0 then
											resolve(true)
										end
									end, reject)
								end
							end))
						end
						else nil,
					rerunning = function(): boolean
						return acting:get() == "rerun"
					end,
				},
				ui.show(function(): boolean
					local f = act_failed:get()
					return f ~= nil and f.what == "rerun"
				end, ui.text {
					function(): string
						local f = act_failed:get()
						return if f then T.s("pr.checks.rerun_failed", { why = f.why }) else ""
					end,
					pt = "$space.2",
					wrap = true,
					text_size = "$font.size.sm",
					color = "$wavex.tone.danger.ink",
				}),
			}
			local body = d.body or ""
			local description = Settings.Section {
				title = T.s("viewer.description"),
				git.frame {
					id = "github-pr-description",
					padded = true,
					if string.match(body, "%S") then prose(body, nil, { key = `pr:{url}:body`, view = page_ref, offset = scroll }) else ui.text { T.t("viewer.no_description"), text_size = "$font.size.md", color = "$text.tertiary" },
				},
			}
			return ui.column {
				w_full = true,
				gap = "$space.5",
				if any_failed then block else description,
				if any_failed then description else block,
				agent_review(d),
				(function(): Node
					local review: { any } = { title = T.s("viewer.review") }
					local said_so = verdicts(d)
					if said_so then
						table.insert(review, said_so)
					end
					local open = string.upper(d.state or "OPEN") == "OPEN"
					table.insert(review, CommentBox {
						send = comment_on_pr,
						anchor = "github-pr-review",
						narrow = narrow,
						verdict = if open and not d.viewerDidAuthor
							then function(event: string, body: string, failed_with: (why: string) -> ())
								if acting:peek() then
									failed_with(T.s("viewer.busy"))
									return
								end
								acting:set(event)
								gh.review(d.id or "", event, body):after(function()
									acting:set(nil)
									load(true)
								end, function(why: any)
									acting:set(nil)
									failed_with(reason(why))
								end)
							end
							else nil,
						busy = function(): string?
							return acting:get()
						end,
					})
					return Settings.Section(review :: any)
				end)(),
				merge_section(d, narrow),
			}
		end

		local VERB: { [string]: string } = {
			APPROVED = "viewer.activity.verbs.approved",
			CHANGES_REQUESTED = "viewer.activity.verbs.changes",
			COMMENTED = "viewer.activity.verbs.reviewed",
			DISMISSED = "viewer.activity.verbs.dismissed",
		}
		local VERDICT: { [string]: string } = { APPROVED = "approved", CHANGES_REQUESTED = "changes" }

		local function events_of(d: Detail): { git.Event }
			local events: { git.Event } = {}
			for _, t in d.reviewThreads or {} do
				for _, c in t.comments or {} do
					local where = { `{t.path}:{t.line or t.originalLine or "?"}`, T.s(if t.isResolved then "viewer.activity.resolved" else "viewer.activity.unresolved") }
					if t.isOutdated then
						table.insert(where, T.s("viewer.activity.outdated"))
					end
					if c.replyTo then
						table.insert(where, T.s("viewer.activity.reply"))
					end
					local at = table.concat(where, T.s("viewer.activity.where_join"))
					local link = c.url
					table.insert(events, {
						kind = "comment",
						at = epoch(c.createdAt) or os.time(),
						who = who(c.author),
						body = c.body or "",
						content = prose(c.body or "", "sm"),
						where = at,
						where_label = T.s("viewer.activity.open_where", { at = at }),
						on_where = if link and link ~= ""
							then function()
								wavex.open_url(link)
							end
							else nil,
					})
				end
			end
			for _, c in d.comments or {} do
				table.insert(events, { kind = "comment", at = epoch(c.createdAt) or os.time(), who = who(c.author), body = c.body or "", content = if c.body and c.body ~= "" then prose(c.body, "sm") else nil })
			end
			for _, r in d.reviews or {} do
				local s = string.upper(r.state or "")
				table.insert(events, {
					kind = "review",
					at = epoch(r.submittedAt or r.createdAt) or os.time(),
					who = who(r.author),
					verdict = VERDICT[s] or "commented",
					verb = T.s(VERB[s] or "viewer.activity.verbs.reviewed"),
					body = r.body or "",
					content = if r.body and r.body ~= "" then prose(r.body, "sm") else nil,
				})
			end
			table.sort(events, function(a: git.Event, b: git.Event): boolean
				return a.at < b.at
			end)
			return events
		end

		local function activity(d: Detail): Node
			local said_now = ui.presence(function(): string
				local n = 0
				for _, e in pending:get() do
					n += if e.kind == "comment" then 1 else 0
				end
				return tostring(n)
			end, function(): Node
				local events = events_of(d)
				for _, e in pending:peek() do
					if e.kind == "comment" then
						table.insert(events, { kind = "comment", at = e.at, who = me(), body = e.body, content = prose(e.body, "sm") })
					end
				end
				if #events == 0 then
					return EmptyState {
						icon = "chat-round-line",
						title = T.s("viewer.activity.empty_title"),
						body = T.s("viewer.activity.empty_body"),
						size = "sm",
					}
				end
				return git.activity(events, { branch = d.headRefName, base = d.baseRefName })
			end, { w_full = true })
			return ui.column {
				id = "github-pr-activity",
				w_full = true,
				gap = "$space.6",
				said_now,
				CommentBox { send = comment_on_pr },
			}
		end

		local function more_menu(d: Detail): Node?
			local p = d.repo and d.repo.permission
			local writer = p == "ADMIN" or p == "MAINTAIN" or p == "WRITE"
			if not (writer or d.viewerDidAuthor) then
				return nil
			end
			local state = string.upper(d.state or "OPEN")
			if d.merged or state == "MERGED" then
				return nil
			end
			local open = ui.use_state(false)
			local trigger = IconButton {
				icon = "more-horizontal",
				label = T.s("viewer.more"),
				size = "sm",
				tone = "quiet",
				lit = open,
				on_click = function()
					open:set(true)
				end,
			}
			local function item(icon: string, label: string, what: string, task: () -> any, danger: boolean?): Node
				return Menu.Row {
					icon = icon :: any,
					label = label,
					danger = danger,
					role = "menuitem",
					disabled = acting:peek() ~= nil,
					on_click = function()
						open:set(false)
						act(what, task())
					end,
				}
			end
			return ui.popover(Glass.style({
				open = open,
				anchor = trigger,
				label = T.s("viewer.more"),
				placement = { side = "bottom", align = "end", offset = 4 },
				w = ui.theme.get("wavex.menu.width") :: number?,
				p = 0,
				gap = 0,
				rounded = "$radius.lg",
				build = function(): Node
					local rows: { Node } = {}
					if state == "CLOSED" then
						table.insert(rows, item("restart", T.s("viewer.menu.reopen"), "reopen", function(): any
							return gh.reopen(d.id or "")
						end))
					else
						if d.isDraft then
							table.insert(rows, item("check-circle", T.s("viewer.menu.ready"), "ready", function(): any
								return gh.ready(d.id or "", true)
							end))
						else
							table.insert(rows, item("pen", T.s("viewer.menu.draft"), "draft", function(): any
								return gh.ready(d.id or "", false)
							end))
						end
						table.insert(rows, item("close-circle", T.s("viewer.menu.close"), "close", function(): any
							return gh.close(d.id or "")
						end, true))
					end
					return Menu.Group(rows :: any)
				end,
			}, "menu"))
		end

		local function actions(d: Detail): Node
			local more = more_menu(d)
			return ui.row {
				gap = "$space.1",
				items = "center",
				shrink = 0,
				IconButton {
					icon = "refresh",
					label = T.s("viewer.refresh"),
					size = "sm",
					tone = "quiet",
					on_click = refresh,
				},
				IconButton {
					icon = "arrow-up-right",
					label = T.s("viewer.open_github"),
					role = "link",
					size = "sm",
					tone = "quiet",
					on_click = function()
						wavex.open_url(d.url or url)
					end,
				},
				more,
			}
		end

		local function page(d: Detail, narrow: boolean, split: boolean, fixed: boolean): Node
			local list = checks_of(wavex, d)
			local passed, failing, running = 0, false, false
			for _, c in list do
				passed += if c.state == "passing" then 1 else 0
				failing = failing or c.state == "failing"
				running = running or c.state == "running"
			end
			local events = events_of(d)
			local badges: { Node } = {}
			if #list > 0 then
				table.insert(badges, Badge.Checks { state = (if failing then "failing" elseif running then "running" else "passing") :: any, passed = passed, total = #list, size = "md" })
			end
			if state_of(d) == "open" or state_of(d) == "draft" or review_of(d) ~= "pending" then
				table.insert(badges, Badge.Review { state = review_of(d) :: any, size = "md" })
			end
			local created = epoch(d.createdAt)
			local head = git.header({
				state = state_of(d),
				number = d.number,
				title = d.title,
				author = who(d.author),
				opened = if created then ago(created) else nil,
				branch = d.headRefName,
				base = d.baseRefName,
				added = d.additions or 0,
				removed = d.deletions or 0,
				actions = actions(d),
			}, narrow)
			local space1 = (ui.theme.get("space.1") :: number?) or 4
			local badge_pad = (ui.theme.get("wavex.space.tight") :: number?) or 6
			head = ui.div { id = "github-pr-head", w_full = true, px = Settings.inset(), head }
			local tabs = ui.div {
				id = "github-pr-tabs",
				w_full = true,
				git.tabs {
					value = tab,
					narrow = narrow,
					inset = Settings.inset(space1),
					trail_inset = Settings.inset(badge_pad),
					options = {
						{ value = "summary", label = T.s("viewer.tabs.summary") },
						{ value = "guide", label = T.s("pr.tabs.guide") },
						{ value = "code", label = T.s("viewer.tabs.code"), count = #(d.files or {}) },
						{ value = "commits", label = T.s("pr.tabs.commits"), count = #((d :: any).commits or {}) },
						{ value = "activity", label = T.s("viewer.tabs.activity"), count = #events },
					},
					badges = badges,
				},
			}
			local px = if narrow then "$space.4" else "$space.6"
			if fixed then
				return ui.column {
					w_full = true,
					h_full = true,
					px = px,
					pt = "$space.4",
					pb = "$space.4",
					gap = "$space.5",
					head,
					tabs,
					code(d, split),
				}
			end
			local content = ui.presence(function(): string
				return tab:get()
			end, function(t: string): Node
				if t == "activity" then
					return activity(d)
				elseif t == "commits" then
					return commits_tab(d)
				elseif t == "guide" then
					return guide_tab(d, narrow)
				end
				return summary(d, narrow)
			end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
			return ui.scroll {
				ref = page_ref,
				w_full = true,
				h_full = true,
				offset = scroll,
				fade = { 16, 16 },
				fade_overflow = true,
				ui.column {
					w_full = true,
					px = px,
					pt = "$space.4",
					pb = "$space.6",
					gap = "$space.5",
					head,
					tabs,
					content,
				},
			}
		end

		local PAGES: { [string]: () -> Node } = {
			loading = function(): Node
				return ui.column {
					w_full = true,
					h_full = true,
					items = "center",
					justify = "center",
					gap = "$space.3",
					progress.ProgressRing { size = 20, tone = "neutral", label = T.s("viewer.loading") },
					ui.text { T.t("viewer.loading_pr"), text_size = "$font.size.sm", color = "$text.tertiary" },
				}
			end,
			failed = function(): Node
				return ui.column {
					w_full = true,
					p = "$space.4",
					banner.Callout {
						tone = "danger",
						title = T.s("viewer.failed_title"),
						body = function(): string
							return failed:get() or ""
						end,
						action = {
							label = T.s("viewer.try_again"),
							on_click = function()
								load(true)
							end,
						},
					},
				}
			end,
			ready = function(): Node
				return ui.presence(function(): string
					local w = width:get()
					local narrow = w > 0 and w < NARROW
					local split = w >= SPLIT
					local code = tab:get() == "code"
					local l = locale:get()
					local r = range:get()
					local ranged = if r then `{r.from}-{r.to}:{range_diff:get() ~= nil}:{range_failed:get() ~= nil}` else ""
					return `{if code then "code" else version:get()}|{narrow}|{split}|{diffs:get() ~= nil}|{ranged}|{if type(l) == "string" then l else "en"}`
				end, function(): Node
					local d = detail:peek()
					if not d then
						return ui.div {}
					end
					local w = width:peek()
					return page(d, w > 0 and w < NARROW, w >= SPLIT, tab:peek() == "code")
				end, { w_full = true, h_full = true })
			end,
		}

		return ui.column {
			class = "github-pr",
			w_full = true,
			h_full = true,
			selectable = true,
			on_key = function(e: KeyEvent): boolean?
				return if keys then (keys :: any)(e) else nil
			end,
			on_resize = function(size)
				local w = math.floor(size.w)
				if w <= 0 then
					return
				end
				resized_to = w
				if width:peek() == 0 then
					width:set(w)
					return
				end
				if settle_stop then
					settle_stop()
				end
				settle_stop = ui.after(220, function()
					settle_stop = nil
					if resized_to ~= width:peek() then
						width:set(resized_to)
					end
				end)
			end,
			ui.presence(function(): string
				if detail:get() then
					return "ready"
				end
				return if failed:get() then "failed" else "loading"
			end, function(key: string): Node
				return PAGES[key]()
			end, { w_full = true, h_full = true }),
			Lightbox.Host(),
			MenuAt.Host {},
		}
	end)
end
