-- The voice orb: the lines and dots crates/orb animates (the phones' OrbView draws the same frames), asked of the host 30 times a second while it runs (src/voice_call.rs, `voice.orb`) and drawn here. Its state and the voices' loudness are the call's, so it needs neither.

local M = {}

export type Preset = "inline" | "avatar" | "large" | "hero"
export type Props = {
	preset: Preset,
	size: number,
	running: (() -> boolean)?,
	label: (string | () -> string)?,
	id: string?,
}

local EVERY = if require("@self/prefers").software then 125 else 33

function M.ink(white: number, alpha: number, dark: boolean): string
	local w = math.clamp(white, 0, 1)
	local v = math.floor((if dark then 1 - w else w) * 255 + 0.5)
	return string.format("#%02x%02x%02x%02x", v, v, v, math.floor(math.clamp(alpha, 0, 1) * 255 + 0.5))
end

M.Orb = ui.component(function(props: Props): Node
	local beat = ui.use_state(0)
	ui.effect(function()
		if props.running == nil or props.running() then
			ui.every(EVERY, function()
				beat:set(beat:peek() + 1)
			end)
		end
	end)
	return ui.canvas {
		id = props.id,
		w = props.size,
		h = props.size,
		shrink = 0,
		label = props.label,
		draw = function(c: any, w: number, h: number)
			beat:get()
			local ok, frame = pcall(ui.call_sync, "voice.orb", { preset = props.preset })
			if not ok or type(frame) ~= "table" or type(frame.size) ~= "number" or frame.size <= 0 then
				return
			end
			local dark = string.find(ui.theme.kind(), "dark", 1, true) ~= nil
			local k = math.min(w, h) / frame.size
			local ox, oy = (w - frame.size * k) / 2, (h - frame.size * k) / 2
			local lines: { number }, dots: { number } = frame.lines or {}, frame.dots or {}
			for i = 1, #lines - 6, 7 do
				c:line(
					ox + lines[i] * k,
					oy + lines[i + 1] * k,
					ox + lines[i + 2] * k,
					oy + lines[i + 3] * k,
					M.ink(lines[i + 5], lines[i + 6], dark),
					lines[i + 4] * k
				)
			end
			for i = 1, #dots - 4, 5 do
				c:circle(ox + dots[i] * k, oy + dots[i + 1] * k, dots[i + 2] * k, M.ink(dots[i + 3], dots[i + 4], dark))
			end
		end,
	}
end)

return M
