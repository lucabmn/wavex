local ds = require("@ds")

-- The mark on a row that says something is in place: the check alone, in the success ink, where a row's lead sits.
return function(): Node
	return ui.row {
		w = 32,
		h = 32,
		shrink = 0,
		items = "center",
		justify = "center",
		color = "$wavex.tone.success.ink",
		ds.Icon { name = "check-circle", size = 16 },
	}
end
