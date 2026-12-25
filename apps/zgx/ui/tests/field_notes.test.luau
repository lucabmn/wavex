-- A field whose error is a function takes no room under its box while there
-- is no error: the notes line comes with the error, and goes with it. In the
-- gallery's form, Email (an error as a function) stands between Name (a hint)
-- and Password: the form's gap after Email's box is the gap after Name's hint.

local function top_and_bottom(app: any, target: string): (number, number)
	local first = app:tree(target):match("[^\n]+") or ""
	local y, h = first:match(" %-?%d+,(%-?%d+) %d+x(%d+)")
	return tonumber(y) or -1, (tonumber(y) or -1) + (tonumber(h) or 0)
end

test("a field with no error ends at its box", function()
	local app = mount("gallery.luau")
	app:resize(1200, 900)
	app:set_state("page", "text_field")
	app:set_state("tf_email", "ada@example.com")
	app:frames(40)
	local _, hint_end = top_and_bottom(app, 'role:text "As it shows to your team."')
	local email_top = top_and_bottom(app, 'role:text "Email"')
	local _, email_end = top_and_bottom(app, 'role:textbox "Email"')
	local password_top = top_and_bottom(app, 'role:text "Password"')
	expect(hint_end > 0 and email_end > 0).to_be(true)
	-- The text box is inside the field's 1 edge.
	expect(password_top - (email_end + 1)).to_be(email_top - hint_end)
end)
