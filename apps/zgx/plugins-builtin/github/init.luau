--!strict

local wavex = require("./wavex")("github")
local Badge = require("./badge")
local CardRow = require("./card_row")
local pulls = require("./pulls")(wavex)
local watch = require("./watch")(wavex, pulls)
-- Keep watching pull requests even if neither view has opened.
local viewer: (({ tab: any }) -> Node)? = nil
local board: (({ page: any, panel: any? }) -> Node)? = nil
require("./notices")(wavex, watch)

wavex.place {
	at = ".session-title",
	after = function(): Node
		local id = wavex.need("session").id
		local pr = watch.pr(id)
		local panel = wavex.context("panel")
		return ui.show(function(): boolean
			return pr() ~= nil
		end, Badge {
			words = wavex,
			pr = pr,
			on_open = function()
				local now = pr()
				if now and panel then
					wavex.open({ session = id })
					panel.open_tab {
						kind = "github-pr",
						title = if now.title and now.title ~= "" then now.title else `#{now.number}`,
						icon = "pull-request",
						data = { url = now.url, number = now.number, session = id },
					}
				end
			end,
		})
	end,
}

wavex.place {
	at = ".session-card-end",
	after = function(): Node
		local pr = watch.pr(wavex.need("session").id)
		return ui.show(function(): boolean
			return pr() ~= nil
		end, CardRow(pr))
	end,
}

local GitSlot = require("./git_slot")(wavex, watch)
wavex.place {
	at = "slot:git.branch",
	after = GitSlot.build,
}

require("./git_history")(wavex, pulls)

wavex.place {
	at = "slot:wavex.panel.details",
	after = function(): Node
		return require("./panel_row")(wavex, watch)()
	end,
}

wavex.tab("github-pr", function(tab: any): Node
	local Viewer = viewer or require("./viewer")(wavex, pulls)
	viewer = Viewer
	return Viewer { tab = tab }
end)

wavex.page {
	id = "pulls",
	title = wavex.t("page.pulls"),
	icon = "pull-request",
	build = function(page: any): Node
		local Board = board or require("./board")(wavex, pulls)
		board = Board
		return Board { page = page, panel = wavex.context("panel") }
	end,
}
