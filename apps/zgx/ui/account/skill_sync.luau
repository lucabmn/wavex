-- The person's own skills, kept the same on all their personal devices: the engine's SkillSync, asked through the desktop's `skills.sync` (src/skill_sync.rs).
-- Every call names the computer it is for, this one unless a caller says otherwise, so an unknown device never turns into another one.

local sessions = require("@account/sessions")

local M = {}

export type Device = { id: string, name: string }
export type SkillState = "synced" | "uploading" | "downloading" | "waiting" | "localOnly" | "skipped" | "error"
export type Skill = {
	key: string,
	root: string,
	rootPath: string,
	name: string,
	path: string,
	state: SkillState,
	detail: string?,
	message: string?,
	size: number?,
	files: number?,
	changedAt: number?,
	changedOn: Device?,
	versions: number?,
}
export type Removed = { key: string, root: string, name: string, removedAt: number?, removedOn: Device? }
export type Status = {
	enabled: boolean,
	available: boolean,
	reason: string?,
	lastSyncAt: number?,
	pending: number,
	skills: { Skill },
	removed: { Removed },
}
export type Version = { id: string, savedAt: number?, savedOn: Device?, size: number?, files: number?, current: boolean? }

-- This computer's device ID, once the engine has said it.
function M.here(): string?
	return sessions.now:peek().here
end

-- One SkillSync action. `params` takes only what the bridge passes on (enabled, key, localOnly, version); `device` is this computer unless given.
function M.call(action: string, params: { [string]: any }?, device: string?): any
	local arg: { [string]: any } = { device = device or M.here(), action = action }
	for k, v in params or {} do
		arg[k] = v
	end
	return ui.call("skills.sync", arg)
end

return M
