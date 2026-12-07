local M = {}

export type Palette = {
	id: string,
	name: string,
	kind: string,
	background: string,
	raised: string,
	text: string,
	muted: string,
	faint: string,
	accent: string,
	danger: string,
	warning: string,
	success: string,
	syntax: { string },
	entry: string?,
	shell: string?,
	card: string?,
	terminal: string?,
	ansi: { string }?,
}

export type Family = { name: string?, dark: Palette?, light: Palette? }
export type Slots = { dark: Palette?, light: Palette? }

export type Fix = { role: string, from: string, to: string, min: number }

local OWN = { ["wavex-dark"] = true, ["wavex-light"] = true }

local library: State<any>? = nil
function M.library(): State<any>
	if library == nil then
		library = ui.shared("themes.library", { state = "loading", list = {}, entries = {} } :: any)
	end
	return library :: State<any>
end

function M.find(id: string?): Palette?
	if type(id) ~= "string" then
		return nil
	end
	for _, p in (M.library():get().list or {}) :: { Palette } do
		if p.id == id then
			return p
		end
	end
	return nil
end

local WHITE, BLACK = "#ffffff", "#000000"

local function parse(c: string): (number, number, number, number)
	local h = string.gsub(c, "^#", "")
	if #h == 3 or #h == 4 then
		h = string.gsub(h, "%x", "%0%0")
	end
	local function at(i: number): number?
		return tonumber(string.sub(h, i, i + 1), 16)
	end
	return at(1) or 0, at(3) or 0, at(5) or 0, if #h >= 8 then at(7) or 255 else 255
end

local function hex(r: number, g: number, b: number, a: number?): string
	local function byte(x: number): string
		return string.format("%02x", math.clamp(math.floor(x + 0.5), 0, 255))
	end
	local alpha = if a and a < 255 then byte(a) else ""
	return `#{byte(r)}{byte(g)}{byte(b)}{alpha}`
end

function M.mix(a: string, b: string, t: number): string
	local t_ = math.clamp(t, 0, 1)
	local ar, ag, ab, aa = parse(a)
	local br, bg, bb, ba = parse(b)
	return hex(ar + (br - ar) * t_, ag + (bg - ag) * t_, ab + (bb - ab) * t_, aa + (ba - aa) * t_)
end

function M.alpha(c: string, a: number): string
	local r, g, b = parse(c)
	return hex(r, g, b, math.clamp(a, 0, 1) * 255)
end

local function luminance(c: string): number
	local r, g, b = parse(c)
	local function linear(ch: number): number
		local v = ch / 255
		return if v <= 0.04045 then v / 12.92 else ((v + 0.055) / 1.055) ^ 2.4
	end
	return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
end

function M.contrast(ink: string, under: string): number
	local r, g, b, a = parse(ink)
	if a < 255 then
		local ur, ug, ub = parse(under)
		local t = a / 255
		ink = hex(r * t + ur * (1 - t), g * t + ug * (1 - t), b * t + ub * (1 - t))
	end
	local x, y = luminance(ink), luminance(under)
	return (math.max(x, y) + 0.05) / (math.min(x, y) + 0.05)
end

local function least(ink: string, unders: { string }): number
	local worst = math.huge
	for _, u in unders do
		worst = math.min(worst, M.contrast(ink, u))
	end
	return worst
end

function M.ensure(c: string, unders: { string }, min: number): string
	if least(c, unders) >= min then
		return c
	end
	local target = if M.contrast(BLACK, unders[1]) >= M.contrast(WHITE, unders[1]) then BLACK else WHITE
	for step = 1, 20 do
		local candidate = M.mix(c, target, step / 20)
		if least(candidate, unders) >= min then
			return candidate
		end
	end
	return target
end

function M.on(c: string): string
	return if M.contrast(WHITE, c) >= M.contrast(BLACK, c) then WHITE else BLACK
end

local SYNTAX = {
	{ "comment", "url" },
	{ "keyword", "heading", "hunk", "macro", "operator" },
	{ "string" },
	{ "number", "constant", "strong" },
	{ "type" },
	{ "function", "link", "label" },
	{ "property" },
	{ "variable", "emphasis" },
	{ "punctuation" },
	{ "tag" },
	{ "attribute", "escape", "regex" },
	{},
}
local QUIET = { [1] = true, [9] = true }

local STATUS = {
	connecting = "info",
	waiting = "faint",
	input = "accent",
	approval = "warning",
	plan = "accent",
	done = "success",
	failed = "danger",
	limited = "warning",
}

local SERIES = { teal = 7, amber = 4, rose = 2, violet = 6, lime = 3, sky = 5 }

local function terminal(out: { [string]: any }, p: Palette, dark: boolean, surfaces: { string }, card: string, text: string, accent: string, ensure: (string, string, { string }, number) -> string)
	out["terminal.background"] = card
	out["terminal.foreground"] = text
	out["terminal.cursor"] = accent
	out["terminal.cursor_text"] = M.on(accent)
	out["terminal.selection_background"] = M.mix(card, accent, if dark then 0.35 else 0.24)
	out["terminal.selection_foreground"] = text
	for i, c in p.ansi or {} do
		local n = i - 1
		local dim = if dark then n == 0 or n == 8 else n == 7 or n == 15
		out[`terminal.ansi.{n}`] = ensure(`terminal.ansi.{n}`, c, surfaces, if dim then 3 else 4.5)
	end
end

function M.tokens(p: Palette): ({ [string]: any }?, { Fix })
	local fixes: { Fix } = {}
	local dark = p.kind ~= "light" and p.kind ~= "high-contrast-light"
	local function pick(on_dark: any, on_light: any): any
		return if dark then on_dark else on_light
	end
	local function ensure(role: string, c: string, unders: { string }, min: number): string
		local out = M.ensure(c, unders, min)
		if out ~= c then
			table.insert(fixes, { role = role, from = c, to = out, min = min })
		end
		return out
	end
	local a = M.alpha
	if OWN[p.id] then
		local card = p.card or p.background
		local menu = M.mix(card, p.raised, pick(0.34, 0.02))
		local own: { [string]: any } = {}
		terminal(own, p, dark, { p.background, p.shell or p.background, card, menu }, card, p.text, p.accent, ensure)
		return own, fixes
	end

	local bg = p.background
	local shell = p.shell or bg
	local card = p.card or bg
	local raised = p.raised
	local menu = M.mix(card, raised, pick(0.34, 0.02))
	local surfaces = { bg, shell, card, menu }
	local code = { bg, card }

	local text = ensure("text.primary", p.text, surfaces, 4.5)
	local muted = ensure("text.secondary", p.muted, surfaces, 4.5)
	local faint = ensure("text.tertiary", p.faint, surfaces, 3)
	local ansi = p.ansi or {}
	local fill = {
		accent = ensure("accent", p.accent, { bg }, 3),
		danger = ensure("danger", p.danger, { bg }, 3),
		warning = ensure("warning", p.warning, { bg }, 3),
		success = ensure("success", p.success, { bg }, 3),
		info = ensure("info", ansi[if dark then 13 else 5] or p.accent, { bg }, 3),
	}
	local ink: { [string]: string } = { faint = faint }
	for tone, c in fill do
		ink[tone] = ensure(`{tone} ink`, c, surfaces, 4.5)
	end

	local tint = a(bg, pick(0.8, 0.72))
	local out: { [string]: any } = {
		["wavex.window"] = bg,
		background = tint,
		["glass.tint"] = tint,
		["popover.bg"] = pick(M.mix(raised, card, 0.25), card),
		["surface.sunken"] = pick(a(M.mix(shell, BLACK, 0.45), 0.76), a(text, 0.05)),
		["surface.base"] = pick(a(text, 0.03), a(card, 0.4)),
		["surface.raised"] = pick(a(text, 0.06), a(card, 0.78)),
		["surface.overlay"] = pick(a(menu, 0.88), a(card, 0.9)),
		["text.primary"] = text,
		["text.secondary"] = muted,
		["text.tertiary"] = faint,
		["text.disabled"] = a(text, 0.28),
		border = a(text, pick(0.07, 0.14)),
		["border.subtle"] = a(text, pick(0.04, 0.09)),
		["border.strong"] = a(text, 0.18),
		hover = a(text, 0.05),
		pressed = a(text, pick(0.09, 0.08)),
		["selection.item"] = a(text, pick(0.1, 0.07)),
		["wavex.edge"] = a(text, pick(0.05, 0.18)),
		["wavex.well.edge"] = a(text, pick(0.09, 0.07)),
		accent = fill.accent,
		["accent.hover"] = M.mix(fill.accent, pick(WHITE, BLACK), pick(0.12, 0.1)),
		["accent.text"] = M.on(fill.accent),
		["wavex.accent.active"] = M.mix(fill.accent, BLACK, 0.15),
		["wavex.accents.default"] = fill.accent,
		selection = pick("alpha({accent}, 0.35)", "alpha({accent}, 0.24)"),
		["focus.ring"] = "alpha({accent}, 0.6)",
		danger = fill.danger,
		warning = fill.warning,
		success = fill.success,
		info = fill.info,
		["wavex.selected.bg"] = pick(a(text, 0.11), a(card, 0.92)),
		["wavex.selected.ring"] = a(text, pick(0.08, 0.2)),
		["wavex.selected.flat.bg"] = a(text, pick(0.14, 0.07)),
		["wavex.segmented.thumb"] = pick(a(text, 0.14), a(card, 0.55)),
		["wavex.menu.tint"] = a(shell, pick(0.65, 0.45)),
		["wavex.menu.solid"] = menu,
		["wavex.menu.selected"] = a(text, pick(0.09, 0.06)),
		["wavex.composer.tint"] = pick(a(shell, 0.35), a(card, 0.55)),
		["wavex.composer.solid"] = pick(M.mix(card, raised, 0.18), card),
		["wavex.composer.edge"] = a(text, pick(0.09, 0.12)),
		["wavex.island.tint"] = a(menu, pick(0.75, 0.45)),
		["wavex.panel.tint"] = a(bg, 0.4),
		["wavex.field.glass"] = pick(a(text, 0.06), a(card, 0.35)),
		["wavex.field.glass_hover"] = pick(a(text, 0.1), a(card, 0.8)),
		["wavex.sidebar.tint"] = a(text, 0.05),
		["wavex.tab.selected"] = a(text, 0.1),
		["wavex.tab.hover"] = a(text, 0.06),
		["wavex.settings.tint"] = a(text, 0.045),
		["wavex.settings.note"] = a(text, 0.035),
		["wavex.settings.comment"] = a(text, 0.05),
		["wavex.bar.ink"] = muted,
		["wavex.bar.hover"] = a(text, pick(0.11, 0.06)),
		["wavex.bar.pressed"] = a(text, pick(0.16, 0.1)),
		["caption.pressed"] = a(text, pick(0.08, 0.04)),
		["wavex.primary.bg"] = text,
		["wavex.primary.hover"] = M.mix(text, pick(WHITE, BLACK), 0.15),
		["wavex.primary.active"] = M.mix(text, pick(BLACK, WHITE), 0.12),
		["wavex.primary.text"] = bg,
		["wavex.secondary.bg"] = a(text, pick(0.08, 0.05)),
		["wavex.secondary.hover"] = a(text, pick(0.12, 0.08)),
		["wavex.secondary.active"] = a(text, pick(0.16, 0.11)),
		["wavex.destructive.bg"] = fill.danger,
		["wavex.destructive.hover"] = M.mix(fill.danger, pick(WHITE, BLACK), 0.1),
		["wavex.destructive.active"] = M.mix(fill.danger, BLACK, 0.15),
		["wavex.destructive.text"] = M.on(fill.danger),
		["wavex.switch.track"] = a(text, pick(0.14, 0.09)),
		["wavex.field.edge"] = a(text, pick(0.08, 0.12)),
		["wavex.field.edge_hover"] = a(text, pick(0.15, 0.22)),
		["wavex.check.edge"] = a(text, 0.22),
		["wavex.lightbox.scrim"] = pick(a(M.mix(shell, BLACK, 0.4), 0.88), a(bg, 0.92)),
		["wavex.diff.added"] = ink.success,
		["wavex.diff.removed"] = ink.danger,
		["wavex.git.modified"] = ink.warning,
		["wavex.git.added"] = ink.success,
		["wavex.git.untracked"] = ink.success,
		["wavex.git.renamed"] = ink.accent,
		["wavex.git.deleted"] = ink.danger,
		["wavex.git.conflict"] = ink.danger,
		["wavex.pr.open"] = ink.success,
		["wavex.pr.merged"] = ink.accent,
		["wavex.pr.closed"] = ink.danger,
		["wavex.pr.draft"] = faint,
		["wavex.review.approved"] = ink.success,
		["wavex.review.changes"] = ink.danger,
		["wavex.review.pending"] = ink.warning,
		["wavex.checks.passing"] = ink.success,
		["wavex.checks.failing"] = ink.danger,
		["wavex.checks.running"] = ink.warning,
		["wavex.syntax.text"] = text,
		["wavex.syntax.quote"] = muted,
		["wavex.syntax.meta"] = muted,
		["wavex.syntax.inserted"] = ink.success,
		["wavex.syntax.deleted"] = ink.danger,
	}
	if not dark then
		out["wavex.field.bg"] = a(card, 0.6)
		out["wavex.field.hover"] = a(card, 0.8)
		out["wavex.check.bg"] = a(card, 0.8)
	end
	for tone, c in fill do
		out[`wavex.tone.{tone}.ink`] = ink[tone]
		out[`wavex.tone.{tone}.wash`] = a(c, pick(0.14, 0.1))
		out[`wavex.tone.{tone}.edge`] = a(c, pick(0.3, 0.26))
	end
	for state, tone in STATUS do
		out[`wavex.status.{state}`] = ink[tone]
		out[`wavex.status.dot.{state}`] = ink[tone]
	end
	for i, names in SYNTAX do
		local color = p.syntax[i]
		if color and #names > 0 then
			local min = if QUIET[i] then 3 else 4.5
			local legible = ensure(`wavex.syntax.{names[1]}`, color, code, min)
			for _, name in names do
				out[`wavex.syntax.{name}`] = legible
			end
		end
	end
	for name, i in SERIES do
		local color = ansi[if dark then i + 8 else i]
		if color then
			out[`wavex.visual.series.{name}`] = ensure(`wavex.visual.series.{name}`, color, { bg }, 3)
		end
	end
	terminal(out, p, dark, surfaces, card, text, fill.accent, ensure)
	return out, fixes
end

M.scheme = { dark = "theme-dark", light = "theme-light" }

function M.slots(own: Family?): Slots
	local chosen = M.library():get().chosen or {}
	local out: { [string]: Palette? } = {}
	for _, kind in { "light", "dark" } do
		local p = M.find(chosen[kind])
		if p and p.kind ~= kind then
			p = nil
		end
		if not p and type(own) == "table" and type((own :: any)[kind]) == "table" then
			p = (own :: any)[kind]
		end
		out[kind] = p
	end
	return out :: any
end

local function signature(p: Palette?): string
	if not p then
		return ""
	end
	local parts = {}
	for k, v in p :: any do
		table.insert(parts, `{k}={if type(v) == "table" then table.concat(v, ",") else tostring(v)}`)
	end
	table.sort(parts)
	return table.concat(parts, ";")
end

local worn: { [string]: string } = {}

function M.wear(slots: Slots?): { dark: string, light: string }
	for _, kind: any in { "dark", "light" } do
		local p = if slots then (slots :: any)[kind] :: Palette? else nil
		if slots and p == nil then
			p = M.find(`wavex-{kind}`)
		end
		local said = signature(p)
		if worn[kind] ~= said then
			worn[kind] = said
			local tokens = nil
			if p then
				local own = table.clone(p)
				own.kind = kind
				tokens = M.tokens(own)
			end
			ui.theme.register {
				name = (M.scheme :: any)[kind],
				type = kind,
				extends = `wavex-{kind}`,
				tokens = tokens,
			}
		end
	end
	return { dark = M.scheme.dark, light = M.scheme.light }
end

return M
