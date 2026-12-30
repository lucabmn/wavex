// ACP peer for quiet_acp_prompt_stays_working_until_response.
const input = require("node:readline").createInterface({ input: process.stdin });
const send = body => console.log(JSON.stringify({ jsonrpc: "2.0", ...body }));
const update = update => send({ method: "session/update", params: { sessionId: "s-1", update } });
const text = text => update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text } });
let pending = false;
input.on("line", line => {
    const { id, method, params } = JSON.parse(line);
    const reply = result => send({ id, result });
    if (method === "initialize") return reply({ protocolVersion: 1, agentCapabilities: {} });
    if (method === "session/new") return reply({ sessionId: "s-1" });
    if (method !== "session/prompt") return;
    if (pending) throw new Error("Overlapping prompts");
    const prompt = params.prompt[0].text;
    if (prompt === "tools") {
        pending = true;
        text("working");
        for (let i = 0; i < 4; i++) {
            const toolCallId = String(i);
            update({ sessionUpdate: "tool_call", toolCallId, kind: "read", title: "read source",
                status: "pending", rawInput: { path: "source.rs" } });
            update({ sessionUpdate: "tool_call_update", toolCallId, status: "completed", content: [] });
        }
        setTimeout(() => {
            pending = false;
            reply({ stopReason: "end_turn" });
        }, 3600);
    } else {
        text(prompt);
        reply({ stopReason: "end_turn" });
        if (prompt === "self-continue") setTimeout(() => text("autonomous"), 1300);
    }
});
