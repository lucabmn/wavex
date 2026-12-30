--!strict
-- A chat whose account hit its plan limit, said calmly above the composer instead of as an error (account/limits, target/polish/VERTRAG-LIMITS.md):
-- which account, when it resets (the clock time and what's left), and the ways on: "Use <next account>", "Wait until 14:20", "Switch model…".
-- After "Wait" it says the chat goes on by itself, with "Use … now" and "Don't wait". Where the agent has more than one account there, a quiet "Order of accounts…" opens their order in Settings → Providers. A chat that went on with the next account by itself leaves a line in the transcript (`M.Line`).
-- Keys as on the question card, while nothing is typed: 1–3 pick, ↑↓ walk, Space or Enter take the one walked to (`M.keys`, from the composer).
-- Placed by screens/chat/composer.luau above the composer (target/polish/WUENSCHE.md); shows nothing where the device doesn't say limits.

local ds = require("@ds")
local control = require("@ds/control")
local locale = require("@ds/locale")
local material = require("@ds/material")
local limits = require("@account/limits")
local agents = require("@account/agents")
local shared = require("@app/screens/chat/shared")
local route = require("@app/screens/shell/route")

local M = {}

export type Props = {
	-- The chat shown, nil while none.
	chat: () -> string?,
	-- Its device, nil for this one.
	device: (() -> string?)?,
	-- The agent the composer is on now: another than the limit's means the person moved on, and the card steps aside.
	harness: (() -> string?)?,
	-- Opens the composer's model picker.
	on_switch_model: (() -> ())?,
}

-- A way on, as words: plain data, kept in state; `take` does it.
export type Way = { id: "switch" | "now" | "wait" | "cancel" | "model", label: string, detail: string? }

-- The option the arrow keys are on, by its place (0: none), and an answer under way or refused, by chat.
local at = ui.state("chat_limit_card_at", 0)
local busy = ui.state("chat_limit_card_busy", "")
local refused = ui.state("chat_limit_card_refused", "")
-- The clock the words are read on, in seconds; a test sets it.
M.clock = ui.state("chat_limit_card_clock", os.time())

-- The card shown now, for the composer's keys.
local current: Props? = nil

local function seconds(ms: number?): number?
	return if type(ms) == "number" and ms > 0 then ms / 1000 else nil
end

local function account_of(l: limits.ChatLimit): string
	local name = l.account_label
	return if type(name) == "string" and name ~= "" then name else ui.t("chat.limit.this_account"):get()
end

-- What's left until `at`: "12 min", "1 h 12 min", "3 h".
function M.left_words(at: number, now: number): string
	local left = math.max(0, at - now)
	local minutes = math.max(1, math.floor(left / 60 + 0.5))
	if minutes < 60 then
		return ui.t("chat.limit.left_minutes", { n = minutes }):get()
	end
	local h, m = math.floor(minutes / 60), minutes % 60
	return if m == 0 then ui.t("chat.limit.left_hours", { h = h }):get() else ui.t("chat.limit.left_hours_minutes", { h = h, m = m }):get()
end

-- The reset as a time to read: the clock within the day ahead, else the weekday too.
function M.when_words(at: number, now: number): string
	return if at - now < 22 * 3600 then locale.clock(at) else `{locale.weekday(at)} {locale.clock(at)}`
end

-- Under the heading: when the account resets, or when the chat goes on.
function M.reset_words(l: limits.ChatLimit, now: number): string
	if l.state == "waiting" then
		local until_at = seconds(l.wait_until) or seconds(l.resets_at)
		if until_at then
			return ui.t("chat.limit.goes_on_at", { when = M.when_words(until_at, now), left = M.left_words(until_at, now) }):get()
		end
		return ui.t("chat.limit.goes_on_after"):get()
	end
	local resets = seconds(l.resets_at)
	if resets then
		return ui.t("chat.limit.resets_at", { when = M.when_words(resets, now), left = M.left_words(resets, now) }):get()
	end
	return ui.t("chat.limit.resets_unknown"):get()
end

-- The line a chat leaves when it went on with the next account by itself.
function M.switched_words(l: limits.ChatLimit): string
	local next = if l.next and l.next.label and l.next.label ~= "" then l.next.label else ui.t("chat.limit.next_account"):get()
	return ui.t("chat.limit.switched", { next = next, account = account_of(l) }):get()
end

-- The limit the card stands for: asking or waiting, on the agent the composer is on.
function M.limit(p: Props): limits.ChatLimit?
	local l = limits.of(p.chat())
	if not l or (l.state ~= "asking" and l.state ~= "waiting") then
		return nil
	end
	local h = if p.harness then p.harness() else nil
	if h and h ~= "" and l.harness and l.harness ~= "" and h ~= l.harness then
		return nil
	end
	return l
end

local function resolve(p: Props, l: limits.ChatLimit, action: "switch" | "wait" | "cancel", account: string?)
	if busy:peek() == l.chat then
		return
	end
	busy:set(l.chat)
	refused:set("")
	local answer = limits.resolve(l.chat, action, account, if p.device then p.device() else nil)
	local function failed()
		busy:set("")
		refused:set(`{l.chat}|{action}`)
	end
	if not answer then
		failed()
		return
	end
	answer:after(function()
		busy:set("")
		at:set(0)
	end, failed)
end

-- The ways on, in their order (their keys are their places).
function M.ways(p: Props, l: limits.ChatLimit, now: number): { Way }
	local out: { Way } = {}
	local next = l.next
	local resets = seconds(l.resets_at)
	if l.state == "waiting" then
		if next then
			table.insert(out, {
				id = "now",
				label = ui.t("chat.limit.use_now", { account = next.label or next.account }):get(),
				detail = ui.t(if l.unsent then "chat.limit.use_detail_unsent" else "chat.limit.use_detail"):get(),
			})
		end
		table.insert(out, {
			id = "cancel",
			label = ui.t("chat.limit.cancel"):get(),
			detail = ui.t("chat.limit.cancel_detail"):get(),
		})
		return out
	end
	if next then
		table.insert(out, {
			id = "switch",
			label = ui.t("chat.limit.use", { account = next.label or next.account }):get(),
			detail = ui.t(if l.unsent then "chat.limit.use_detail_unsent" else "chat.limit.use_detail"):get(),
		})
	end
	table.insert(out, {
		id = "wait",
		label = if resets then ui.t("chat.limit.wait_until", { when = M.when_words(resets, now) }):get() else ui.t("chat.limit.wait"):get(),
		detail = ui.t("chat.limit.wait_detail"):get(),
	})
	if p.on_switch_model then
		table.insert(out, {
			id = "model",
			label = ui.t("chat.limit.switch_model"):get(),
			detail = ui.t("chat.limit.switch_model_detail"):get(),
		})
	end
	return out
end

-- Does the way.
function M.take(p: Props, l: limits.ChatLimit, id: string)
	if id == "switch" or id == "now" then
		if l.next then
			resolve(p, l, "switch", l.next.account)
		end
	elseif id == "wait" or id == "cancel" then
		resolve(p, l, id :: any, nil)
	elseif id == "model" and p.on_switch_model then
		p.on_switch_model()
	end
end

-- The composer's keys while the card stands and nothing is typed: a number takes its way, ↑↓ walk them, Space or Enter take the one walked to.
function M.keys(e: any, typed: boolean?): boolean
	local p = current
	if not p or typed or e.cmd or e.ctrl or e.alt or e.shift then
		return false
	end
	local l = M.limit(p)
	if not l or busy:peek() == l.chat then
		return false
	end
	local ways = M.ways(p, l, M.clock:peek())
	local n = #ways
	local d = string.match(e.key or "", "^(%d)$")
	if d then
		local w = ways[tonumber(d) :: number]
		if w then
			M.take(p, l, w.id)
			return true
		end
		return false
	elseif (e.key == "ArrowDown" or e.key == "ArrowUp") and n > 0 then
		local i = at:peek()
		if e.key == "ArrowDown" then
			i = if i >= n then 1 else i + 1
		else
			i = if i <= 1 then n else i - 1
		end
		at:set(i)
		return true
	elseif (e.key == " " or e.key == "Enter") and at:peek() > 0 then
		local w = ways[at:peek()]
		if w then
			M.take(p, l, w.id)
			return true
		end
	end
	return false
end

local function key(n: number): Node
	return ui.div {
		w = "$wavex.composer.option.key",
		h = "$wavex.composer.option.key",
		shrink = 0,
		items = "center",
		justify = "center",
		rounded = "$wavex.composer.option.key_radius",
		bg = "$wavex.secondary.bg",
		aria_hidden = true,
		ui.text { tostring(n), text_size = "$font.size.xs", weight = "$font.weight.medium", tabular = true, color = "$text.secondary" },
	}
end

local function way_row(w: Way, i: number, held: () -> boolean, take: (id: string) -> ()): Node
	local function here(): boolean
		return at:get() == i
	end
	return ui.row {
		id = `chat-limit-{w.id}`,
		w_full = true,
		px = "$space.2",
		py = "$wavex.space.tight",
		gap = "$space.2",
		items = if w.detail then "start" else "center",
		rounded = "$wavex.composer.option.radius",
		role = "button",
		label = w.label,
		focusable = true,
		cursor = function(): string
			return if held() then "default" else "pointer"
		end,
		opacity = function(): number
			return if held() then 0.55 else 1
		end,
		bg = function(): string
			return if here() then "$hover" else "#00000000"
		end,
		border = 1,
		border_over = true,
		border_color = "$border",
		hover = { bg = "$hover" },
		active = { bg = "$pressed" },
		focus = control.ring,
		on_click = function()
			if not held() then
				take(w.id)
			end
		end,
		on_key = function(e: any): boolean
			if (e.key == " " or e.key == "Enter") and not held() then
				take(w.id)
				return true
			end
			return false
		end,
		if i <= 9 then key(i) else ui.div { w = "$wavex.composer.option.key", shrink = 0 },
		ui.column {
			grow = 1,
			min_w = 0,
			ui.text { w.label, wrap = true, literal = true, text_size = "$font.size.md", line_height = "$font.line.md", color = "$text.primary" },
			if w.detail
				then ui.text { w.detail, wrap = true, literal = true, text_size = "$font.size.sm", line_height = "$font.line.sm", color = "$text.secondary" }
				else nil,
		},
	}
end

-- Whether the limit's agent has more than one account on the chat's device: then their order is worth a look.
function M.several_accounts(p: Props, l: limits.ChatLimit): boolean
	local harness = l.harness
	if type(harness) ~= "string" or harness == "" then
		return false
	end
	local key = shared.account_key(if p.device then p.device() else nil)
	local on = agents.on_device:get()[key]
	local list = if on then on[harness] else nil
	return type(list) == "table" and #list > 1
end

-- Settings → Providers, on the chat's device, where its agent's accounts stand in order.
local function open_order(p: Props)
	local key = shared.account_key(if p.device then p.device() else nil)
	agents.target(if key == "" then nil else key)
	route.settings("providers")
end

function M.Card(p: Props): Node
	current = p
	ui.on_cleanup(function()
		if current == p then
			current = nil
		end
	end)
	-- The chat's limit is watched while the card is there, and again for another chat.
	local release: (() -> ())? = nil
	ui.effect(function()
		local chat = p.chat()
		local device = if p.device then p.device() else nil
		if release then
			release()
			release = nil
		end
		if chat and chat ~= "" then
			release = limits.watch(chat, device)
		end
	end)
	ui.on_cleanup(function()
		if release then
			release()
			release = nil
		end
	end)
	local tick = ui.every(30000, function()
		M.clock:set(os.time())
	end)
	ui.on_cleanup(function()
		if type(tick) == "function" then
			tick()
		end
	end)
	local shown = ui.computed(function(): limits.ChatLimit?
		return M.limit(p)
	end)
	-- Another limit, or another state of it: the arrow keys start from the top.
	ui.effect(function()
		local l = shown:get()
		local _ = if l then `{l.chat}|{l.state}` else ""
		at:set(0)
	end)
	return ui.presence(function(): string
		local l = shown:get()
		if not l then
			return ""
		end
		local n = l.next
		return `{l.chat}|{l.state}|{l.account or ""}|{l.account_label or ""}|{l.resets_at or 0}|{l.wait_until or 0}|{if l.unsent then 1 else 0}|{if n then `{n.account}:{n.label or ""}` else ""}`
	end, function(k: string): Node
		local l = shown:peek()
		if k == "" or not l then
			return ui.div {}
		end
		local limit = l :: limits.ChatLimit
		local function held(): boolean
			return busy:get() == limit.chat
		end
		local ways = ui.computed(function(): { Way }
			return M.ways(p, limit, M.clock:get())
		end)
		local title = ui.t(if limit.state == "waiting" then "chat.limit.waiting_title" else "chat.limit.title", { account = account_of(limit) }):get()
		-- The gap to the composer lies outside the card: a margin inside it would take from its own bottom.
		return ui.column { w_full = true, pb = "$space.2", ui.column {
			id = "chat-limit-card",
			w_full = true,
			px = "$space.4",
			pt = "$space.3",
			pb = "$space.4",
			gap = "$space.2",
			rounded = "$wavex.composer.radius",
			border = 1,
			border_color = "$wavex.composer.edge",
			-- The composer's own surface, as it stands under it.
			bg = material.composer.bg,
			backdrop_blur = material.composer.blur,
			shadow = material.composer.shadow,
			role = "group",
			label = title,
			ui.column {
				w_full = true,
				gap = "$wavex.space.hair",
				ui.text {
					title,
					wrap = true,
					literal = true,
					text_size = "$font.size.md",
					line_height = "$font.line.md",
					weight = "$font.weight.medium",
					color = "$text.primary",
				},
				ui.text {
					function(): string
						return M.reset_words(limit, M.clock:get())
					end,
					id = "chat-limit-when",
					wrap = true,
					literal = true,
					text_size = "$font.size.sm",
					line_height = "$font.line.sm",
					color = "$text.secondary",
				},
			},
			ui.column {
				w_full = true,
				gap = "$space.1",
				ui.each(ways, function(w: Way, i: number): Node
					return way_row(w, i, held, function(id: string)
						M.take(p, limit, id)
					end)
				end, {
					key = function(w: Way): string
						return `{w.id}|{w.label}`
					end,
				}),
			},
			ui.show(function(): boolean
				return M.several_accounts(p, limit)
			end, function(): Node
				return ui.row {
					w_full = true,
					ds.Button {
						ui.t("chat.limit.order"),
						id = "chat-limit-order",
						size = "sm",
						tone = "ghost",
						flush = "start",
						on_click = function()
							open_order(p)
						end,
					},
				}
			end),
			-- An answer the device refused, and what to do.
			ui.show(function(): boolean
				return string.sub(refused:get(), 1, #limit.chat + 1) == `{limit.chat}|`
			end, function(): Node
				return ds.Text { ui.t("chat.limit.refused"), id = "chat-limit-refused", style = "caption", tone = "danger", wrap = true }
			end),
		} }
	end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 160 }, exit = { opacity = 0, duration = 120 } })
end

-- The transcript's line for a chat that went on with the next account by itself: quiet, on the text's edge.
local function line(id: string, words: string): Node
	return ui.row {
		id = id,
		w_full = true,
		gap = "$space.2",
		items = "center",
		color = "$text.tertiary",
		ds.Icon { name = "refresh", size = 14 },
		ui.text {
			words,
			wrap = true,
			literal = true,
			grow = 1,
			min_w = 0,
			text_size = "$font.size.sm",
			line_height = "$font.line.sm",
			color = "$text.tertiary",
		},
	}
end


function M.Line(l: limits.ChatLimit): Node
	return line(`chat-limit-switched-{l.chat}`, M.switched_words(l))
end

-- The transcript's line where the engine noted the switch (a `switch` part whose id starts "limit:"): from one account to the next, by name.
function M.Seam(id: string, from: string?, to: string?): Node
	local next = if to and to ~= "" then to else ui.t("chat.limit.next_account"):get()
	local account = if from and from ~= "" then from else ui.t("chat.limit.this_account"):get()
	return line(`chat-limit-seam-{id}`, ui.t("chat.limit.switched", { next = next, account = account }):get())
end

return M
