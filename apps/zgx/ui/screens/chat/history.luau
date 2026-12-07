-- The prompts sent from this device, brought back into a composer with ↑ and ↓ as a shell brings back its lines: ↑ in an empty draft shows the last one, again the one before, ↓ walks forward and ends on an empty draft, as it began.
-- Kept on this device only (`ui.persist`), newest last, one of each. What a prompt carried (files, pictures, appshots) isn't kept: only its words and the mentions among them.

local ComposerAtoms = require("@ds/composer_atoms")

local M = {}

export type Entry = { text: string, atoms: { ComposerAtoms.AtomEntry }? }
export type Cursor = {
	step: (dir: number, text: string) -> Entry?,
	reset: () -> (),
}

-- How many prompts are kept, and the longest one that is: a pasted log is not something to walk back through.
M.LIMIT = 100
M.MOST = 8 * 1024

local kept = ui.persist("chat_prompt_history", {} :: { Entry })
local changes = 0

local function blank(text: string): boolean
	return string.find(text, "%S") == nil
end

-- The list with `entry` as its newest: an earlier copy of the same words leaves, and the oldest go past `limit`.
function M.added(list: { Entry }, entry: Entry, limit: number): { Entry }
	local out: { Entry } = {}
	for _, e in list do
		if type(e) == "table" and type(e.text) == "string" and e.text ~= entry.text then
			table.insert(out, e)
		end
	end
	table.insert(out, entry)
	local over = #out - limit
	if over <= 0 then
		return out
	end
	local newest: { Entry } = {}
	for i = over + 1, #out do
		table.insert(newest, out[i])
	end
	return newest
end

-- A prompt as it's kept: its words without the chips of what it carried, which don't outlive the send.
function M.kept_of(text: string, atoms: { ComposerAtoms.AtomEntry }?): Entry
	local words, marks = text, atoms or {}
	local carried: { [string]: boolean } = {}
	for _, a in marks do
		if a.data and a.data.cargo_id then
			carried[a.data.cargo_id] = true
		end
	end
	for id in carried do
		words, marks = ComposerAtoms.remove_by_cargo(words, marks, id)
	end
	return { text = words, atoms = if #marks > 0 then marks else nil }
end

function M.record(text: string, atoms: { ComposerAtoms.AtomEntry }?)
	local entry = M.kept_of(text, atoms)
	if blank(entry.text) or #entry.text > M.MOST then
		return
	end
	changes += 1
	kept:set(M.added(kept:peek(), entry, M.LIMIT))
end

function M.list(): { Entry }
	return kept:peek()
end

function M.clear()
	changes += 1
	kept:set({})
end

-- One composer's place in the list. `step(-1, text)` is ↑ and `step(1, text)` is ↓, given the draft as it stands; it answers with what to show, or nil when the key isn't history's to take (a draft being written, nothing kept, ↓ outside a walk).
-- A walk lasts while the draft is still what was last shown: typing into a prompt brought back makes it the draft, and the arrows move the caret again.
function M.cursor(): Cursor
	-- `at` is the entry shown, counted from the oldest; 0 outside a walk.
	local at = 0
	local shown: string? = nil
	local seen = changes

	local function reset()
		at, shown = 0, nil
	end
	local function step(dir: number, text: string): Entry?
		local list = kept:peek()
		if seen ~= changes then
			seen = changes
			reset()
		end
		if at > 0 and shown ~= text then
			reset()
		end
		if dir < 0 then
			if at == 0 then
				if text ~= "" or #list == 0 then
					return nil
				end
				at = #list
			elseif at > 1 then
				at -= 1
			end
		elseif at == 0 then
			return nil
		elseif at < #list then
			at += 1
		else
			reset()
			return { text = "" }
		end
		local entry = list[at]
		if type(entry) ~= "table" or type(entry.text) ~= "string" then
			reset()
			return nil
		end
		shown = entry.text
		return entry
	end
	return { step = step, reset = reset }
end

-- Shows what a step answered in a composer's draft, the caret at its end.
function M.show(text: State<string>, atoms: State<{ ComposerAtoms.AtomEntry }>, entry: Entry)
	local marks = if type(entry.atoms) == "table" then ComposerAtoms.restyle(entry.atoms) else {}
	ComposerAtoms.apply(text, atoms, entry.text, marks, nil, #entry.text)
end

return M
