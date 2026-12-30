local ds = require("@ds")
ds.setup()

local width = ui.state("github_fixture.width", 0)
local template = ui.state("github_fixture.template", "")
local light = ui.state("github_fixture.light", false)
local address = ui.state("github_fixture.url", "https://github.com/zeronsh/zgx/pull/1264")
-- Another of the plugin's tabs, with its own data: the new pull request form.
local kind = ui.state("github_fixture.kind", "github-pr")
local preset = ui.state("github_fixture.data", "")
local PRESETS: { [string]: any } = {
	-- A branch only on this device, three commits ahead of main.
	new_pr = { session = "s1", repo = "example/atlas", head = "feat/settings-sync", remote = "origin", cwd = "/work/atlas", base = "origin/main", upstream = false, ahead = 0, base_ahead = 3 },
	-- Already on GitHub.
	new_pr_pushed = { session = "s1", repo = "example/atlas", head = "feat/settings-sync", remote = "origin", cwd = "/work/atlas", base = "origin/main", upstream = true, ahead = 0, base_ahead = 3 },
	-- The default branch itself.
	-- #42 opened from a chat in a project on this device: the guide can be written here.
	guide = { url = "https://github.com/example/atlas/pull/42", session = "s1", project = "p1" },
	new_pr_main = { session = "s1", repo = "example/atlas", head = "main", remote = "origin", cwd = "/work/atlas", base = "origin/main", upstream = true, ahead = 0, base_ahead = 1 },
}
local tab_data = {
	get = function(): any
		return PRESETS[preset:get()]
	end,
	peek = function(): any
		return PRESETS[preset:peek()]
	end,
}

ui.theme.register {
	name = "pink-light",
	type = "light",
	extends = "wavex-light",
	tokens = {
		accent = "#ff2d95",
		background = "#ffe3f1",
		wavex = { window = "#ffe3f1", settings = { card = "#fff3f9", edge = "#ffb3d6", rule = "#ffd0e6" } },
	},
}
ui.theme.register {
	name = "pink-dark",
	type = "dark",
	extends = "wavex-dark",
	tokens = {
		accent = "#ff4fa8",
		background = "#24101c",
		wavex = { window = "#24101c", settings = { card = "#341628", edge = "#ff4fa83d", rule = "#ff4fa826" } },
	},
}

return ui.presence(function(): string
	return `{template:get()}|{light:get()}|{width:get()}|{address:get()}|{kind:get()}|{ui.json.encode(tab_data:get())}`
end, function(): Node
	local w = width:peek()
	local scheme = if light:peek() then "light" else "dark"
	return ui.column {
		id = "root",
		w_full = true,
		h_full = true,
		items = "center",
		theme = if template:peek() == "pink" then `pink-{scheme}` else `wavex-{scheme}`,
		bg = "$wavex.window",
		ui.column {
			w = if w > 0 then ui.raw(w, "a side pane's width") else nil,
			w_full = w == 0,
			h_full = true,
			provide = { tab = { kind = kind:peek(), title = "#1264", data = tab_data:peek() or { url = address:peek(), session = "s1" } } },
			ui.column { id = "slot", class = "plugin-tab plugin-github", w_full = true, h_full = true, ui.text { "placeholder" } },
		},
	}
end, { w_full = true, h_full = true })
