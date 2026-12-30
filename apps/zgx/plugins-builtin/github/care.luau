--!strict
-- The engine's side of a pull request: whether a chat looks after it
-- (pr_care.*) and what agents found reviewing it (reviews.*), the host
-- actions of target/polish/VERTRAG-PR.md asked through the plugin's agents
-- call. A device without them (no `pr-care-v1`) answers once with an error;
-- then everything here stays empty and the page shows nothing of it.
-- A watch answers with its latest value (nil until the first, {error} when it
-- failed); one watch of each kind runs at a time, so only the chat and the
-- pull request on screen are watched, and each is stopped when it goes.

local POLL_IDLE_MS, POLL_BUSY_MS = 30 * 1000, 5 * 1000

return function(wavex: any)
	local M = {}
	-- nil: not asked yet; true: the device knows; false: it doesn't.
	local known = ui.state("github.care.known", nil :: boolean?)

	local function unknown(why: any): boolean
		local text = string.lower(tostring(if type(why) == "table" and why.message then why.message else why))
		return string.find(text, "unknown", 1, true) ~= nil or string.find(text, "old_engine", 1, true) ~= nil or string.find(text, "not supported", 1, true) ~= nil
	end

	-- The guide an agent writes (pr_guide.*, VERTRAG-GUIDE.md) comes with `pr-guide-v1`, apart from the reviews.
	local guide_known = ui.state("github.care.guide_known", nil :: boolean?)

	local function call(op: string, args: any, ok: (value: any) -> (), failed: ((why: string) -> ())?)
		local known = if string.sub(op, 1, 9) == "pr_guide." then guide_known else known
		if known:peek() == false then
			if failed then
				failed(wavex.s("pr.engine.unknown"))
			end
			return
		end
		-- A host without the agents call at all throws at once: that is a device without it too.
		-- The plugin's own agents call, as wavex.luau's usage and models make it (the SDK copy stays as it is).
		local asked, task = pcall(ui.call, "plugin.github.agents", { op = op, args = if args == nil then {} else args, device = ui.null })
		if not asked then
			known:set(false)
			if failed then
				failed(wavex.s("pr.engine.unknown"))
			end
			return
		end
		task:after(function(value: any)
			if known:peek() ~= true then
				known:set(true)
			end
			ok(value)
		end, function(why: any)
			if unknown(why) then
				known:set(false)
			end
			if failed then
				failed(wavex.reason(why))
			end
		end)
	end
	M.call = call

	function M.available(): boolean
		return known:get() == true
	end

	-- Watches `op` while the caller is on screen, asking for its latest value now and
	-- again; sooner until the first answer and while `busy` says so. Stops it on cleanup.
	local function polled(op: string, args: any, busy: ((value: any) -> boolean)?): (() -> any, () -> ())
		local known = if string.sub(op, 1, 9) == "pr_guide." then guide_known else known
		local value = ui.state(`github.care.{op}.{ui.json.encode(args)}`, nil :: any)
		local stopped = false
		local timer: (() -> ())? = nil
		local function ask()
			if stopped or known:peek() == false then
				return
			end
			call(op, args, function(v: any)
				-- A watch that failed says only {error}; a guide that failed has a state too.
				if type(v) == "table" and v.error ~= nil and v.state == nil then
					-- A failed watch reconnects by itself; what was shown stays.
				elseif v ~= nil then
					value:set(v)
				end
				if not stopped then
					local soon = v == nil or (busy ~= nil and busy(v))
					timer = ui.after(if soon then POLL_BUSY_MS else POLL_IDLE_MS, ask)
				end
			end, function()
				if not stopped and known:peek() ~= false then
					timer = ui.after(POLL_IDLE_MS, ask)
				end
			end)
		end
		ask()
		pcall(ui.on_cleanup, function()
			stopped = true
			if timer then
				timer()
			end
			if known:peek() == true then
				local stop = table.clone(args)
				stop.stop = true
				call(op, stop, function() end)
			end
		end)
		return function(): any
			return value:get()
		end, function()
			if timer then
				timer()
				timer = nil
			end
			ask()
		end
	end

	-- A chat's care for its pull request, or nil.
	function M.watch_care(chat_id: string): (() -> any, () -> ())
		return polled("pr_care.watch", { chat_id = chat_id })
	end

	function M.set_care(chat_id: string, fields: { [string]: any }, done: (() -> ())?, failed: ((why: string) -> ())?)
		local args = table.clone(fields)
		args.chat_id = chat_id
		call("pr_care.set", args, function()
			if done then
				done()
			end
		end, failed)
	end

	-- Reviews of a pull request, newest first.
	function M.watch_reviews(repo: string, number: number): (() -> { any }, () -> ())
		local get, again = polled("reviews.watch", { repo = repo, number = number }, function(v: any): boolean
			local first = type(v) == "table" and v[1] or nil
			return first ~= nil and first.state == "running"
		end)
		return function(): { any }
			local v = get()
			return if type(v) == "table" then v else {}
		end, again
	end

	function M.start_review(target: { [string]: any }, project_id: string?, done: (value: any) -> (), failed: (why: string) -> ())
		call("reviews.start", { target = target, project_id = project_id }, done, failed)
	end

	function M.cancel_review(id: string, done: () -> (), failed: (why: string) -> ())
		call("reviews.cancel", { id = id }, function()
			done()
		end, failed)
	end

	function M.triage(review_id: string, finding_id: string, state: string, reason: string?, done: () -> (), failed: (why: string) -> ())
		call("reviews.triage", { review_id = review_id, finding_id = finding_id, state = state, reason = reason }, function()
			done()
		end, failed)
	end

	function M.send(review_id: string, finding_ids: { string }, chat_id: string?, done: (value: any) -> (), failed: (why: string) -> ())
		call("reviews.send", { review_id = review_id, finding_ids = finding_ids, chat_id = chat_id }, done, failed)
	end

	function M.review_settings(project_id: string, done: (value: any) -> ())
		call("reviews.get_settings", { project_id = project_id }, done)
	end

	-- Whether this device's Wavex writes guides: nil until it answered.
	function M.guide_known(): boolean?
		return guide_known:get()
	end

	-- The latest guide of a pull request (with `previous`, the last one done, while it isn't), or nil.
	-- Asked of the device the chat runs on, which holds the project's folder.
	function M.watch_guide(repo: string, number: number, chat_id: string?): (() -> any, () -> ())
		return polled("pr_guide.watch", { repo = repo, number = number, chat_id = chat_id }, function(v: any): boolean
			return type(v) == "table" and v.state == "running"
		end)
	end

	function M.start_guide(args: { [string]: any }, done: (value: any) -> (), failed: (why: string) -> ())
		call("pr_guide.start", args, done, failed)
	end

	function M.cancel_guide(repo: string, number: number, chat_id: string?, done: () -> (), failed: (why: string) -> ())
		call("pr_guide.cancel", { repo = repo, number = number, chat_id = chat_id }, function()
			done()
		end, failed)
	end

	function M.set_review_settings(project_id: string, fields: { [string]: any }, failed: (why: string) -> ())
		local args = table.clone(fields)
		args.project_id = project_id
		call("reviews.set_settings", args, function() end, failed)
	end

	return M
end
