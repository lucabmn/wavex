--!strict
-- A sent message of yours edited where it stands, the chat going back to it (account/rewind, target/polish/VERTRAG-ZURUECK.md).
-- The pencil, the message's menu, or Shift+↑ in an empty composer open it in place; what came after it steps back meanwhile. Enter sends, Esc cancels.
-- Under the field, one sentence from the plan: the replies it replaces, the files that go back (or stay, the person's choice), and, folded, which and why.
-- Your last message with nothing else to say edits as in any chat: type, Enter, done.
-- Afterwards a quiet line over it: "Edited. See how it went before" opens the archived chat, and "Undo" stays while it still can.
-- Nothing typed is lost: a refusal or a failure is said in a sentence under the words, which stay, and can go as a new message instead.

local ds = require("@ds")
local T = require("@ds/transcript")
local git = require("@ds/git")
local field = require("@ds/field")
local rewind = require("@account/rewind")

local M = {}

type Message = T.Message
type Plan = rewind.Plan
-- A file the edit sends, as its chip shows it.
type File = rewind.File

export type Props = {
	-- The chat shown, nil while none.
	chat: () -> string?,
	-- Its device, nil for this one.
	device: () -> string?,
	-- Its messages, as the transcript shows them.
	messages: any,
	-- Whether the chat is one only an agent or a team speaks in: nothing is edited there.
	shared: (() -> boolean)?,
	-- The message's words to the composer, as a new message ("Edit as a new message").
	on_reuse: (words: string) -> (),
	-- Opens a chat (the one archived before the edit).
	open_chat: (chat: string) -> (),
}

-- The edit open: which message of which chat, and what it says now. One at a time; the words outlive its row, which the list may let go of.
type Editing = { chat: string, id: string, after: string?, last: boolean }
local editing = ui.state("chat_rewind_editing", nil :: Editing?)
local text = ui.state("chat_rewind_text", "")
local files = ui.state("chat_rewind_files", {} :: { File })
local files_changed = ui.state("chat_rewind_files_changed", false)
-- Words of edits put aside for another, by `chat:id`: opened again, they come back.
local drafts = ui.state("chat_rewind_drafts", {} :: { [string]: { text: string, files: { File }, changed: boolean } })
-- The plan, while asked ("checking") and once said; the files' choice (the plan's default until the person picks), the fold, a failure, a send under way.
local plan_state = ui.state("chat_rewind_plan_state", "")
local plan = ui.state("chat_rewind_plan", nil :: Plan?)
local choice = ui.state("chat_rewind_choice", "")
local open_details = ui.state("chat_rewind_details", false)
local failure = ui.state("chat_rewind_failure", "")
local sending = ui.state("chat_rewind_sending", false)
local send_when_planned = false
-- Edits done, by chat: over which message the line stands (the one after `after`, not `was`), and the chat as it was.
-- Undone, `taken` names where the edit's reply went (an archived chat) and `kept` the files the undo left as they are now, said in the same place until the person sends again.
type Done = { after: string?, was: string, earlier: string, undoing: boolean?, refused: string?, taken: string?, kept: { rewind.Kept }? }
local done = ui.persist("chat_rewind_done", {} :: { [string]: Done })
-- Whether the line after an undo shows the files it left, each with why.
local kept_open = ui.state("chat_rewind_kept_open", false)

local asked = 0

local function trim(s: string): string
	return string.match(s, "^%s*(.-)%s*$") or ""
end

-- The message's own files: chips of quotes, comments and chats are written into its words, and aren't edited here.
local function own_files(m: Message): ({ File }, boolean)
	local out: { File } = {}
	for _, a in m.attachments or {} do
		local any = a :: any
		if a.kind == "chat" or a.icon ~= nil or type(any.path) ~= "string" or any.path == "" then
			return out, false
		end
		table.insert(out, { kind = if a.kind == "image" then "image" else "file", name = a.name, path = any.path, on_host = true })
	end
	return out, true
end

local function key(e: Editing): string
	return `{e.chat}:{e.id}`
end

local function blockers(p: Plan?): { string }
	return if p and type(p.blockers) == "table" then p.blockers else {}
end

-- Whether the files go back: the person's pick, which starts at the plan's default.
local function restoring(p: Plan?): boolean
	if not p or p.files.state ~= "available" or #p.files.changed == 0 then
		return false
	end
	return choice:get() == "restore"
end

-- Nothing to say beyond the words: the last message, with no files, commits or side chats behind it.
local function plain(p: Plan?): boolean
	local e = editing:get()
	if not p or not e or not e.last then
		return false
	end
	return #p.files.changed == 0 and #p.files.kept == 0 and p.commits == 0 and p.children == 0 and #blockers(p) == 0
end

local function close()
	editing:set(nil)
	text:set("")
	files:set({})
	files_changed:set(false)
	plan:set(nil)
	plan_state:set("")
	choice:set("")
	open_details:set(false)
	failure:set("")
	sending:set(false)
	send_when_planned = false
end

local function put_aside()
	local e = editing:peek()
	if not e then
		return
	end
	drafts:set_key({ key(e) }, { text = text:peek(), files = files:peek(), changed = files_changed:peek() })
end

local function said(why: any): string
	local w = if type(why) == "table" then why.message else why
	return if type(w) == "string" then w else ""
end

local function ask_plan(p: Props, e: Editing)
	asked += 1
	local mine = asked
	plan:set(nil)
	plan_state:set("checking")
	local answer = rewind.plan(e.chat, e.id, p.device())
	local function failed(why: any)
		if mine ~= asked then
			return
		end
		plan_state:set("failed")
		failure:set(said(why))
		send_when_planned = false
	end
	if not answer then
		failed("unsupported")
		return
	end
	answer:after(function(got: any)
		if mine ~= asked then
			return
		end
		plan:set(got)
		plan_state:set("ready")
		if type(got) == "table" and got.files then
			choice:set(if rewind.restores_by_default(got) then "restore" else "keep")
		end
		if send_when_planned then
			send_when_planned = false;
			(M :: any)._send(p)
		end
	end, failed)
end

local function start(p: Props, m: Message)
	local chat = p.chat()
	if not chat then
		return
	end
	put_aside()
	local messages = p.messages:peek() :: { Message }
	local after: string? = nil
	local last = true
	local seen = false
	for i, x in messages do
		if x.id == m.id then
			seen = true
			after = if i > 1 then messages[i - 1].id else nil
		elseif seen and x.role == "user" then
			last = false
		end
	end
	local e: Editing = { chat = chat, id = m.id, after = after, last = last }
	local kept = drafts:peek()[key(e)]
	close()
	editing:set(e)
	if kept then
		text:set(kept.text)
		files:set(kept.files)
		files_changed:set(kept.changed)
	else
		local own = own_files(m)
		text:set(ds.AgentMentions.plain(m.copy or m.text or ""))
		files:set(own)
	end
	ask_plan(p, e)
end

local function cancel()
	local e = editing:peek()
	if e then
		local all = table.clone(drafts:peek())
		all[key(e)] = nil
		drafts:set(all)
	end
	close()
end

function M._send(p: Props)
	local e = editing:peek()
	if not e or sending:peek() then
		return
	end
	local words = trim(text:peek())
	if words == "" and #files:peek() == 0 then
		return
	end
	if plan_state:peek() == "checking" then
		send_when_planned = true
		return
	end
	local pl = plan:peek()
	if not pl or #blockers(pl) > 0 then
		return
	end
	sending:set(true)
	failure:set("")
	local how = if restoring(pl) then "restore" else "keep"
	local answer = rewind.start(e.chat, e.id, p.device(), words, how, if files_changed:peek() then files:peek() else nil)
	local function failed(why: any)
		sending:set(false)
		local w = said(why)
		failure:set(if w == "" then "failed" else w)
	end
	if not answer then
		failed("unsupported")
		return
	end
	answer:after(function(got: any)
		local all = table.clone(done:peek())
		local earlier = if type(got) == "table" and type(got.earlier) == "string" then got.earlier else nil
		if earlier then
			all[e.chat] = { after = e.after, was = e.id, earlier = earlier }
		else
			all[e.chat] = nil
		end
		done:set(all)
		local d = table.clone(drafts:peek())
		d[key(e)] = nil
		drafts:set(d)
		close()
	end, failed)
end

-- The plan's sentence: the replies it replaces, a reply stopped first, and the files.
local function sentence(p: Plan): string
	local parts: { string } = {}
	if p.running then
		table.insert(parts, ui.t("chat.rewind.stops"):get())
	end
	if p.turns > 0 then
		table.insert(parts, ui.t("chat.rewind.replaces", { n = p.turns }):get())
	end
	local n = #p.files.changed
	if p.files.state == "available" and n > 0 then
		table.insert(parts, ui.t(if restoring(p) then "chat.rewind.files_back" else "chat.rewind.files_stay", { n = n }):get())
	elseif p.files.state == "unavailable" then
		table.insert(parts, ui.t("chat.rewind.files_unavailable"):get())
	end
	return table.concat(parts, " ")
end

local KIND: { [string]: string } = {
	restore = "chat.rewind.kind_restore",
	remove = "chat.rewind.kind_remove",
	recreate = "chat.rewind.kind_recreate",
}
local REASON: { [string]: string } = {
	changedSince = "chat.rewind.reason_changed_since",
	otherChat = "chat.rewind.reason_other_chat",
	tooBig = "chat.rewind.reason_too_big",
	notRecorded = "chat.rewind.reason_not_recorded",
}
local BLOCKER: { [string]: string } = {
	moving = "chat.rewind.blocker_moving",
	notHost = "chat.rewind.blocker_not_host",
	notUserMessage = "chat.rewind.blocker_not_user_message",
}

local function small(words: any, color: string?): Node
	return ui.text {
		words,
		wrap = true,
		literal = type(words) == "string",
		min_w = 0,
		text_size = "$font.size.sm",
		line_height = "$font.line.sm",
		color = color or "$text.secondary",
	}
end

local function path_row(path: string, why: () -> string): Node
	return ui.row {
		w_full = true,
		gap = "$space.2",
		ui.text { path, literal = true, grow = 1, min_w = 0, truncate = true, text_size = "$font.size.sm", line_height = "$font.line.sm", color = "$text.primary" },
		ui.text {
			function(): string
				return ui.t(why()):get()
			end,
			literal = true,
			shrink = 0,
			text_size = "$font.size.sm",
			line_height = "$font.line.sm",
			color = "$text.tertiary",
		},
	}
end

-- How many of the files the fold shows before it scrolls, and a row's height with its gap (the small line, 20, and 4).
local FILES_SHOWN, FILE_ROW = 6, 24
-- How wide the files an undo left stand under its line: a path and its reason, and no wider.
local KEPT_W = 360

-- What the fold holds: the files that go back, those that stay and why, commits, side chats, and how the agent picks up.
local function details(p: Plan): Node
	local rows: { Node } = {}
	-- Each file as the choice leaves it: back, or as it is.
	for _, c in p.files.changed do
		table.insert(rows, path_row(c.path, function(): string
			return if restoring(p) then KIND[c.kind] or KIND.restore else "chat.rewind.kind_kept"
		end))
	end
	for _, k in p.files.kept do
		table.insert(rows, path_row(k.path, function(): string
			return REASON[k.reason] or REASON.notRecorded
		end))
	end
	local notes: { Node } = {}
	if p.commits > 0 then
		table.insert(notes, small(ui.t("chat.rewind.commits", { n = p.commits }), "$text.tertiary"))
	end
	if p.children > 0 then
		table.insert(notes, small(ui.t("chat.rewind.children", { n = p.children }), "$text.tertiary"))
	end
	if p.session == "text" then
		table.insert(notes, small(ui.t("chat.rewind.session_text"), "$text.tertiary"))
	end
	table.insert(notes, small(ui.t("chat.rewind.kept_as_archive"), "$text.tertiary"))
	return ui.column {
		id = "chat-rewind-details",
		w_full = true,
		gap = "$space.1",
		pt = "$space.1",
		-- A long list scrolls in its own box, so the words and Send stay in sight.
		if #rows > FILES_SHOWN
			then ui.scroll {
				id = "chat-rewind-file-list",
				w_full = true,
				h = ui.raw(FILES_SHOWN * FILE_ROW, "six files' rows, the rest scrolled to"),
				fade = { 8, 8 },
				fade_overflow = true,
				ui.column { w_full = true, gap = "$space.1", table.unpack(rows) },
			}
			else ui.column { id = "chat-rewind-file-list", w_full = true, gap = "$space.1", table.unpack(rows) },
		ui.column { w_full = true, gap = "$space.1", pt = if #rows > 0 then "$space.1" else nil, table.unpack(notes) },
	}
end

-- Whether there is more to show than the sentence.
local function has_details(p: Plan): boolean
	return #p.files.changed > 0 or #p.files.kept > 0 or p.commits > 0 or p.children > 0
end

local function plan_view(p: Props): Node
	return ui.presence(function(): string?
		if failure:get() ~= "" then
			return "failure"
		end
		local pl = plan:get()
		if plan_state:get() ~= "ready" or not pl then
			return nil
		end
		if #blockers(pl) > 0 then
			return "blocked"
		end
		if plain(pl) then
			return if pl.running then "running" else nil
		end
		return "plan"
	end, function(k: string): Node
		if k == "failure" then
			local w = failure:peek()
			local words = if w == "unsupported"
				then ui.t("chat.rewind.unsupported"):get()
				elseif w == "failed" or w == "" then ui.t("chat.rewind.failed"):get()
				else ui.t("chat.rewind.failed_because", { why = w }):get()
			return ui.column {
				id = "chat-rewind-failure",
				w_full = true,
				pt = "$space.2",
				gap = "$space.1",
				small(words, "$wavex.destructive.text"),
				ui.row {
					gap = "$space.2",
					ds.Button { ui.t("chat.rewind.as_new"), id = "chat-rewind-as-new", size = "sm", tone = "secondary", on_click = function()
						local words2 = text:peek()
						cancel()
						p.on_reuse(words2)
					end },
				},
			}
		elseif k == "blocked" then
			local pl = plan:peek() :: Plan
			local lines: { Node } = {}
			for _, b in blockers(pl) do
				table.insert(lines, small(ui.t(BLOCKER[b] or "chat.rewind.blocker_other")))
			end
			return ui.column {
				id = "chat-rewind-blocked",
				w_full = true,
				pt = "$space.2",
				gap = "$space.1",
				ui.column { w_full = true, gap = "$space.1", table.unpack(lines) },
				ui.row {
					gap = "$space.2",
					ds.Button { ui.t("chat.rewind.as_new"), id = "chat-rewind-as-new", size = "sm", tone = "secondary", on_click = function()
						local words2 = text:peek()
						cancel()
						p.on_reuse(words2)
					end },
				},
			}
		elseif k == "running" then
			return ui.column { id = "chat-rewind-plan", w_full = true, pt = "$space.2", small(ui.t("chat.rewind.stops")) }
		end
		local pl = plan:peek() :: Plan
		local choosable = pl.files.state == "available" and #pl.files.changed > 0
		return ui.column {
			id = "chat-rewind-plan",
			w_full = true,
			pt = "$space.2",
			gap = "$space.2",
			ui.text {
				function(): string
					return sentence(pl)
				end,
				id = "chat-rewind-sentence",
				wrap = true,
				min_w = 0,
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				color = "$text.secondary",
			},
			ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				flex_wrap = true,
				if choosable
					then ds.Segmented {
						id = "chat-rewind-choice",
						label = ui.t("chat.rewind.choice_label"),
						value = choice,
						options = {
							{ value = "restore", label = ui.t("chat.rewind.choice_restore") },
							{ value = "keep", label = ui.t("chat.rewind.choice_keep") },
						},
					}
					else nil,
				if has_details(pl)
					then ds.Button {
						ui.text { ui.t("chat.rewind.details") },
						git.chevron(function(): number
							return git.fold_angle(open_details:get())
						end, 12),
						id = "chat-rewind-details-toggle",
						label = ui.t("chat.rewind.details"),
						expanded = function(): boolean
							return open_details:get()
						end,
						size = "sm",
						tone = "ghost",
						gap = "$space.1",
						on_click = function()
							open_details:set(not open_details:peek())
						end,
					}
					else nil,
			},
			ui.show(function(): boolean
				return open_details:get()
			end, function(): Node
				return details(pl)
			end),
		}
	end, { w_full = true })
end

local function file_chip(f: File, i: number): Node
	return ui.row {
		gap = "$space.1",
		items = "center",
		pl = "$space.2",
		pr = "$space.1",
		h = 28,
		rounded = "$radius.md",
		bg = "$wavex.secondary.bg",
		ds.Icon { name = if f.kind == "image" then "gallery" else "document", size = 14, color = "$text.secondary" },
		ui.text { f.name, literal = true, truncate = true, max_w = 220, text_size = "$font.size.sm", color = "$text.primary" },
		ds.IconButton {
			icon = "close",
			size = "sm",
			tone = "quiet",
			label = ui.t("chat.rewind.remove_file", { name = f.name }),
			on_click = function()
				local list = table.clone(files:peek())
				table.remove(list, i)
				files:set(list)
				files_changed:set(true)
			end,
		},
	}
end

local function add_files()
	ui.open_files({ title = ui.t("chat.composer.attach_files"):get(), multiple = true }):after(function(picked: any)
		if type(picked) ~= "table" or #picked == 0 then
			return
		end
		local list = table.clone(files:peek())
		for _, f in picked do
			local path = if type(f) == "string" then f else f.path
			if type(path) == "string" and path ~= "" then
				local name = string.match(path, "[^/\\]+$") or path
				local lower = string.lower(name)
				local image = string.match(lower, "%.png$") or string.match(lower, "%.jpe?g$") or string.match(lower, "%.webp$")
				table.insert(list, { kind = if image then "image" else "file", name = name, path = path, on_host = false })
			end
		end
		files:set(list)
		files_changed:set(true)
	end, function() end)
end

-- The words being edited, in the bubble's own type (ds/user_message: the prose size and line, the bubble's padding and corners) inside a field's edge, so nothing jumps when the message opens.
-- Its name, not a label over it: the words stand where the message stood. One line to start, it grows to twelve, then scrolls.
-- A step less padding above and below than the bubble's, so the field and its buttons take no more room than the bubble and its actions did.
local BUBBLE_PX, BUBBLE_PY, MAX_LINES = 16, 8, 12
local BubbleField = ui.component(function(props: { disabled: boolean?, on_key: (e: any) -> boolean }): Node
	local focused = ui.use_state(false)
	local hovered = ui.use_state(false)
	local measure = ui.ref()
	local input = ui.ref()
	local line = ui.theme.get("wavex.prose.line") :: number? or 24
	local height = ui.computed(function(): number
		return math.clamp(measure.height or line, line, line * MAX_LINES) + BUBBLE_PY * 2 + 2
	end)
	local area = field.input({
		ref = input,
		value = text,
		label = ui.t("chat.rewind.field"),
		wrap = true,
		line_height = line,
		disabled = props.disabled,
		on_mount = function(el)
			el:focus()
		end,
		on_key = props.on_key,
	}, "md", focused)
	area.text_size = "$wavex.prose.size"
	return field.frame {
		id = "chat-rewind-field",
		size = "md",
		focused = focused,
		hovered = hovered,
		w_full = true,
		h = ui.tween(height, { duration = 160, ease = "out(3)" }),
		px = "$space.4",
		py = "$space.2",
		rounded = "$wavex.prose.bubble.radius",
		items = "stretch",
		relative = true,
		overflow = "hidden",
		on_click = function()
			local el = input:peek()
			if el then
				el:focus()
			end
		end,
		ui.textarea(area),
		ui.text {
			ref = measure,
			absolute = true,
			left = ui.raw(BUBBLE_PX, "the bubble's padding, where the words wrap"),
			right = ui.raw(BUBBLE_PX, "the bubble's padding, where the words wrap"),
			top = 0,
			opacity = 0,
			pointer_events = "none",
			aria_hidden = true,
			wrap = true,
			text_size = "$wavex.prose.size",
			line_height = line,
			function(): string
				return text:get() .. "\u{200B}"
			end,
		},
	}
end)

-- The message in place, being edited.
local function Editor(p: Props, m: Message): Node
	return ui.column {
		id = "chat-rewind-editor",
		w_full = true,
		gap = "$space.2",
		items = "end",
		ui.show(function(): boolean
			return #files:get() > 0
		end, function(): Node
			return ui.row {
				id = "chat-rewind-files",
				flex_wrap = true,
				justify = "end",
				gap = "$space.2",
				max_w = "80%",
				ui.each(ui.computed(function(): { any }
					local out = {}
					for i, f in files:get() do
						table.insert(out, { key = `{i}:{f.path}`, f = f, i = i })
					end
					return out
				end), function(item: any): Node
					return file_chip(item.f, item.i)
				end, { key = function(item: any): string
					return item.key
				end }),
			}
		end),
		-- The plan, when there is one to say, brings its own space above it: nothing said, nothing between the field and its buttons but their gap.
		ui.column {
			w_full = true,
			BubbleField {
				disabled = sending:peek(),
				on_key = function(e: any): boolean
					if e.key == "Escape" and not (e.shift or e.cmd or e.alt or e.ctrl) then
						cancel()
						return true
					end
					if e.key == "Enter" and not (e.shift or e.cmd or e.alt or e.ctrl) then
						M._send(p)
						return true
					end
					return false
				end,
			},
			plan_view(p),
		},
		-- The keys are in the buttons' tooltips: Enter sends, Esc cancels.
		ui.row {
			w_full = true,
			gap = "$space.2",
			items = "center",
			ds.IconButton {
				icon = "paperclip",
				size = "sm",
				label = ui.t("chat.composer.attach_files"),
				on_click = add_files,
			},
			ui.div { grow = 1 },
			ds.Button { ui.t("common.cancel"), id = "chat-rewind-cancel", size = "sm", tone = "ghost", tooltip = ui.shortcut_text("escape"), on_click = cancel },
			ds.Button {
				ui.t("chat.rewind.send"),
				id = "chat-rewind-send",
				size = "sm",
				tone = "primary",
				tooltip = ui.shortcut_text("enter"),
				busy = function(): boolean
					return sending:get()
				end,
				disabled = function(): boolean
					local pl = plan:get()
					return sending:get() or (trim(text:get()) == "" and #files:get() == 0) or (pl ~= nil and #blockers(pl) > 0)
				end,
				on_click = function()
					M._send(p)
				end,
			},
		},
	}
end

-- The line's own words, after its mark: the buttons that follow keep their padding as the gap to them.
local function said_line(key: string): Node
	return ui.row {
		gap = "$space.2",
		items = "center",
		shrink = 0,
		color = "$text.tertiary",
		ds.Icon { name = "restart", size = 14 },
		ui.text { ui.t(key), text_size = "$font.size.sm", line_height = "$font.line.sm", color = "$text.tertiary" },
	}
end

-- The quiet line over the message an edit put in place of another.
local function Line(p: Props, chat: string, d: Done, m: Message): Node
	local function can_undo(): boolean
		local now = done:get()[chat]
		if not now or now.refused or now.undoing then
			return false
		end
		-- Until the person sends again.
		local seen = false
		for _, x in p.messages:get() :: { Message } do
			if x.id == m.id then
				seen = true
			elseif seen and x.role == "user" and x.sender == nil then
				return false
			end
		end
		return seen
	end
	-- The link that stays comes last, its words on the bubble's right edge; Undo, while it can, and a refusal stand before it.
	return ui.row {
		id = "chat-rewind-line",
		w_full = true,
		justify = "end",
		items = "center",
		pb = "$space.1",
		color = "$text.tertiary",
		said_line("chat.rewind.edited"),
		ui.show(can_undo, ds.Button {
			ui.t("chat.rewind.undo"),
			id = "chat-rewind-undo",
			size = "sm",
			tone = "ghost",
			on_click = function()
				local now = done:peek()[chat]
				if not now then
					return
				end
				local all = table.clone(done:peek())
				all[chat] = table.clone(now)
				all[chat].undoing = true
				done:set(all)
				local answer = rewind.undo(chat, now.earlier, p.device())
				local function failed(why: any)
					local again = table.clone(done:peek())
					if again[chat] then
						again[chat] = table.clone(again[chat])
						again[chat].undoing = nil
						again[chat].refused = said(why)
						done:set(again)
					end
				end
				if not answer then
					failed("unsupported")
					return
				end
				answer:after(function(got: any)
					local again = table.clone(done:peek())
					local taken, kept = rewind.taken_back(got), rewind.undo_kept(got)
					again[chat] = if taken or #kept > 0
						then { after = now.after, was = now.was, earlier = now.earlier, taken = taken, kept = if #kept > 0 then kept else nil }
						else nil
					kept_open:set(false)
					done:set(again)
				end, failed)
			end,
		}),
		ui.show(function(): boolean
			local now = done:get()[chat]
			return now ~= nil and now.refused ~= nil
		end, ui.text {
			ui.t("chat.rewind.undo_refused"),
			id = "chat-rewind-undo-refused",
			-- Between the line's words and the link, as far from each as a button's words are.
			px = "$wavex.space.snug",
			text_size = "$font.size.sm",
			line_height = "$font.line.sm",
			color = "$text.tertiary",
		}),
		ds.Button {
			ui.t("chat.rewind.see_before"),
			id = "chat-rewind-see-before",
			size = "sm",
			tone = "ghost",
			flush = "end",
			on_click = function()
				p.open_chat(d.earlier)
			end,
		},
	}
end

-- After an undo: where the edit's reply went, if it had one by then, and the files the undo left as they are now (each with why, folded under), quietly, in the same place.
local function TakenLine(p: Props, d: Done): Node
	local kept = d.kept or {}
	local rows: { Node } = {}
	for _, k in kept do
		table.insert(rows, path_row(k.path, function(): string
			return REASON[k.reason] or REASON.notRecorded
		end))
	end
	local stayed = ui.t("chat.rewind.undo_kept", { n = #kept })
	return ui.column {
		id = "chat-rewind-taken",
		w_full = true,
		items = "end",
		gap = "$space.1",
		pb = "$space.1",
		ui.row {
			justify = "end",
			items = "center",
			flex_wrap = true,
			color = "$text.tertiary",
			said_line(if d.taken then "chat.rewind.taken_back" else "chat.rewind.undone"),
			if d.taken
				then ds.Button {
					ui.t("chat.rewind.open_taken"),
					id = "chat-rewind-open-taken",
					size = "sm",
					tone = "ghost",
					-- The last thing on the line ends on the bubble's right edge.
					flush = if #kept > 0 then nil else "end",
					on_click = function()
						if d.taken then
							p.open_chat(d.taken)
						end
					end,
				}
				else nil,
			if #kept > 0
				then ds.Button {
					ui.text { stayed },
					git.chevron(function(): number
						return git.fold_angle(kept_open:get())
					end, 12),
					id = "chat-rewind-kept-toggle",
					label = stayed,
					expanded = function(): boolean
						return kept_open:get()
					end,
					size = "sm",
					tone = "ghost",
					gap = "$space.1",
					flush = "end",
					on_click = function()
						kept_open:set(not kept_open:peek())
					end,
				}
				else nil,
		},
		if #kept > 0
			then ui.show(function(): boolean
				return kept_open:get()
			end, function(): Node
				-- A long list scrolls in its own box, as in the edit's own fold. Under it, as much room to the bubble as the line's words have.
				return ui.column {
					w_full = true,
					max_w = KEPT_W,
					pb = "$space.2",
					if #rows > FILES_SHOWN
						then ui.scroll {
							id = "chat-rewind-kept",
							w_full = true,
							h = ui.raw(FILES_SHOWN * FILE_ROW, "six files' rows, the rest scrolled to"),
							fade = { 8, 8 },
							fade_overflow = true,
							ui.column { w_full = true, gap = "$space.1", table.unpack(rows) },
						}
						else ui.column { id = "chat-rewind-kept", w_full = true, gap = "$space.1", table.unpack(rows) },
				}
			end)
			else nil,
	}
end

-- Whether the person has sent something after `m`.
local function sent_since(p: Props, m: Message): boolean
	local seen = false
	for _, x in p.messages:get() :: { Message } do
		if x.id == m.id then
			seen = true
		elseif seen and x.role == "user" and x.sender == nil then
			return true
		end
	end
	return false
end

-- What the transcript asks of an edit (ds/transcript `edit`).
function M.edit(p: Props): T.Edit
	return {
		can = function(m: Message): boolean
			if m.role ~= "user" or m.sender ~= nil or m.waiting ~= nil or (p.shared and p.shared()) then
				return false
			end
			if not rewind.can(p.device()) then
				return false
			end
			local _, editable = own_files(m)
			return editable
		end,
		start = function(m: Message)
			start(p, m)
		end,
		editing = function(): string?
			local e = editing:get()
			return if e and e.chat == p.chat() then e.id else nil
		end,
		editor = function(m: Message): Node
			return Editor(p, m)
		end,
		above = function(m: Message, prev: () -> Message?): Node?
			if m.role ~= "user" then
				return nil
			end
			return ui.presence(function(): string?
				local chat = p.chat()
				local d = if chat then done:get()[chat] else nil
				if not d then
					return nil
				end
				local before = prev()
				local at = if before then before.id else nil
				if at ~= d.after then
					return nil
				end
				-- Undone: over the message back in its place, until the person sends again.
				if d.taken or (d.kept and #d.kept > 0) then
					return if sent_since(p, m) then nil else `{chat}\0taken`
				end
				return if m.id == d.was then nil else chat
			end, function(key: string): Node
				local chat = string.match(key, "^(.-)%ztaken$")
				if chat then
					return TakenLine(p, done:peek()[chat])
				end
				return Line(p, key, done:peek()[key], m)
			end, { w_full = true })
		end,
	}
end

-- Your last message in the chat, if it can be edited where it stands now (nil otherwise).
function M.last(p: Props): Message?
	local ed = M.edit(p)
	local list = p.messages:peek() :: { Message }
	for i = #list, 1, -1 do
		local m = list[i]
		if m.role == "user" and m.sender == nil then
			return if ed.can(m) then m else nil
		end
	end
	return nil
end

-- Opens your last message to edit where it stands (the palette's "Edit your last message", Shift+↑); false where it can't.
function M.edit_last(p: Props): boolean
	local m = M.last(p)
	if not m then
		return false
	end
	M.edit(p).start(m)
	return true
end

-- The composer's keys, while nothing is typed: Shift+↑ edits your last message.
function M.keys(e: any, p: Props): boolean
	if e.key ~= "ArrowUp" or not e.shift or e.cmd or e.alt or e.ctrl then
		return false
	end
	return M.edit_last(p)
end

-- The chat's page's props: the chat `which` names, as the store has it.
function M.props_for(which: () -> string?): Props
	local store = require("@app/screens/chat/store") :: any
	local route = require("@app/screens/shell/route") :: any
	local shared = require("@app/screens/chat/shared") :: any
	return {
		chat = which,
		device = function(): string?
			local s = store.session:get()
			return if s and s.id == which() then s.device else nil
		end,
		messages = store.messages,
		shared = function(): boolean
			return route.team_chat(which()) ~= nil
		end,
		on_reuse = function(words: string)
			shared.lay { text = words, atoms = {}, cargo = {}, quotes = {} }
		end,
		open_chat = function(chat: string)
			route.open_session(chat)
		end,
	}
end

-- Whether an edit is open in the chat.
function M.editing(chat: string?): boolean
	local e = editing:peek()
	return e ~= nil and e.chat == chat
end

return M
