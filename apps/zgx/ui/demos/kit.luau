local ds = require("@ds")

local M = {}

function M.row(...: Child): Node
	return ui.row { gap = "$space.3", items = "center", flex_wrap = true, ... }
end

-- A block's title in sentence case: the pages were written in capitals, an
-- eyebrow the design system no longer draws.
function M.sentence(title: string): string
	if title ~= string.upper(title) then
		return title
	end
	return string.sub(title, 1, 1) .. string.lower(string.sub(title, 2))
end

function M.block(title: string, ...: Child): Node
	return ui.column {
		gap = "$space.3",
		ds.SectionTitle { M.sentence(title) },
		...,
	}
end

function M.page(...: Child): Node
	return ui.column { gap = "$space.6", ... }
end

function M.form(...: Child): Node
	return ui.column { gap = "$space.4", w = 320, ... }
end

return M
