-- Activity and usage's state: the range and day asked for, the device, the report the engine sent back, and how its numbers are written (tokens, time, change against the period before, shares).

local usage = require("@account/usage")
local sessions = require("@account/sessions")
local cloud = require("@account/cloud")
local locale = require("@ds/locale")

local M = {}

M.RANGES = { "day", "week", "month" } :: { usage.Range }

-- The range shown, kept across launches; the device ("" for this one, "cloud" for the cloud); the activity map's day ("" for today).
M.range = ui.persist("usage_range", "week")
M.device = ui.state("usage_device", "")
M.day = ui.state("usage_day", "")

-- What the engine answered: `loading` until the first answer for what is asked, then `ready` (with `report`) or `failed` (with what it said).
M.status = ui.state("usage_status", "loading")
M.report = ui.state("usage_report", nil :: usage.Report?)
M.failure = ui.state("usage_failure", nil :: string?)
-- When the report last came in, by this computer's clock: "Updated 2 min ago".
M.fetched = ui.state("usage_fetched", nil :: number?)
-- The time, as the page reads it for "2 min ago" and "resets in 3 h": moved on every half minute while the page is open.
M.clock = ui.state("usage_clock", os.time())

-- A refresh timestamp is not a content key. Keep the chart trees and the
-- user's selected square alive across quiet refreshes with identical data.
-- Each section has its own count, moved only when what it shows changed:
-- the period before slides with the clock, so the totals change on nearly
-- every refresh while the chats, the chart and the breakdown don't.
M.figures = ui.state("usage_figures_revision", 0)
M.chart = ui.state("usage_chart_revision", 0)
M.breakdown = ui.state("usage_breakdown_revision", 0)
M.chats = ui.state("usage_chats_revision", 0)
M.grid = ui.state("usage_grid_revision", 0)
M.rhythm = ui.state("usage_rhythm_revision", 0)
M.map_now = ui.state("usage_grid_now", nil :: number?)

local function equal(a: any, b: any, skip: { [string]: boolean }?): boolean
	if a == b then return true end
	if type(a) ~= "table" or type(b) ~= "table" then return false end
	for k, value in a do
		if not (skip and skip[k]) and not equal(value, b[k], nil) then return false end
	end
	for k in b do
		if not (skip and skip[k]) and a[k] == nil then return false end
	end
	return true
end

local function half(map: any): number?
	return if map and map.now then math.floor((map.now - (map.start or 0)) / 1800) else nil
end

-- Whether the fields a section reads are the same in both reports.
local function same(old: any, new: any, keys: { string }): boolean
	for _, k in keys do
		if not equal(old[k], new[k], nil) then
			return false
		end
	end
	return true
end

local function tokens_of(r: any): number?
	return if r.totals then r.totals.tokens else nil
end

local function publish(next_report: any)
	local old = M.report:peek()
	if not old or not equal(old, next_report, { generated = true, to = true, map = true, rhythm = true }) then
		M.figures:set(M.figures:peek() + 1)
	end
	if not old or not same(old, next_report, { "buckets", "providers", "unit", "from", "tracked_since", "available" }) then
		M.chart:set(M.chart:peek() + 1)
	end
	if not old or tokens_of(old) ~= tokens_of(next_report) or not same(old, next_report, { "providers", "models", "accounts", "available" }) then
		M.breakdown:set(M.breakdown:peek() + 1)
	end
	if not old or not same(old, next_report, { "chats", "providers", "available" }) then
		M.chats:set(M.chats:peek() + 1)
	end
	local map = next_report.map
	if not old or half(old.map) ~= half(map) or not equal(old.map, map, { now = true }) then
		M.grid:set(M.grid:peek() + 1)
	end
	if not old or not equal(old.rhythm, next_report.rhythm, nil) then
		M.rhythm:set(M.rhythm:peek() + 1)
	end
	M.map_now:set(if map then map.now else nil)
	M.report:set(next_report)
end

local asked = 0

local function range(): usage.Range
	local r = M.range:peek()
	return if r == "day" or r == "month" then r else "week"
end

-- The device to ask, for the engine: nil for this one.
function M.device_id(): string?
	local d = M.device:peek()
	if d == "" then
		return nil
	elseif d == "cloud" then
		return cloud.device()
	end
	return d
end

-- Asks for the report of what is chosen now. A later answer wins: one for a range or day left since is dropped. `quiet` keeps what shows while it asks again.
function M.load(quiet: boolean?)
	asked += 1
	local mine = asked
	if not quiet or M.report:peek() == nil then
		M.status:set("loading")
	end
	local day = M.day:peek()
	usage.report(range(), if day ~= "" then day else nil, M.device_id()):after(function(v: any)
		if mine ~= asked then
			return
		end
		ui.batch(function()
			publish(if type(v) == "table" then v else { available = false, reason = "unsupported" })
			M.failure:set(nil)
			M.fetched:set(os.time())
			M.status:set("ready")
		end)
	end, function(err: any)
		if mine ~= asked then
			return
		end
		local word = if type(err) == "string" then err elseif type(err) == "table" or type(err) == "userdata" then err.message else nil
		ui.batch(function()
			M.failure:set(if type(word) == "string" and word ~= "" then word else nil)
			M.status:set("failed")
		end)
	end)
end

-- Today, by this computer's calendar.
function M.today(): string
	return os.date("%Y-%m-%d") :: any
end

local function noon(day: string): number?
	local y, m, d = string.match(day, "^(%d+)-(%d+)-(%d+)$")
	if not y then
		return nil
	end
	return os.time({ year = tonumber(y) :: number, month = tonumber(m) :: number, day = tonumber(d) :: number, hour = 12 })
end

-- The map's day as a time (its noon), today's when none is chosen.
function M.day_at(): number
	local d = M.day:get()
	return noon(if d ~= "" then d else M.today()) or os.time()
end

function M.is_today(): boolean
	local d = M.day:get()
	return d == "" or d == M.today()
end

-- A day earlier or later; never past today.
function M.step_day(by: number)
	local at = noon(if M.day:peek() ~= "" then M.day:peek() else M.today())
	if not at then
		return
	end
	local next: string = os.date("%Y-%m-%d", at + by * 86400) :: any
	if next >= M.today() then
		next = ""
	end
	if next ~= M.day:peek() then
		M.day:set(next)
	end
end

-- The devices it can show: this one, the others of the person's that are online, and the cloud when it is on. A Box is none of them: it lasts as long as its chat.
export type Choice = { value: string, label: string, icon: string? }
function M.devices(): { Choice }
	local out: { Choice } = { { value = "", label = ui.t("usage.device.here"):get(), icon = "laptop" } }
	for _, d in sessions.now:get().devices or {} do
		if not d.here and not d.cloud and not d.sandbox and d.online ~= false then
			table.insert(out, { value = d.id, label = d.name, icon = "monitor" })
		end
	end
	if cloud.on() then
		table.insert(out, { value = "cloud", label = ui.t("usage.device.cloud"):get(), icon = "cloud" })
	end
	return out
end

-- Numbers ------------------------------------------------------------------

local function trim(s: string): string
	return (string.gsub(s, "%.0$", ""))
end

-- A count of tokens in a few characters: 950, 12.4K, 3.1M, 1.2B.
function M.tokens(n: number?): string
	local v = math.max(0, n or 0)
	if v < 1000 then
		return tostring(math.floor(v + 0.5))
	elseif v < 1e6 then
		return trim(string.format(if v < 1e4 then "%.1f" else "%.0f", v / 1e3)) .. "K"
	elseif v < 1e9 then
		return trim(string.format(if v < 1e7 then "%.1f" else "%.0f", v / 1e6)) .. "M"
	end
	return trim(string.format("%.1f", v / 1e9)) .. "B"
end

-- A whole number with its thousands grouped: 12,480.
function M.count(n: number?): string
	local digits = tostring(math.floor(math.max(0, n or 0) + 0.5))
	local out = string.reverse((string.gsub(string.reverse(digits), "(%d%d%d)", "%1,")))
	return if string.sub(out, 1, 1) == "," then string.sub(out, 2) else out
end

-- Time worked, from milliseconds: 3h 12m, 45m, 30s, 0m.
function M.duration(ms: number?): string
	local s = math.floor(math.max(0, ms or 0) / 1000)
	if s >= 3600 then
		local h, m = s // 3600, (s % 3600) // 60
		return if m == 0 then locale.s("time.short.hours", { n = h }) else locale.s("time.short.hours_minutes", { h = h, m = m })
	elseif s >= 60 then
		return locale.s("time.short.minutes", { n = s // 60 })
	elseif s > 0 then
		return locale.s("time.short.seconds", { n = s })
	end
	return locale.s("time.short.minutes", { n = 0 })
end

export type Change = { dir: string, text: string, said: string }

-- How a number moved against the period before: an arrow and a percent, a factor past 1000% (↑12×), "new" from nothing. Nil without a period before to hold it against.
function M.change(now: number?, before: number?): Change?
	if before == nil or now == nil then
		return nil
	end
	if before <= 0 then
		if now <= 0 then
			return nil
		end
		return { dir = "new", text = ui.t("usage.change.new"):get(), said = ui.t("usage.change.new_said"):get() }
	end
	local pct = (now - before) / before * 100
	local up = pct > 0
	local size = math.abs(pct)
	if size < 0.5 then
		return { dir = "flat", text = "→ 0%", said = ui.t("usage.change.flat_said"):get() }
	end
	local amount = if size > 1000 then `{math.floor(now / before + 0.5)}×` else `{math.floor(size + 0.5)}%`
	return {
		dir = if up then "up" else "down",
		text = `{if up then "↑" else "↓"} {amount}`,
		said = ui.t(if up then "usage.change.up_said" else "usage.change.down_said", { amount = amount }):get(),
	}
end

-- What "the period before" is, for the range shown.
function M.before_words(): string
	local r = M.range:get()
	return ui.t(if r == "day" then "usage.change.vs_day" elseif r == "month" then "usage.change.vs_month" else "usage.change.vs_week"):get()
end

-- A share, as a whole percent: "62%".
function M.percent(fraction: number): string
	return `{math.floor(math.clamp(fraction, 0, 1) * 100 + 0.5)}%`
end

-- A half hour's span by the clock: "2:00 pm–2:30 pm".
function M.half_hour(start: number): string
	return `{locale.clock(start)}–{locale.clock(start + 1800)}`
end

-- A provider's name for its harness id, from the report, the accounts or the id itself.
function M.harness_name(harness: string?): string
	if not harness or harness == "" then
		return ui.t("usage.unknown"):get()
	end
	local r = M.report:get()
	for _, p in (if r then r.providers else nil) or {} do
		if p.harness == harness and p.name and p.name ~= "" then
			return p.name
		end
	end
	local agents = require("@account/agents")
	for _, a in agents.now:get().list or {} do
		if a.id == harness then
			return a.name
		end
	end
	return harness
end

-- A provider's mark, by its harness id, where the accounts know it.
function M.harness_mark(harness: string?): string?
	local agents = require("@account/agents")
	for _, a in agents.now:get().list or {} do
		if a.id == harness then
			return a.mark
		end
	end
	return nil
end

-- The colour of a provider in the charts, the same everywhere on the page: by its place in the report's providers.
function M.series_of(harness: string?): string
	local ink = require("@ds/visual_ink")
	local r = M.report:get()
	for i, p in (if r then r.providers else nil) or {} do
		if p.harness == harness then
			return ink.series(i)
		end
	end
	return "$text.tertiary"
end

return M
