-- Activity and usage: one readable column. The providers' plan limits first (every window of every account, and when each resets), then the range in numbers, the day's activity map, the tokens over time, where they went, and the busiest chats. The head chooses the device, the range (today, 7 days, 30 days) and asks again.

local ds = require("@ds")
local locale = require("@ds/locale")
local model = require("@app/screens/usage/model")
local parts = require("@app/screens/usage/parts")
local limits = require("@app/screens/usage/limits")
local hubs = require("@app/screens/usage/hubs")
local numbers = require("@app/screens/usage/numbers")
local map = require("@app/screens/usage/map")
local spend = require("@app/screens/usage/spend")

local M = {}

M.model = model

local COLUMN = 960

local function range_options(): { any }
	return {
		{ value = "day", label = ui.t("usage.range.day"), id = "usage-range-day" },
		{ value = "week", label = ui.t("usage.range.week"), id = "usage-range-week" },
		{ value = "month", label = ui.t("usage.range.month"), id = "usage-range-month" },
	}
end

local function updated_words(): string
	local report = model.report:get()
	if report and report.importing then return ui.t("usage.head.importing"):get() end
	local at = model.fetched:get()
	local s = model.status:get()
	if s == "loading" and not at then
		return ui.t("usage.head.reading"):get()
	elseif not at then
		return ui.t("usage.head.line"):get()
	end
	-- A fresh reading is what the page shows anyway: said once it is old.
	local age = model.clock:get() - at
	return if age >= limits.OLD then ui.t("usage.head.updated", { ago = locale.ago(age) }):get() else ""
end

local function refresh()
	limits.refresh()
	hubs.refresh()
	model.load(true)
end

local function head(): Node
	return ui.row {
		id = "usage-head",
		w_full = true,
		shrink = 0,
		items = "center",
		flex_wrap = true,
		gap = "$space.3",
		-- The title keeps its room: where the controls don't fit beside it, they go under it, together.
		ui.column {
			grow = 1,
			min_w = 240,
			gap = "$wavex.space.hair",
			-- A page's title, as on every page: 20.
			ui.text { ui.t("usage.title") :: any, text_size = "$font.size.xl", line_height = "$font.line.xl", weight = "$font.weight.semibold", color = "$text.primary", truncate = true, role = "heading", heading = 1 },
			ui.show(function(): boolean
				return updated_words() ~= ""
			end, ds.Text { updated_words, id = "usage-updated", style = "caption", tone = "tertiary", literal = true, truncate = true }),
		},
		ui.row {
			shrink = 0,
			items = "center",
			gap = "$space.3",
			ui.show(function(): boolean
				return #model.devices() > 1
			end, function(): Node
				return ds.Select {
					value = model.device,
					options = model.devices,
					name = ui.t("usage.device.name"),
					size = "sm",
					w = 168,
				}
			end),
			ds.Segmented {
				id = "usage-range",
				label = ui.t("usage.range.name"),
				value = model.range,
				options = range_options(),
			},
			ds.IconButton {
				id = "usage-refresh",
				icon = "refresh",
				label = ui.t("usage.head.refresh"),
				size = "md",
				tone = "quiet",
				on_click = refresh,
			},
		},
	}
end

-- What stands in place of the report's sections when there is none to show: it failed, the device can't say, or nothing ran.
local function blocked(): string?
	local s = model.status:get()
	if s == "failed" then
		return "failed"
	end
	-- While another loads, the last report still says what stands here.
	local r = model.report:get()
	if r then
		if not r.available then
			return "unavailable"
		end
		local t = r.totals or {}
		if (t.turns or 0) == 0 and (t.active_ms or 0) == 0 and (t.tokens or 0) == 0 then
			return "empty"
		end
	end
	return nil
end

local function blocked_view(kind: string): Node
	if kind == "failed" then
		return ui.column { id = "usage-failed", w_full = true, ds.Callout {
			tone = "danger",
			title = ui.t("usage.failed.title") :: any,
			body = function(): string
				return model.failure:get() or ui.t("usage.failed.body"):get()
			end,
			action = { label = ui.t("common.try_again"), on_click = function()
				model.load()
			end },
		} }
	elseif kind == "unavailable" then
		return ui.column { id = "usage-unavailable", w_full = true, ds.Callout {
			tone = "neutral",
			title = ui.t("usage.unavailable.title") :: any,
			body = function(): string
				local r = model.report:get()
				local why = if r then r.reason else nil
				if why == "device_offline" then
					return ui.t("usage.unavailable.offline"):get()
				elseif why == "unsupported" then
					return ui.t("usage.unavailable.unsupported"):get()
				end
				return ui.t("usage.unavailable.other"):get()
			end,
		} }
	end
	return parts.frame {
		id = "usage-empty",
		w_full = true,
		p = "$space.6",
		ds.EmptyState {
			icon = "chart",
			size = "sm",
			title = ui.t("usage.empty.title"),
			body = function(): string
				local r = model.range:get()
				return ui.t(if r == "day" then "usage.empty.body_day" elseif r == "month" then "usage.empty.body_month" else "usage.empty.body_week"):get()
			end,
		},
	}
end

local function report_sections(): Node
	return ui.presence(function(): string
		return blocked() or "report"
	end, function(kind: string): Node
		if kind ~= "report" then
			return ui.column {
				w_full = true,
				gap = "$space.7",
				ui.column {
					w_full = true,
					gap = "$space.3",
					ds.Text { ui.t("usage.numbers.title") :: any, style = "heading", weight = "$font.weight.semibold", role = "heading" },
					blocked_view(kind),
				},
			}
		end
		return ui.column {
			w_full = true,
			gap = "$space.7",
			parts.Section {
				id = "usage-overview",
				title = ui.t("usage.numbers.title"),
				line = function(): string
					return ui.t("usage.numbers.line", { before = model.before_words() }):get()
				end,
				ui.presence(function(): string
					return if model.status:get() == "loading" and model.report:get() == nil then "loading" else "ready"
				end, function(k: string): Node
					return if k == "loading" then numbers.Skeleton() else numbers.Numbers()
				end, { w_full = true }),
			},
			map.Section(),
			map.Rhythm(),
			spend.Chart(),
			spend.Breakdown(),
			spend.Chats(),
		}
	end, { w_full = true })
end

function M.Page(): Node
	-- Asks again as what is asked changes, and every minute while today's map is showing (the half hour now fills as it goes).
	ui.effect(function()
		model.range:get()
		model.day:get()
		model.device:get()
		model.load()
	end)
	-- Refresh a partial report only while this page is mounted.
	local again_import: (() -> ())? = nil
	ui.effect(function()
		if again_import then
			again_import()
			again_import = nil
		end
		local report = model.report:get()
		if report and report.importing and model.status:get() == "ready" then
			again_import = ui.after(2500, function()
				again_import = nil
				model.load(true)
			end)
		end
	end)
	ui.on_cleanup(function()
		if again_import then again_import() end
	end)
	local tick = ui.every(30000, function()
		model.clock:set(os.time())
	end)
	local again = ui.every(60000, function()
		if model.is_today() and model.status:peek() ~= "loading" then
			model.load(true)
		end
	end)
	ui.on_cleanup(function()
		if type(tick) == "function" then
			tick()
		end
		if type(again) == "function" then
			again()
		end
	end)
	model.clock:set(os.time())
	return ui.column {
		id = "usage-page",
		w_full = true,
		h_full = true,
		min_h = 0,
		ui.scroll {
			id = "usage-scroll",
			w_full = true,
			grow = 1,
			min_h = 0,
			ui.column {
				w_full = true,
				items = "center",
				px = "$space.6",
				pt = "$space.5",
				pb = "$space.8",
				ui.column {
					id = "usage-column",
					w_full = true,
					max_w = COLUMN,
					gap = "$space.7",
					on_resize = function(size: any)
						-- A column laid out at no width (the page leaving, or not yet placed) says nothing of the room: the map, built for the width, would be built twice more.
						if size.w >= 1 and math.abs(parts.width:peek() - size.w) >= 1 then
							parts.width:set(size.w)
						end
					end,
					ui.column {
						w_full = true,
						gap = "$space.6",
						head(),
						-- Hubs stand under the plan limits, their own gap with them: none, and nothing is left between.
						ui.column { w_full = true, limits.Section(), hubs.Section() },
					},
					report_sections(),
				},
			},
		},
	}
end

return M
