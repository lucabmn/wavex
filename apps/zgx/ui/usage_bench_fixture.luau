-- The usage fixture's shell and accounts, its report asked of the host (`usage.report`) as the app asks it: the cost tests (`src/usage_cost_tests.rs`) answer with a large ledger run through the host's own report.

local shell = require("@app/usage_fixture")
local usage = require("@account/usage")
local model = require("@app/screens/usage/model")

;(usage :: any).report = function(range: string, day: string?, device: string?): any
	return ui.call("usage.report", { range = range, day = day, device = device })
end

-- A quiet refresh, as the page's minute makes one.
ui.command { id = "bench.quiet", title = "bench.quiet", run = function()
	model.load(true)
end }
-- The half minute's tick of the page's clock.
ui.command { id = "bench.clock", title = "bench.clock", run = function()
	model.clock:set(os.time() + 30)
end }

return shell
