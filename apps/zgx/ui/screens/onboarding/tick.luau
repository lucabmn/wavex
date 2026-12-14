local ds = require("@ds")

-- The mark on a row that says something is in place.
return function(): Node
	return ui.row {
		w = 32,
		h = 32,
		shrink = 0,
		items = "center",
		justify = "center",
		rounded = "$radius.full",
		bg = "$wavex.tone.success.wash",
		color = "$wavex.tone.success.ink",
		ds.Icon { name = "check-circle", size = 16 },
	}
end
