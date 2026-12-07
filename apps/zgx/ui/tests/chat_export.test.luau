local export = require("../screens/chat/export")

local WORDS = { you = "You", agent = "Agent" }

test("a conversation is its title, then each message under who said it", function()
	local text = export.markdown("Fix the build", {
		{ id = "1", role = "user", text = "Why does it fail?", copy = "Why does it fail?" },
		{ id = "2", role = "assistant", text = "", copy = "The linker can't find `zlib`.", model = "Opus" },
	}, WORDS)
	expect(text).to_be("# Fix the build\n\n## You\n\nWhy does it fail?\n\n## Opus\n\nThe linker can't find `zlib`.\n")
end)

test("a speaker's messages in a row share one heading, and a reply without a model is the agent's", function()
	local text = export.markdown(nil, {
		{ id = "1", role = "user", text = "One" },
		{ id = "2", role = "user", text = "Two" },
		{ id = "3", role = "assistant", text = "", copy = "First part." },
		{ id = "4", role = "assistant", text = "", copy = "Second part." },
		{ id = "5", role = "user", text = "Three" },
	}, WORDS)
	expect(text).to_be("## You\n\nOne\n\nTwo\n\n## Agent\n\nFirst part.\n\nSecond part.\n\n## You\n\nThree\n")
end)

test("what has no words is left out: a switch of agent, a wake, a reply of tool calls alone", function()
	local text = export.markdown("  A title\nover two lines ", {
		{ id = "1", role = "switch", text = "", from = "Claude", to = "Codex" },
		{ id = "2", role = "wake", text = "" },
		{ id = "3", role = "user", text = "  Run the tests  \n" },
		{ id = "4", role = "assistant", text = "", tools = {} },
		{ id = "5", role = "assistant", text = "", copy = "   " },
	}, WORDS)
	expect(text).to_be("# A title over two lines\n\n## You\n\nRun the tests\n")
end)

test("a message another chat sent is under that chat's name", function()
	local text = export.markdown(nil, {
		{ id = "1", role = "user", text = "Status?", copy = "Status?", sender = { chat = "c9", title = "Release captain" } },
		{ id = "2", role = "assistant", text = "", copy = "Green." },
	}, WORDS)
	expect(text).to_be("## Release captain\n\nStatus?\n\n## Agent\n\nGreen.\n")
end)

test("a chat with nothing said is nothing to copy", function()
	expect(export.markdown("Untitled", {}, WORDS)).to_be("")
	expect(export.markdown("Untitled", { { id = "1", role = "wake", text = "" } }, WORDS)).to_be("")
end)
