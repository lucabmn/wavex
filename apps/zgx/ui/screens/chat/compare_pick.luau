--!strict
-- "Try on several models" for a new chat (account/compare): from the model picker's foot (`M.Row`), a dialog ticks 2 to 4 models (`M.Dialog`); the composer then sends as always, and `M.send` starts a comparison in place of one chat, each model in its own copy of the project.
-- `M.Chip` stands over the composer while more than one model is ticked and names them. A project whose device doesn't compare shows nothing of this.

local ds = require("@ds")
local compare = require("@account/compare")
local material = require("@ds/material")
local older = require("@ds/older_models")

local M = {}

export type Props = {
	models: () -> { ds.Model },
	harnesses: () -> { ds.Harness },
	-- The new chat's device: nil for this one.
	device: (() -> string?)?,
	-- The model the composer has: ticked first.
	current: (() -> string?)?,
}

-- What is ticked, for the new chat; and what the dialog has ticked before it's taken.
M.picked = ui.state("compare_picked", {} :: { compare.Pick })
local open = ui.state("compare_pick_open", false)
local ticking = ui.state("compare_pick_ticking", {} :: { string })
local starting = ui.state("compare_pick_starting", false)
M.failed = ui.state("compare_pick_failed", "")

-- "claude-code/opus" or "opus" with its harness: the model alone.
local function bare(value: string, harness: string): string
	local prefix = `{harness}/`
	return if string.sub(value, 1, #prefix) == prefix then string.sub(value, #prefix + 1) else value
end

local function find(models: { ds.Model }, value: string): ds.Model?
	for _, m in models do
		if m.value == value then
			return m
		end
	end
	return nil
end

function M.active(): boolean
	return #M.picked:get() >= compare.FEWEST
end

-- What the model button says while models are ticked ("3 models"); nil with one model.
function M.button_words(): string?
	local n = #M.picked:get()
	return if n >= compare.FEWEST then ui.t("chat.compare.pick.button", { n = n }):get() else nil
end

function M.can(p: Props): boolean
	return compare.can(if p.device then p.device() else nil)
end

-- The models ticked, by name.
function M.names(p: Props): { string }
	local out: { string } = {}
	local models = p.models()
	for _, pick in M.picked:get() do
		local named: string? = nil
		for _, m in models do
			if m.harness == pick.harness and bare(m.value, m.harness) == pick.model then
				named = m.label
			end
		end
		table.insert(out, named or pick.model)
	end
	return out
end


function M.clear()
	M.picked:set({})
	M.failed:set("")
end

function M.open(p: Props)
	local now: { string } = {}
	local models = p.models()
	for _, pick in M.picked:peek() do
		for _, m in models do
			if m.harness == pick.harness and bare(m.value, m.harness) == pick.model then
				table.insert(now, m.value)
			end
		end
	end
	if #now == 0 and p.current then
		local c = p.current()
		if c and find(models, c) then
			table.insert(now, c)
		end
	end
	ticking:set(now)
	open:set(true)
end

-- The row in the picker's foot.
function M.Row(p: Props): Node
	return ui.show(function(): boolean
		return M.can(p)
	end, function(): Node
		return ds.Button {
			ds.Icon { name = "split-columns", size = 14 },
			ui.text { ui.t("chat.compare.pick.row") },
			id = "compare-pick-row",
			size = "sm",
			tone = "ghost",
			flush = "start",
			gap = "$space.2",
			on_click = function()
				M.open(p)
			end,
		}
	end)
end

local function ticked(value: string): boolean
	for _, v in ticking:get() do
		if v == value then
			return true
		end
	end
	return false
end

local function tick(value: string, on: boolean)
	local now = table.clone(ticking:peek())
	for i = #now, 1, -1 do
		if now[i] == value then
			table.remove(now, i)
		end
	end
	if on and #now < compare.MOST then
		table.insert(now, value)
	end
	ticking:set(now)
end

function M.Dialog(p: Props): Node
	return ds.Dialog {
		open = open,
		size = "md",
		title = ui.t("chat.compare.pick.title"),
		body = ui.t("chat.compare.pick.body"),
		confirm = {
			label = function(): string
				local n = #ticking:get()
				return if n >= compare.FEWEST
					then ui.t("chat.compare.pick.use", { n = n }):get()
					else ui.t("chat.compare.pick.use_none"):get()
			end,
			disabled = function(): boolean
				return #ticking:get() < compare.FEWEST
			end,
			on_click = function()
				local out: { compare.Pick } = {}
				local models = p.models()
				for _, v in ticking:peek() do
					local m = find(models, v)
					if m then
						table.insert(out, { harness = m.harness, model = bare(m.value, m.harness) })
					end
				end
				M.picked:set(out)
				M.failed:set("")
			end,
		},
		ui.column {
			id = "compare-pick-dialog",
			w_full = true,
			gap = "$space.3",
			ds.Text {
				function(): string
					local n = #ticking:get()
					return if n >= compare.MOST
						then ui.t("chat.compare.pick.full", { n = compare.MOST }):get()
						else ui.t("chat.compare.pick.count", { n = n, most = compare.MOST }):get()
				end,
				id = "compare-pick-count",
				style = "caption",
				tone = "tertiary",
				literal = true,
			},
			-- Built again when the list fills: then what isn't ticked can't be.
			ui.presence(function(): string
				return if #ticking:get() >= compare.MOST then "full" else "open"
			end, function(k: string): Node
				local full = k == "full"
				local groups: { Node } = {}
				local models = p.models()
				for _, h in p.harnesses() do
					local rows: { Node } = {}
					for _, m in models do
						if m.harness == h.id and older.visible(m, ticked(m.value)) then
							table.insert(rows, ds.Checkbox {
								value = function(): boolean
									return ticked(m.value)
								end,
								on_change = function(on: boolean)
									tick(m.value, on)
								end,
								label = m.label,
								disabled = full and not ticked(m.value),
							})
						end
					end
					if #rows > 0 then
						table.insert(groups, ui.column {
							w_full = true,
							gap = "$space.2",
							ui.row {
								gap = "$space.2",
								items = "center",
								ds.Mark { name = h.mark, size = 14 },
								ui.text { h.label, literal = true, text_size = "$font.size.sm", weight = "$font.weight.medium", color = "$text.secondary" },
							},
							ui.column { w_full = true, gap = "$space.2", pl = "$space.5", table.unpack(rows) },
						})
					end
				end
				return ui.column { id = "compare-pick-models", w_full = true, gap = "$space.4", table.unpack(groups) }
			end, { w_full = true }),
		},
	}
end

-- Over the composer while several are ticked: which, and the way back to one.
function M.Chip(p: Props): Node
	return ui.show(function(): boolean
		return M.active() and M.can(p)
	end, function(): Node
		return ui.column {
			w_full = true,
			pb = "$space.2",
			ui.row {
				id = "compare-chip",
				w_full = true,
				px = "$space.4",
				py = "$space.2",
				gap = "$space.3",
				items = "center",
				rounded = "$wavex.composer.radius",
				border = 1,
				border_color = "$wavex.composer.edge",
				bg = material.composer.bg,
				backdrop_blur = material.composer.blur,
				shadow = material.composer.shadow,
				ds.Icon { name = "split-columns", size = 14 },
				ui.column {
					grow = 1,
					min_w = 0,
					gap = "$wavex.space.hair",
					ui.text {
						function(): string
							return ui.t("chat.compare.pick.on", { names = table.concat(M.names(p), ", ") }):get()
						end,
						id = "compare-chip-words",
						literal = true,
						truncate = true,
						-- That each works in its own copy the picking dialog said; here it's in the tooltip.
						tooltip = ui.t("chat.compare.pick.copies"):get(),
						text_size = "$font.size.md",
						line_height = "$font.line.md",
						color = "$text.primary",
					},
					-- A second line only when the comparison couldn't start.
					ui.show(function(): boolean
						return M.failed:get() ~= ""
					end, ui.text {
						ui.t("chat.compare.pick.couldnt_start"),
						id = "compare-chip-note",
						wrap = true,
						text_size = "$font.size.sm",
						line_height = "$font.line.sm",
						color = "$danger",
					}),
				},
				ds.Button {
					ui.t("chat.compare.pick.change"),
					size = "sm",
					tone = "ghost",
					shrink = 0,
					on_click = function()
						M.open(p)
					end,
				},
				ds.IconButton {
					icon = "close",
					label = ui.t("chat.compare.pick.one"),
					size = "sm",
					tone = "quiet",
					on_click = M.clear,
				},
			},
		}
	end)
end

-- Starts the comparison in place of one chat; `on_started(id)` opens it. Nil when nothing is ticked: the composer sends as always.
-- `access` is the composer's access choice ("supervised", "edits", "auto", "full"), as for a new chat.
function M.send(
	space: string,
	prompt: string,
	device: string?,
	attachments: { string }?,
	on_started: ((id: string) -> ())?,
	access: string?,
	-- A start that doesn't go: the composer gives the words back.
	on_failed: (() -> ())?
): any
	if not M.active() or starting:peek() then
		return nil
	end
	starting:set(true)
	M.failed:set("")
	local answer = compare.start(space, prompt, M.picked:peek(), device, attachments, access)
	local function failed(why: any)
		starting:set(false)
		local w = if type(why) == "table" then why.message else why
		M.failed:set(if type(w) == "string" and w ~= "" then w else "failed")
		if on_failed then
			on_failed()
		end
	end
	if not answer then
		failed("unsupported")
		return false
	end
	answer:after(function(r: any)
		starting:set(false)
		M.picked:set({})
		compare.refresh()
		if on_started and type(r) == "table" and type(r.id) == "string" then
			on_started(r.id)
		end
	end, failed)
	return true
end

return M
