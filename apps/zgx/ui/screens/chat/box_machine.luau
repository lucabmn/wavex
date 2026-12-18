-- What's said of a chat's Box and what can be done about it: pure functions over the Box (account/boxes), nothing drawn. screens/chat/cloud_machine is the same for a Cloud machine.

local M = {}

local function say(key: string, args: { [string]: any }?): string
	return ui.t(`chat.box.{key}`, args):get()
end

export type Shown = { state: string, step: string?, error: string?, notice: string?, first: boolean? }
export type Banner = { text: string, detail: string?, tone: string?, spinner: boolean?, action: string?, dismissable: boolean? }

local STEPS = { runtime = true, template = true, machine = true, project = true, engine = true }

-- The step it's at while it's being made. The very first one says how long it takes, or minutes of it read as stuck.
function M.making(b: Shown): string
	local words = say(if b.step and STEPS[b.step] then `step.{b.step}` else "step.starting")
	local first = b.first and (b.step == nil or b.step == "runtime" or b.step == "template")
	return if first then say("first", { step = words }) else words
end

-- The line over the composer. `doing` is what was asked of it here (account/boxes `doing`); `waiting` that a message waits for it and says in the transcript what is happening.
function M.banner(b: Shown, opts: { doing: any?, waiting: boolean? }): Banner?
	local doing = opts.doing
	local busy: string? = if doing and doing.busy then doing.action else nil
	if busy == "stop" and b.state == "running" then
		return { text = say("stopping"), spinner = true }
	end
	if b.state == "creating" or ((busy == "start" or busy == "retry") and b.state ~= "running") then
		if opts.waiting and b.state ~= "failed" then
			return nil
		end
		return { text = if b.state == "creating" then M.making(b) else say("starting"), spinner = true }
	end
	if doing and doing.failure then
		return { text = say("action_failed"), detail = doing.failure, tone = "danger", action = say("retry"), dismissable = true }
	end
	if b.state == "failed" then
		local why = if b.error and b.error ~= "" then b.error else say("failed_unknown")
		return { text = say("failed"), detail = why, tone = "danger", action = say("retry") }
	end
	if b.state == "stopped" and not opts.waiting then
		return { text = say("stopped"), action = say("start") }
	end
	return if b.notice then { text = b.notice, dismissable = true } else nil
end

-- What stands under a message that waits for its Box, in the transcript: the step while it's on its way, and that it waits when only the banner's button gets it there.
function M.step(b: Shown, start_failed: boolean?): any?
	if b.state == "failed" or (start_failed and b.state ~= "running") then
		return { text = say("waits") }
	elseif b.state == "creating" then
		return { text = M.making(b), spinner = true }
	elseif b.state == "stopped" then
		return { text = say("starting"), spinner = true }
	end
	return nil
end

-- What a reply that was running says when its Box went away under it.
function M.interrupted(b: Shown): any?
	if b.state == "stopped" then
		return { text = say("interrupted_stopped") }
	elseif b.state == "failed" then
		return { text = say("interrupted_failed") }
	elseif b.state == "creating" then
		return { text = say("resuming"), spinner = true }
	end
	return nil
end

return M
