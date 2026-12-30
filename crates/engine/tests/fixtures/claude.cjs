// The native-subagents scenario from fake-claude.sh, using an npm shim on Windows.
require("node:readline").createInterface({ input: process.stdin }).on("line", line => {
    const { request_id } = JSON.parse(line);
    if (request_id === "wavex_initialize") {
        console.log(JSON.stringify({ type: "control_response", response: { subtype: "success", request_id, response: {} } }));
        return;
    }
    if (!line.includes("scenario:native-subagents")) throw new Error("Unexpected prompt");
    const tools = process.argv.includes("--disallowedTools=Agent,Task,Workflow")
        ? ["Bash"] : ["Bash", "Task", "Workflow"];
    const text = process.argv.some(arg => arg.includes('"WAVEX_SIDE_CHATS_ONLY":"1"'))
        ? "side chats only" : "native subagents";
    const emit = body => console.log(JSON.stringify(body));
    const session_id = "sess-native";
    emit({ type: "system", subtype: "init", model: "claude-fable-5", tools, cwd: process.cwd(), session_id });
    emit({ type: "stream_event", event: { type: "content_block_delta", delta: { type: "text_delta", text } } });
    emit({ type: "result", subtype: "success", result: "ok", usage: { input_tokens: 1, output_tokens: 1 }, session_id });
    process.stdin.destroy();
});
