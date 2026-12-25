-- An agent's chat beside the dock's strip: a small chat window with its face, name and what it is on, its own conversation's latest messages (the person's on the right, the agent's on the left, the work in between as one quiet line, pictures as small previews), what it asks of the person to answer in place, and a field to write to it. The window's host (src/chat.rs) serves it as it serves the main window: `chat.open` names the chat, `chat.session`, `chat.messages` and `chat.draft` carry it, and `chat.send`, `chat.respond`, `chat.interrupt` act on it. A test or a picture of the dock has no host: everything asked of it goes through pcall.

local ds = require("@ds")
local field = require("@ds/field")
local ask = require("@ds/composer_ask")
local Markdown = require("@ds/markdown")
local AgentMentions = require("@ds/agent_mentions")
require("@app/screens/chat/agent_refs")
local motion = require("@ds/motion")
local status = require("@ds/status")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local ReplyImages = require("@app/screens/chat/reply_images")
local dock = require("@app/dock/model")

local M = {}

-- What the conversation's tail shows of: the latest messages, enough for a glance.
M.LAST = 60
M.HEAD = 64
-- The field's line, and how many lines it grows to before it scrolls.
local LINE = 20
local LINES = 5
-- The work line's height, whatever it says.
local WORK_H = 28
-- How far the list's cut edges fade.
local FADE = 28

M.session = ui.shared("chat.session", nil :: any)
M.messages = ui.shared("chat.messages", {} :: { any })
M.draft = ui.shared("chat.draft", { id = "", text = "" } :: any)

local function quietly(name: string, arg: any)
	local ok, pending = pcall(ui.call, name, arg)
	if ok and pending then
		pending:after(function() end, function() end)
	end
end

-- The chat the host was last asked to serve, so it is asked once for each.
local watching = ""
function M.watch(id: string?)
	local key = id or ""
	if watching == key then
		return
	end
	watching = key
	pcall(ui.invoke, "chat.open", id)
	if id then
		pcall(ui.invoke, "sessions.seen", id)
	end
end

-- One line of the conversation: a message's words, a run of the agent's work, a few pictures, the agent's dots while it is at work, and the room under the last.
export type Item = {
	id: string,
	kind: "text" | "work" | "images" | "typing" | "foot",
	of: string?,
	mine: boolean?,
	text: string?,
	live: boolean?,
	failed: boolean?,
	tools: { any }?,
	images: { { src: string, alt: string } }?,
	attached: boolean?,
}

-- The words a work line says for each kind of step, as a reply's activity counts them (ds/activity).
local PHRASES: { { kind: string, key: string } } = {
	{ kind = "search", key = "ds.activity.phrase.search" },
	{ kind = "glob", key = "ds.activity.phrase.glob" },
	{ kind = "read", key = "ds.activity.phrase.read" },
	{ kind = "exec", key = "ds.activity.phrase.exec" },
	{ kind = "edit", key = "ds.activity.phrase.edit" },
	{ kind = "write", key = "ds.activity.phrase.write" },
	{ kind = "web", key = "ds.activity.phrase.web" },
	{ kind = "todo", key = "ds.activity.phrase.todo" },
	{ kind = "agent", key = "ds.activity.phrase.agent" },
}
local ICONS: { [string]: string } = {
	exec = "terminal",
	read = "document",
	edit = "pen",
	write = "document-add",
	search = "magnifer",
	glob = "folder-with-files",
	web = "global",
	todo = "checklist",
	agent = "side-chat",
	cloud = "cloud",
	git = "git-branch",
}

local function one_line(s: string?): string
	return (string.gsub(string.gsub(s or "", "%s+", " "), "^ ", ""))
end

-- What a run of work says: the step under way while it runs; done, the one step it took, or how many of each.
function M.work_words(tools: { any }, live: boolean): string
	local now: any = nil
	if live then
		for i = #tools, 1, -1 do
			if tools[i].live then
				now = tools[i]
				break
			end
		end
		now = now or tools[#tools]
	elseif #tools == 1 then
		now = tools[1]
	end
	if now and type(now.verb) == "string" and now.verb ~= "" then
		local target = one_line(now.target)
		return if target ~= "" then `{now.verb} {target}` else now.verb
	end
	local counts: { [string]: number } = {}
	local failed = 0
	for _, t in tools do
		counts[t.kind] = (counts[t.kind] or 0) + 1
		if t.failed then
			failed += 1
		end
	end
	local said: { string } = {}
	for _, p in PHRASES do
		local n = counts[p.kind]
		if n then
			table.insert(said, ui.t(p.key, { n = n }):get())
		end
	end
	if failed > 0 then
		table.insert(said, ui.t("ds.activity.failed", { n = tostring(failed) }):get())
	end
	local s = table.concat(said, " · ")
	return string.upper(string.sub(s, 1, 1)) .. string.sub(s, 2)
end

-- The glyph of a run of work: the kind of step it took most.
function M.work_icon(tools: { any }): string
	local counts: { [string]: number } = {}
	local best, most = "exec", 0
	for _, t in tools do
		local n = (counts[t.kind] or 0) + 1
		counts[t.kind] = n
		if n > most and ICONS[t.kind] then
			best, most = t.kind, n
		end
	end
	return ICONS[best] or "terminal"
end

-- The steps a block of work holds, its folded ones too; thinking isn't work to show.
local function steps_of(b: any, into: { any })
	for _, t in b.tools or {} do
		if t.kind ~= "thought" then
			table.insert(into, t)
		end
	end
	for _, inner in b.blocks or {} do
		if inner.kind == "tools" or inner.kind == "work" then
			steps_of(inner, into)
		end
	end
end

-- A long reply's blocks, as the host keeps them aside.
local function aside(id: string): { any }
	local ok, list = pcall(ui.call_sync, "chat.reply_blocks", id)
	return if ok and type(list) == "table" then list else {}
end

-- The conversation's tail as the panel's lines: work that follows work is one line, whoever's message it was in.
function M.items(all: { any }, live: any, running: boolean, last: number?): { Item }
	local out: { Item } = {}
	local function work(id: string, tools: { any }, on: boolean)
		if #tools == 0 then
			return
		end
		local prev = out[#out]
		if prev and prev.kind == "work" then
			local merged = table.clone(prev.tools :: { any })
			for _, t in tools do
				table.insert(merged, t)
			end
			out[#out] = { id = prev.id, kind = "work", tools = merged, live = (on or prev.live == true) and running }
		else
			table.insert(out, { id = id, kind = "work", tools = table.clone(tools), live = on and running })
		end
	end
	local function words(id: string, of: string, text: string, mine: boolean, on: boolean, failed: boolean)
		if text == "" then
			return
		end
		local prev = out[#out]
		if prev and prev.kind == "text" and prev.of == of then
			out[#out] = { id = prev.id, kind = "text", of = of, mine = mine, text = `{prev.text}\n\n{text}`, live = on, failed = failed }
		else
			table.insert(out, { id = id, kind = "text", of = of, mine = mine, text = text, live = on, failed = failed })
		end
	end
	local function pictures(id: string, list: { { src: string, alt: string } }, mine: boolean, attached: boolean)
		if #list > 0 then
			table.insert(out, { id = id, kind = "images", mine = mine, images = list, attached = attached })
		end
	end
	for i = math.max(1, #all - (last or M.LAST) + 1), #all do
		local m = all[i]
		local streaming = m.streaming == true or m.waiting == "working"
		if m.role == "user" then
			local text = if type(m.text) == "string" then m.text else ""
			words(`{m.id}:words`, m.id, text, true, false, m.waiting == "failed")
			local shown: { { src: string, alt: string } } = {}
			for _, a in m.attachments or {} do
				if a.kind == "image" and type(a.src) == "string" and a.src ~= "" then
					table.insert(shown, { src = a.src, alt = a.name or "" })
				end
			end
			pictures(`{m.id}:attached`, shown, true, true)
		elseif m.role == "assistant" then
			local blocks = m.blocks
			if blocks == nil and m.runs ~= nil then
				blocks = aside(m.id)
			end
			if blocks ~= nil then
				for _, b in blocks do
					if b.kind == "text" then
						local text = b.text or ""
						if streaming and live and live.id == m.id and live.part == b.id and type(live.part_text) == "string" then
							text = live.part_text
						end
						words(`{m.id}:{b.id}`, m.id, text, false, streaming, false)
					elseif b.kind == "tools" or b.kind == "work" then
						local steps: { any } = {}
						steps_of(b, steps)
						local on = b.live == true
						for _, t in steps do
							on = on or t.live == true
						end
						work(`{m.id}:{b.id}`, steps, on and streaming)
					elseif b.kind == "images" then
						local shown: { { src: string, alt: string } } = {}
						for _, it in b.images or {} do
							table.insert(shown, { src = it.path, alt = it.name or "" })
						end
						pictures(`{m.id}:{b.id}`, shown, false, false)
					end
				end
			else
				local steps: { any } = {}
				steps_of(m, steps)
				local on = false
				for _, t in steps do
					on = on or t.live == true
				end
				work(`{m.id}:work`, steps, on and streaming)
				local text = if type(m.text) == "string" then m.text else ""
				if streaming and live and live.id == m.id and type(live.text) == "string" and live.text ~= "" then
					text = live.text
				end
				words(`{m.id}:words`, m.id, text, false, streaming, false)
			end
		end
	end
	-- At work with nothing coming in to show it: the dots.
	local tail = out[#out]
	if running and (tail == nil or tail.mine or not tail.live) then
		table.insert(out, { id = "typing", kind = "typing" })
	end
	if #out > 0 then
		table.insert(out, { id = "foot", kind = "foot" })
	end
	return out
end

-- A soft light that runs along a line of text while its step is under way: the engine moves it, no script runs for it.
local SWEEP = 360
local shimmer = ui.bitmap(SWEEP * 2, 1, function(x: number, _y: number): number
	local d = math.abs((x % SWEEP) - SWEEP / 2)
	return 0.5 + 0.5 * math.exp(-(d / 48) ^ 2)
end)

-- Who the panel's call button reaches: nobody's in a call, this agent is, or another is.
export type CallState = "idle" | "this" | "other"

type Props = {
	agent: () -> roster.Agent?,
	-- The conversation shown: the agent's own.
	chat: () -> string?,
	close: () -> (),
	main: () -> (),
	call: () -> (),
	call_state: () -> CallState,
	call_label: () -> string,
	-- Shown inside the sidebar rather than beside a strip: a way back to the list in place of a close and a pin.
	inline: boolean?,
}

function M.Panel(props: Props): Node
	local function name(): string
		local a = props.agent()
		return if a then a.name else ""
	end
	local function ready(): any
		local s = M.session:get()
		local id = props.chat()
		return if s and id and s.id == id and s.state ~= "loading" then s else nil
	end
	local function running(): boolean
		local s = ready()
		return s ~= nil and s.running == true
	end

	ui.effect(function()
		M.watch(props.chat())
	end)
	ui.on_cleanup(function()
		M.watch(nil)
	end)

	-- The pictures a reply names or shows, and the ones the person attached, read as the main window's transcript reads them.
	local function picture_session(): any
		local s = ready()
		if not s then
			return nil
		end
		return { id = s.id, device = s.device, cwd = s.cwd, here = sessions.here:get() }
	end
	local shown_pictures = ReplyImages.for_session(picture_session)
	local sent_pictures = ReplyImages.for_attachments(picture_session)

	local items = ui.computed(function(): { Item }
		if not ready() then
			return {}
		end
		return M.items(M.messages:get(), M.draft:get(), running())
	end)

	-- The request just answered, on its way to the agent: it goes from the panel at once, and comes back with why if the answer didn't reach it.
	local answered = ui.state("dock_panel_answered", "")
	-- What it asks: a request to approve, or a question to answer.
	local function asked(): any
		local s = ready()
		local a = if s and s.ask then s.ask else nil
		return if a and a.request ~= answered:get() then a else nil
	end
	local chosen = ui.state("dock_panel_chosen", {} :: { [string]: boolean })
	local text = ui.state("dock_panel_text", "")
	local said = ui.state("dock_panel_said", "")
	local field_ref = ui.ref()

	local function question(): any
		local a = asked()
		return if a and a.kind == "question" then a.question else nil
	end
	local function picked(): { string }
		local q = question()
		local out: { string } = {}
		if q then
			for _, o in q.options do
				if chosen:get()[o.value] then
					table.insert(out, o.value)
				end
			end
		end
		return out
	end
	local function has_text(): boolean
		return string.find(text:get(), "%S") ~= nil
	end

	local function respond(decision: string, extra: { [string]: any }?)
		local id, a = props.chat(), asked()
		if not id or not a then
			return
		end
		local args: { [string]: any } = { id = id, request = a.request, decision = decision }
		for k, v in extra or {} do
			args[k] = v
		end
		local request = a.request
		local function failed(err: any)
			if answered:peek() == request then
				answered:set("")
			end
			said:set(parts.why(err))
		end
		ui.batch(function()
			answered:set(request)
			said:set("")
		end)
		local ok, pending = pcall(ui.call, "chat.respond", args)
		if ok and pending then
			pending:after(function() end, failed)
		else
			failed(pending)
		end
	end

	local function send()
		local id = props.chat()
		local words = text:peek()
		if not id then
			return
		end
		if question() then
			local values = picked()
			if #values == 0 and not string.find(words, "%S") then
				return
			end
			respond("answer", { values = values, text = words })
			ui.batch(function()
				text:set("")
				chosen:set({})
			end)
			return
		end
		if not string.find(words, "%S") then
			return
		end
		ui.batch(function()
			text:set("")
			said:set("")
		end)
		local ok, pending = pcall(ui.call, "chat.send", { session = id, text = words })
		local function failed(err: any)
			said:set(parts.why(err))
			if text:peek() == "" then
				text:set(words)
			end
		end
		if ok and pending then
			pending:after(function() end, failed)
		elseif not ok then
			failed(pending)
		end
	end

	-- The button at the field's end: send what is written, else stop the agent at work.
	local function stops(): boolean
		return running() and not has_text() and question() == nil
	end
	local function can_send(): boolean
		if stops() then
			return true
		end
		return has_text() or (question() ~= nil and #picked() > 0)
	end

	local function focus_field()
		local el = field_ref:peek()
		if el then
			el:focus()
		end
	end

	-- A round button in the head.
	local function head_button(p: { [string]: any }): Node
		-- lg is the sm step, 28 square: as tall as the panel's other small buttons.
		p.size = "lg"
		p.rounded = "$radius.full"
		p.tooltip_side = "bottom"
		return ds.IconButton(p :: any)
	end

	local function subtitle(): string
		local a = props.agent()
		if not a then
			return ""
		end
		local c = dock.main_chat(a)
		local note = if c then model.note(c) else nil
		if note then
			return note
		end
		local q = asked()
		if q and q.kind == "approval" and q.approval then
			return q.approval.title
		elseif q and q.kind == "question" and q.question then
			return q.question.text
		end
		if running() or (c and (c.status == "working" or c.status == "waiting")) then
			return ui.t("dock.panel.working"):get()
		end
		if a.role and a.role ~= "" then
			return a.role
		end
		return dock.mood(a)
	end

	-- The call: this agent's to start, or to end while it is on; greyed while the app is in a call with someone else, which its tooltip and its name say.
	local function call_button(): Node
		local function state(): CallState
			return props.call_state()
		end
		return head_button {
			id = "dock-panel-call",
			icon = function(): string
				return if state() == "this" then "phone-down" else "waveform"
			end,
			label = props.call_label,
			tooltip = props.call_label(),
			color = function(): string
				local s = state()
				return if s == "this" then "$danger" elseif s == "other" then "$text.disabled" else "$text.secondary"
			end,
			cursor = function(): string
				return if state() == "other" then "default" else "pointer"
			end,
			hover = { bg = "$hover" },
			on_click = function()
				if state() ~= "other" then
					props.call()
				end
			end,
		}
	end

	local head = ui.row {
		id = "dock-panel-head",
		w_full = true,
		h = M.HEAD,
		shrink = 0,
		pl = if props.inline then "$space.2" else "$space.4",
		pr = "$space.3",
		gap = if props.inline then "$space.2" else "$space.3",
		items = "center",
		ui.show(function(): boolean
			return props.inline == true
		end, head_button {
			id = "dock-panel-back",
			icon = "arrow-left",
			label = ui.t("dock.back"),
			on_click = props.close,
		}),
		parts.Face { agent = props.agent, size = if props.inline then 28 else 34 },
		ui.column {
			grow = 1,
			min_w = 0,
			gap = 0,
			ds.Text {
				name,
				style = "body",
				weight = "$font.weight.semibold",
				truncate = true,
				literal = true,
			},
			ds.Text {
				subtitle,
				style = "caption",
				tone = "secondary",
				truncate = true,
				literal = true,
			},
		},
		ui.row {
			shrink = 0,
			gap = "$space.1",
			items = "center",
			-- In the sidebar the chat is part of it: nothing to keep open, and leaving it goes back to the list.
			ui.show(function(): boolean
				return props.inline ~= true
			end, head_button {
				id = "dock-panel-pin",
				icon = "pin",
				label = function(): string
					return ui.t(if dock.pinned:get() then "dock.panel.unpin" else "dock.panel.pin"):get()
				end,
				lit = function(): boolean
					return dock.pinned:get()
				end,
				on_click = function()
					dock.pinned:set(not dock.pinned:peek())
				end,
			}),
			-- Built again as its tooltip changes: a tooltip is given once.
			ui.presence(function(): string
				return `{props.call_state()}|{props.call_label()}`
			end, call_button),
			head_button {
				id = "dock-panel-main",
				icon = "arrow-up-right",
				label = ui.t("dock.panel.open_main"),
				on_click = props.main,
			},
			ui.show(function(): boolean
				return props.inline ~= true
			end, head_button {
				id = "dock-panel-close",
				icon = "close",
				label = ui.t("dock.panel.close"),
				on_click = props.close,
			}),
		},
	}

	local function bubble(now: State<Item>): Node
		local mine = now:peek().mine == true
		local content: Node
		if mine and #AgentMentions.ids(now:peek().text or "") > 0 then
			-- One that mentions an agent: its chip, with its picture, that opens that agent's chat here.
			content = Markdown {
				text = function(): string
					return AgentMentions.strip(now:get().text or "")
				end,
				small = true,
				breaks = true,
				open = function(target: string)
					local id = AgentMentions.id_of(target)
					if id then
						dock.opened:set(id)
					end
				end,
			}
		elseif mine then
			content = ui.text {
				function(): string
					return now:get().text or ""
				end,
				wrap = true,
				literal = true,
				selectable = true,
				text_size = "$wavex.prose.small.size",
				line_height = "$wavex.prose.small.line",
				color = "$text.primary",
			}
		else
			content = Markdown {
				text = function(): string
					return now:get().text or ""
				end,
				small = true,
				pictures = shown_pictures,
			}
		end
		return ui.column {
			class = if mine then "dock-mine" else "dock-theirs",
			w_full = true,
			items = if mine then "end" else "start",
			gap = "$space.1",
			ui.column {
				max_w = if mine then 272 else 304,
				px = "$space.3",
				py = "$wavex.space.snug",
				rounded = "$dock.bubble.radius",
				bg = if mine then "$dock.bubble.mine" else "$dock.bubble.theirs",
				content,
			},
			ui.show(function(): boolean
				return now:get().failed == true
			end, function(): Node
				return ds.Text { ui.t("dock.panel.not_sent"), style = "caption", tone = "danger" }
			end),
		}
	end

	-- A run of the agent's work, in one quiet grey line without a bubble: the step under way, with a light running along it, or what it did.
	local function work(now: State<Item>): Node
		local function live(): boolean
			return now:get().live == true
		end
		local function words(): string
			local it = now:get()
			return M.work_words(it.tools or {}, it.live == true)
		end
		return ui.row {
			class = "dock-work",
			w_full = true,
			h = WORK_H,
			pl = "$space.3",
			pr = "$space.3",
			gap = "$space.2",
			items = "center",
			role = "status",
			label = words,
			color = "$text.tertiary",
			ui.div {
				w = 14,
				h = 14,
				shrink = 0,
				items = "center",
				justify = "center",
				ui.presence(function(): string
					return if live() then "live" else M.work_icon(now:get().tools or {})
				end, function(icon: string): Node
					if icon == "live" then
						return status.Spinner { size = 13, ink = "$text.tertiary" }
					end
					return ds.Icon { name = icon :: any, size = 14 }
				end),
			},
			ui.presence(live, function(on: boolean): Node
				return ui.text {
					words,
					literal = true,
					truncate = true,
					min_w = 0,
					shrink = 1,
					text_size = "$font.size.sm",
					line_height = "$font.line.sm",
					color = if on then "$text.secondary" else "$text.tertiary",
					mask = if on and not motion.reduced_now()
						then { shimmer, w = SWEEP * 2, h = WORK_H, x = -SWEEP, y = 0, sweep = { x = SWEEP, y = 0, duration = 1800, frame_rate = 30 } }
						else nil,
				}
			end, { grow = 1, min_w = 0 }),
		}
	end

	-- Pictures as small previews, corners rounded: a reply's, or the ones the person sent.
	local function previews(now: State<Item>): Node
		local it = now:peek()
		local pictures = if it.attached then sent_pictures else shown_pictures
		local thumbs: { Node } = {}
		for i, p in it.images or {} do
			if i > 4 then
				break
			end
			ui.effect(function()
				pictures.fetch(p.src)
			end)
			local function ready_src(): string?
				local got = pictures.resolve(p.src)
				return if got and got.state == "ready" then got.src else nil
			end
			table.insert(
				thumbs,
				ui.div {
					class = "dock-picture",
					w = "$wavex.prose.thumb.w",
					h = "$wavex.prose.thumb.h",
					shrink = 0,
					rounded = "$wavex.prose.thumb.radius",
					bg = "$dock.bubble.theirs",
					border = 1,
					border_color = "$border.subtle",
					overflow = "hidden",
					label = p.alt,
					role = "img",
					ui.presence(function(): string
						return ready_src() or ""
					end, function(src: string): Node
						if src ~= "" then
							return ui.image { src = src, fit = "cover", w_full = true, h_full = true }
						end
						return ui.div {
							w_full = true,
							h_full = true,
							items = "center",
							justify = "center",
							color = "$text.tertiary",
							ds.Icon { name = "gallery", size = 18 },
						}
					end, { w_full = true, h_full = true }),
				}
			)
		end
		return ui.row {
			w_full = true,
			justify = if it.mine then "end" else "start",
			gap = "$space.2",
			table.unpack(thumbs),
		}
	end

	-- Three dots that breathe while the agent works on a reply; still where motion is turned down.
	local function dots(): Node
		local kids: { Node } = {}
		for i = 1, 3 do
			table.insert(
				kids,
				ui.div {
					w = 6,
					h = 6,
					rounded = "$radius.full",
					bg = "$text.tertiary",
					opacity = 0.5,
					on_mount = function(el: any)
						if not motion.reduced_now() then
							anime.animate(el, {
								opacity = { 0.35, 1 },
								y = { 0, -2 },
								duration = 520,
								delay = (i - 1) * 160,
								loop = true,
								alternate = true,
								ease = "inOut(2)",
							})
						end
					end,
				}
			)
		end
		return ui.row {
			id = "dock-panel-typing",
			w_full = true,
			label = function(): string
				return ui.t("dock.panel.typing", { name = name() }):get()
			end,
			role = "status",
			ui.row {
				h = 36,
				px = "$space.4",
				gap = "$space.1",
				items = "center",
				rounded = "$dock.bubble.radius",
				bg = "$dock.bubble.theirs",
				table.unpack(kids),
			},
		}
	end

	local function line(item: Item, _i: any, now: State<Item>): Node
		local body: Node
		if item.kind == "work" then
			body = work(now)
		elseif item.kind == "images" then
			body = previews(now)
		elseif item.kind == "typing" then
			body = dots()
		elseif item.kind == "foot" then
			return ui.div { w_full = true, h = 12 }
		else
			body = bubble(now)
		end
		return ui.column { w_full = true, px = "$space.4", pt = "$space.2", body }
	end

	local function empty(): Node
		return ui.column {
			id = "dock-panel-empty",
			w_full = true,
			grow = 1,
			items = "center",
			justify = "center",
			gap = "$space.3",
			px = "$space.6",
			parts.Face { agent = props.agent, size = 48, mood = false },
			ds.Text {
				function(): string
					return ui.t("dock.panel.empty", { name = name() }):get()
				end,
				style = "body",
				tone = "secondary",
				align = "center",
				literal = true,
			},
		}
	end

	local function loading(): Node
		return ui.column {
			w_full = true,
			grow = 1,
			px = "$space.4",
			pt = "$space.3",
			gap = "$space.3",
			ui.row { w_full = true, justify = "end", ds.Skeleton { w = 180, h = 36, rounded = "$dock.bubble.radius" } },
			ds.Skeleton { w = 240, h = 52, rounded = "$dock.bubble.radius" },
			ui.row { w_full = true, justify = "end", ds.Skeleton { w = 120, h = 36, rounded = "$dock.bubble.radius" } },
		}
	end

	local offset = ui.state("dock_panel_offset", 0)
	local at_end = ui.state("dock_panel_at_end", true)
	-- A chat opened, or come in: from its latest message.
	local shown_for = ""
	ui.effect(function()
		local key = `{props.chat() or ""}|{if ready() then "ready" else ""}`
		if key ~= shown_for then
			shown_for = key
			offset:set(1e9)
		end
	end)

	local conversation = ui.presence(function(): string
		if not ready() then
			return "loading"
		end
		return if #items:get() == 0 then "empty" else "list"
	end, function(k: string): Node
		if k == "loading" then
			return loading()
		elseif k == "empty" then
			return empty()
		end
		return ui.column {
			w_full = true,
			grow = 1,
			min_h = 0,
			relative = true,
			ui.list {
				id = "dock-panel-list",
				w_full = true,
				h_full = true,
				data = items,
				key = "id",
				measured = true,
				height = 56,
				follow = true,
				offset = offset,
				at_end = at_end,
				overscroll = "contain",
				-- What the list cuts at its edges fades: above, once scrolled; below, until it rests at its end.
				fade = function(): { number }
					return { if offset:get() > 1 then FADE else 0, if at_end:get() then 0 else FADE }
				end,
				row = line,
			},
			ui.show(function(): boolean
				return not at_end:get()
			end, function(): Node
				return ds.IconButton {
					id = "dock-panel-latest",
					icon = "arrow-down",
					label = ui.t("ds.transcript.jump_to_latest"),
					tooltip = false,
					size = "lg",
					absolute = true,
					left = (dock.PANEL_W - 32) // 2,
					bottom = 6,
					w = 32,
					h = 32,
					rounded = "$radius.full",
					bg = "$wavex.menu.solid",
					border = 1,
					border_color = "$border",
					shadow = "$wavex.menu.shadow",
					hover = { bg = "$wavex.menu.solid", color = "$text.primary" },
					on_click = function()
						offset:set(1e9)
					end,
				}
			end),
		}
	end, { w_full = true, grow = 1, min_h = 0 })

	-- What the agent asks, answered here: its question's options, or the request to approve with its two answers.
	local asking = ui.presence(function(): string
		local a = asked()
		return if a then `{a.kind}:{a.request}` else ""
	end, function(key: string): Node
		local a = asked()
		if key == "" or not a then
			return ui.div {}
		end
		local body: Node
		if a.kind == "approval" and a.approval then
			body = ui.column {
				w_full = true,
				ask.Approval { approval = a.approval },
				ui.row {
					w_full = true,
					px = "$space.4",
					pb = "$space.3",
					gap = "$space.2",
					justify = "end",
					ds.Button {
						ui.t("dock.panel.decline"),
						id = "dock-panel-decline",
						size = "sm",
						tone = "ghost",
						on_click = function()
							respond("deny")
						end,
					},
					ds.Button {
						ui.t("dock.panel.approve"),
						id = "dock-panel-approve",
						size = "sm",
						on_click = function()
							respond("once")
						end,
					},
				},
			}
		elseif a.kind == "question" and a.question then
			body = ui.column {
				w_full = true,
				pb = "$space.2",
				ask.Question {
					question = a.question,
					chosen = chosen,
					on_pick = function(value: string)
						local now = table.clone(chosen:peek())
						if a.question.multi then
							now[value] = not now[value] or nil
						else
							now = { [value] = true }
						end
						chosen:set(now)
					end,
					on_close = function()
						respond("deny")
					end,
				},
			}
		else
			return ui.div {}
		end
		return ui.column {
			id = "dock-panel-ask",
			w_full = true,
			px = "$space.3",
			pb = "$space.2",
			ui.column {
				w_full = true,
				rounded = "$dock.field.radius",
				bg = "$dock.bubble.theirs",
				border = 1,
				border_color = "$border.subtle",
				max_h = 280,
				overflow = "hidden",
				body,
			},
		}
	end, { w_full = true, shrink = 0 })

	-- The field: a line that grows as it is written in, Enter sends, Shift+Enter starts a new line.
	local focused = ui.state("dock_panel_focused", false)
	local measure = ui.ref()
	local tall = ui.computed(function(): number
		local h = measure.height or LINE
		return math.clamp(h, LINE, LINE * LINES)
	end)
	local area = ui.textarea(field.input({
		id = "dock-panel-field",
		ref = field_ref,
		value = text,
		label = function(): string
			return ui.t(if question() then "dock.panel.answer" else "dock.panel.placeholder", { name = name() }):get()
		end,
		placeholder = function(): string
			return ui.t(if question() then "dock.panel.answer" else "dock.panel.placeholder", { name = name() }):get()
		end,
		wrap = true,
		line_height = LINE,
		on_mount = function(el: any)
			el:focus()
		end,
		on_key = function(e: any): boolean
			if e.key == "Enter" and not e.shift and not e.alt and not e.cmd and not e.ctrl then
				send()
				return true
			end
			return false
		end,
	} :: any, "md", focused))

	local composer = ui.column {
		w_full = true,
		shrink = 0,
		px = "$space.3",
		pb = "$space.3",
		ds.Text { said, id = "dock-panel-said", style = "caption", tone = "danger", px = "$space.2", pb = "$space.1", invisible = function(): boolean
			return said:get() == ""
		end },
		ui.row {
			id = "dock-panel-composer",
			w_full = true,
			-- One line is the lg step, 40, and the send button in it the sm step, 28: as far from the field's top, foot and right edge, 6 with the edge.
			min_h = 40,
			pl = "$space.4",
			pr = ui.raw(5, "the send button's inset, its edge's 1 with it as far as from the top and the foot"),
			py = ui.raw(5, "the send button's inset, its edge's 1 with it as far as from the right"),
			gap = "$space.2",
			items = "end",
			rounded = "$dock.field.radius",
			bg = "$wavex.field.bg",
			border = 1,
			border_color = function(): string
				return if focused:get() then "$border.strong" else "$wavex.field.edge"
			end,
			cursor = "text",
			on_click = focus_field,
			ui.column {
				grow = 1,
				min_w = 0,
				h = ui.tween(ui.computed(function(): number
					return tall:get() + 2 * 4
				end), { duration = 140, ease = "out(3)" }),
				justify = "center",
				relative = true,
				overflow = "hidden",
				ui.row { w_full = true, h = tall, area },
				ui.text {
					ref = measure,
					absolute = true,
					left = 0,
					right = 0,
					top = 0,
					opacity = 0,
					pointer_events = "none",
					aria_hidden = true,
					wrap = true,
					text_size = "$font.size.md",
					line_height = LINE,
					function(): string
						return text:get() .. "\u{200B}"
					end,
				},
			},
			ds.Button {
				id = "dock-panel-send",
				size = "sm",
				shape = "pill",
				icon = true,
				tone = function(): string
					return if can_send() then "primary" else "secondary"
				end,
				shrink = 0,
				label = function(): string
					return ui.t(if stops() then "dock.panel.stop" elseif question() then "dock.panel.send_answer" else "dock.panel.send"):get()
				end,
				disabled = function(): boolean
					return not can_send()
				end,
				on_click = function()
					if stops() then
						local id = props.chat()
						if id then
							quietly("chat.interrupt", id)
						end
					else
						send()
					end
					focus_field()
				end,
				ds.Icon {
					name = function(): string
						return if stops() then "stop" else "arrow-up"
					end,
					size = 16,
				},
			},
		},
	}

	return ui.column {
		id = "dock-panel",
		w_full = true,
		h_full = true,
		role = "dialog",
		label = function(): string
			return ui.t("dock.panel.label", { name = name() }):get()
		end,
		on_key = function(e: any): boolean
			if e.key == "Escape" and not e.shift and not e.cmd and not e.alt then
				props.close()
				return true
			end
			return false
		end,
		head,
		conversation,
		asking,
		composer,
	}
end

return M
