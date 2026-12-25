// Stands in for Claude in tests. What it does is chosen by words in the brief:
// FAIL-CHECK, FAIL-REVIEW-ONCE, ASK, BAD-ANSWER-ONCE, HANG, LIMIT, SIGNED-OUT, NEVER.
import { execSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";

const kind = process.argv[2];
const brief = readFileSync("/in/brief.md", "utf8");
const has = (w) => brief.includes(w);
const say = (o) => console.log(JSON.stringify(o));
const give = (o) => writeFileSync("/out/result.json", JSON.stringify(o));
const end = (more = {}) => {
  say({ type: "result", subtype: "success", is_error: false, usage: { input_tokens: 10, output_tokens: 5 }, total_cost_usd: 0.01, ...more });
  process.exit(0);
};
say({ type: "assistant", message: { content: [{ type: "tool_use", name: "Read", input: { file_path: "/in/brief.md" } }] } });

if (has("HANG")) await new Promise((r) => setTimeout(r, 3_600_000));
if (has("LIMIT") && !has("Their answer")) {
  say({ type: "rate_limit_event", rate_limit_info: { status: "rejected", rateLimitType: "five_hour", utilization: 1, resetsAt: Math.floor(Date.now() / 1000) + 15 } });
  end({ is_error: true, result: "limit" });
}

const ask = { text: "Which color should it be?", options: [{ label: "Pink", effect: "Warm" }, { label: "Blue", effect: "Cool" }], recommended: 0 };
const criteria = [{ kind: "screen", text: "It shows the new words" }];

if (kind === "plan") {
  if (!existsSync("/in/answers.md")) {
    give({ outcome: "questions", questions: [ask, { ...ask, text: "Who is it for?" }] });
    end();
  }
  mkdirSync("/out/screens", { recursive: true });
  writeFileSync("/out/screens/home.html", "<h1>Home</h1>");
  const wish = readFileSync("/in/request.md", "utf8");
  give({
    outcome: "plan",
    plan: { name: "Test product", key: "TST", kind: "app", purpose: wish.slice(0, 200), audience: "Testers", features: ["One"], left_out: [], screens: [{ id: "home", name: "Home", shows: "Words" }], saves: "Nothing", internet: false, milestones: [{ name: "First", try_it: "Open it" }], assumptions: [] },
  });
  end();
}
if (kind === "tickets") {
  const t = (title, depends_on = []) => ({ title, type: "story", epic: "All", body: readFileSync("/in/request.md", "utf8"), priority: "high", estimate: 1, milestone: 0, depends_on, criteria });
  give({ tickets: [t("Show the first words"), t("Show more words", [0])] });
  end();
}
if (kind === "build") {
  const key = brief.match(/^# (\S+):/)[1];
  if (has("ASK") && !has("Decided by the person")) {
    give({ outcome: "blocked", summary: "s", plain_summary: "A choice is needed.", question: ask, discovered: [] });
    end();
  }
  if (has("BAD-ANSWER-ONCE") && !has("Your last answer was refused")) {
    give({ outcome: "done", nonsense: true });
    end();
  }
  const n = existsSync("/workspace/src/words.ts") ? readFileSync("/workspace/src/words.ts", "utf8").length : 0;
  const tried = has("The last try did not pass");
  const bad = (has("FAIL-CHECK-ONCE") && !tried) || has("NEVER");
  writeFileSync("/workspace/src/words.ts", `${n ? readFileSync("/workspace/src/words.ts", "utf8").replace(/^.*: number = "bad".*\n?/gm, "") : ""}export const w${key.replace("-", "_")}_${Date.now()} = "${key}";\n${bad ? 'export const bad: number = "bad";\n' : ""}`);
  execSync("git add -A && git -c user.name=t -c user.email=t@t commit -qm work", { cwd: "/workspace" });
  give({ outcome: "done", summary: "s", plain_summary: `New words from ${key}.`, question: null, discovered: [] });
  end();
}
if (kind === "review") {
  give({ findings: has("FAIL-REVIEW-ONCE") && !has("Problems found last time") ? [{ blocking: true, claim: "The words are wrong", proof: "Looked" }, { blocking: true, claim: "No proof", proof: "" }] : [] });
  end();
}
if (kind === "diagnose") {
  give(has("NEVER") ? { outcome: "rewrite", why: "It was unclear.", body: "NEVER, but clearer", criteria } : { outcome: "rewrite", why: "It was unclear.", body: "Clearer now", criteria });
  end();
}
