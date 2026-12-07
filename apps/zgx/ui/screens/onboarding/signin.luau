local ds = require("@ds")
local Onboarding = ds.Onboarding

local M = {}

local function scene(slug: string, back: string, ...: string): { ds.CardLayer }
	local layers: { ds.CardLayer } = { { src = `assets/cards/{slug}/{back}.webp`, depth = 0 } }
	for i, name in { ... } do
		table.insert(layers, { src = `assets/cards/{slug}/{name}.webp`, depth = i })
	end
	return layers
end

M.MEMBER = {
	number = 182,
	name = "Ada",
	since = "Mar 3, 2024",
	layers = scene("aurora", "sky", "far", "near"),
	holo = "secret",
	badges = { { label = "Cloud Tester", style = "outline" } },
} :: ds.CardMember

local CARD_Z = 0.6
local CARD_TILT = 3

local TITLE = ui.t("onboarding.signin.title")
local POINTS: { { icon: string, text: Message } } = {
	{ icon = "smartphone", text = ui.t("onboarding.signin.lines.phone") },
	{ icon = "laptop", text = ui.t("onboarding.signin.lines.machines") },
	{ icon = "cloud", text = ui.t("onboarding.signin.lines.cloud") },
}

export type Props = {
	status: State<string>?,
	on_create: (() -> ())?,
	on_existing: (() -> ())?,
	on_cancel: (() -> ())?,
	on_skip: (() -> ())?,
	says: (() -> string?)?,
}

local function point(icon: string, text: Message): Node
	return ui.row {
		w_full = true,
		gap = "$space.3",
		items = "center",
		ui.row {
			w = 28,
			h = 28,
			shrink = 0,
			items = "center",
			justify = "center",
			rounded = "$radius.lg",
			bg = "$wavex.secondary.bg",
			color = "$text.secondary",
			aria_hidden = true,
			ds.Icon { name = icon :: any, size = 16 },
		},
		ui.text {
			text,
			grow = 1,
			min_w = 0,
			wrap = true,
			text_size = "$font.size.md",
			line_height = "$font.line.md",
			color = "$text.secondary",
		},
	}
end

function M.screen(props: Props?): Node
	local p: Props = props or {}
	local status = p.status or ui.state("signin_status", "ready")
	local function said(): string
		local s = status:get()
		if s == "waiting" then
			return ui.t("onboarding.signin.waiting"):get()
		elseif s == "failed" then
			return (if p.says then p.says() else nil) or ui.t("onboarding.signin.failed"):get()
		end
		return ""
	end
	local points: { [any]: any } = { w_full = true, gap = "$space.3" }
	for _, pt in POINTS do
		table.insert(points, point(pt.icon, pt.text))
	end
	return Onboarding.Step {
		center = true,
		lead = Onboarding.Quiet {
			label = function()
				return if status:get() == "waiting" then ui.t("common.cancel"):get() else ui.t("onboarding.signin.have_account"):get()
			end,
			on_click = function()
				local go = if status:peek() == "waiting" then p.on_cancel else p.on_existing
				if go then
					go()
				end
			end,
		},
		aside = Onboarding.Quiet { label = ui.t("onboarding.skip_for_now") :: any, on_click = p.on_skip },
		continue = {
			label = function()
				local s = status:get()
				return if s == "waiting"
					then ui.t("onboarding.signin.waiting_browser"):get()
					elseif s == "failed" then ui.t("onboarding.try_again"):get()
					else ui.t("onboarding.signin.create"):get()
			end,
			disabled = function()
				return status:get() == "waiting"
			end,
			on_click = p.on_create,
		},
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.5",
			ui.column {
				id = "copy",
				grow = 1,
				min_w = 0,
				gap = "$space.5",
				ds.Text { TITLE, style = "serif_lg", heading = 1, wrap = true },
				ui.column(points),
				ui.text {
					said,
					w_full = true,
					min_h = ui.theme.get("font.line.md") :: number?,
					wrap = true,
					text_size = "$font.size.md",
					line_height = "$font.line.md",
					color = function()
						return if status:get() == "failed" then "$wavex.tone.danger.ink" else "$text.secondary"
					end,
				},
			},
			ui.div {
				id = "card",
				shrink = 0,
				rotate = CARD_TILT,
				ui.div { zoom = CARD_Z, shrink = 0, ds.MemberCard(table.clone(M.MEMBER) :: any) },
			},
		},
	}
end

return M
