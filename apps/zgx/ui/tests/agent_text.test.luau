local text = require("../screens/settings/agent_text")

-- Input, as shown, as one word of a command line. The same cases as `text_an_agent_wrote_reads_as_on_the_desktop` in crates/client/src/workspace/agents.rs: a phone and the desktop show the same text.
local CASES: { { string } } = {
	{ "C:\\temp\\new", "C:\\temp\\new", "C:\\temp\\new" },
	{ "C:\\Program Files\\Tools\\mcp.exe", "C:\\Program Files\\Tools\\mcp.exe", "\"C:\\Program Files\\Tools\\mcp.exe\"" },
	{ "C:\\temp\\", "C:\\temp\\", "C:\\temp\\" },
	{ "\\u{202e}", "\\u{5c}u{202e}", "\"\\u{5c}u{202e}\"" },
	{ "Files\u{202E}txt.exe", "Files\\u{202e}txt.exe", "\"Files\\u{202e}txt.exe\"" },
	{ "a\nb", "a\\u{a}b", "\"a\\u{a}b\"" },
	{ "a\tb\r", "a\\u{9}b\\u{d}", "\"a\\u{9}b\\u{d}\"" },
	{ "x\\u", "x\\u", "x\\u" },
	{ "x\\u{", "x\\u{5c}u{", "\"x\\u{5c}u{\"" },
	{ "say \"hi\"", "say \"hi\"", "\"say \\u{22}hi\\u{22}\"" },
	{ "it's", "it's", "\"it's\"" },
	{ "a\u{A0}b", "a\u{A0}b", "\"a\\u{a0}b\"" },
	{ "\u{6587}\u{4EF6}\u{200B}", "\u{6587}\u{4EF6}\\u{200b}", "\"\u{6587}\u{4EF6}\\u{200b}\"" },
	{ "tag\u{E0041}", "tag\\u{e0041}", "\"tag\\u{e0041}\"" },
	{ "", "", "\"\"" },
}

test("agent text: written out as the phones write it out", function()
	for _, c in CASES do
		expect(text.shown(c[1])).to_be(c[2])
		expect(text.word(c[1])).to_be(c[3])
	end
	expect(text.command_line("npx", { "-y", "C:\\a b\\", "\\u{202e}" })).to_be("npx -y \"C:\\a b\\\" \"\\u{5c}u{202e}\"")
end)

test("agent text: a byte that is no UTF-8 is written out as the replacement character", function()
	expect(text.shown("a\255b")).to_be("a\\u{fffd}b")
end)
