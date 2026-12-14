local ds = require("@ds")
local Onboarding = ds.Onboarding
local state = require("@self/state")
local actions = require("@self/actions")
local signin = require("@self/signin")
local auth = require("@account/auth")
local username = require("@self/username")
local card = require("@self/card")
local appearance = require("@self/appearance")
local org = require("@self/org")
local invite = require("@self/invite")
local github = require("@self/github")
local providers = require("@self/providers")
local purpose = require("@self/purpose")
local voice = require("@self/voice")
local integrations = require("@self/integrations")
local agents = require("@self/agents")
local dock = require("@self/dock")
local done = require("@self/done")
local route = require("@self/route")

local function nav(_step: state.Step): { [string]: any }
	return { on_back = actions.back, on_continue = actions.next }
end

local signin_seen = ui.state("signin_seen", false)
-- Someone here for what is new came to no sign-in: until they are sent on, it stays out of sight.
local arriving = ui.state("news_arriving", state.news)

local STEPS: { [state.Step]: () -> Node } = {
	signin = function()
		ui.effect(function()
			local s = auth.state:get()
			if s == "signed_out" or s == "waiting" then
				signin_seen:set(true)
			end
		end)
		local hidden = ui.computed(function(): boolean
			local s = auth.state:get()
			if arriving:get() and s ~= "waiting" then
				return true
			end
			local shown_once = signin_seen:get() or s == "signed_out" or s == "waiting"
			return not shown_once and (s == "restoring" or s == "signed_in")
		end)
		return ui.show(function()
			return not hidden:get()
		end, signin.screen {
			status = state.signin,
			on_create = function()
				actions.start_sign_in("create")
			end,
			on_existing = function()
				actions.start_sign_in("existing")
			end,
			on_cancel = actions.cancel_sign_in,
			says = function()
				return auth.says(auth.failure:get())
			end,
			on_skip = actions.skip_sign_in,
		})
	end,
	appearance = function()
		return appearance(nav("appearance") :: any)
	end,
	purpose = function()
		return purpose(nav("purpose") :: any)
	end,
	username = function()
		return username {
			on_back = actions.back,
			on_not_now = actions.finish,
			on_claimed = actions.claimed_username,
			on_has_one = actions.has_username,
			on_signed_out = actions.signed_out,
		}
	end,
	card = function()
		return card { on_back = actions.back, on_continue = actions.next }
	end,
	org = function()
		return org(nav("org") :: any)
	end,
	invite = function()
		return invite(nav("invite") :: any)
	end,
	github = function()
		return github(nav("github") :: any)
	end,
	providers = function()
		return providers(nav("providers") :: any)
	end,
	voice = function()
		return voice(nav("voice") :: any)
	end,
	integrations = function()
		return integrations(nav("integrations") :: any)
	end,
	agents = function()
		return agents(nav("agents") :: any)
	end,
	dock = function()
		return dock(nav("dock") :: any)
	end,
	done = function()
		return done(nav("done") :: any)
	end,
}

return function(): Node
	local skipped = false
	ui.effect(function()
		if skipped or auth.state:get() ~= "signed_in" then
			return
		end
		skipped = true
		ui.after(0, function()
			if state.step:peek() ~= "signin" then
				return
			end
			local s = state.signin:peek()
			if s == "ready" or (s == "waiting" and not actions.asking()) then
				actions.signed_in()
			end
		end)
	end)
	-- Signed out and here only for what is new: straight to it, as if they had passed on signing in again. Back still reaches Sign in.
	ui.effect(function()
		if not arriving:get() then
			return
		end
		local s = auth.state:get()
		if s == "signed_in" then
			arriving:set(false)
		elseif s == "signed_out" then
			ui.after(0, function()
				if arriving:peek() and state.step:peek() == "signin" and state.signin:peek() == "ready" then
					actions.skip_sign_in()
				end
				arriving:set(false)
			end)
		end
	end)
	ui.effect(function()
		actions.apply_scheme(state.appearance:get())
	end)
	return Onboarding.Frame {
		rail = route() :: any,
		ui.presence(state.step, function(s: state.Step)
			local build = STEPS[s] or STEPS.signin
			return build()
		end, {
			w_full = true,
			h_full = true,
			mode = "wait",
			enter = { opacity = { 0, 1 }, x = { 12, 0 }, duration = 320, ease = "outExpo" },
			exit = { opacity = 0, duration = 120, ease = "inQuad" },
		}),
	}
end
