// Stands in for Claude Code publishing an artifact in tests, with the lines the real one writes.
import { existsSync } from "node:fs";

const file_path = "/site/page.html";
const url = process.argv[2].match(/https:\/\/claude\.ai\/code\/artifact\/[\w-]+/)?.[0];
const address = url ?? "https://claude.ai/code/artifact/11111111-2222-3333-4444-555555555555";
const say = (o) => console.log(JSON.stringify(o));
if (!existsSync(file_path)) process.exit(1);
say({ type: "system", subtype: "init", tools: ["Artifact", "Read"] });
say({ type: "assistant", message: { content: [{ type: "tool_use", id: "t1", name: "Artifact", input: { file_path, url } }] } });
say({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "t1", content: "Published" }] }, tool_use_result: { url: address, path: file_path } });
say({ type: "result", subtype: "success", is_error: false, result: "Published.", usage: { input_tokens: 10, output_tokens: 5 } });
