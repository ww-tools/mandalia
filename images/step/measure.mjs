// Measures for a performance hunt: a command, or a page as it loads, several times over.
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const HELP = `node measure.mjs run [-n 7] -- <command> [args]    wall time and peak memory of a command
node measure.mjs page <url> [-n 5] [--cpu 4] [--network slow]    load of a page; --cpu slows the processor that many times`;

/** The middle value, and how far the values lie apart. */
export function spread(values) {
  const s = [...values].sort((a, b) => a - b);
  const median = s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2;
  const round = (n) => Math.round(n * 10) / 10;
  return { median: round(median), min: round(s[0]), max: round(s[s.length - 1]), runs: s.length };
}

/** Peak memory is that of the largest single process in MB, where GNU time is installed. */
function run(command, n) {
  const ms = [];
  const mb = [];
  const note = join(tmpdir(), `measure-${process.pid}`);
  for (let i = 0; i < n; i++) {
    const timed = existsSync("/usr/bin/time");
    const [program, ...args] = timed ? ["/usr/bin/time", "-f", "%M", "-o", note, ...command] : command;
    const start = process.hrtime.bigint();
    const done = spawnSync(program, args, { stdio: ["ignore", "ignore", "inherit"] });
    ms.push(Number(process.hrtime.bigint() - start) / 1e6);
    if (done.status !== 0) throw new Error(`${command.join(" ")} ended with ${done.status ?? done.signal}`);
    if (timed) mb.push(Number(readFileSync(note, "utf8").trim().split("\n").at(-1)) / 1024);
    rmSync(note, { force: true });
  }
  return { milliseconds: spread(ms), ...(mb.length ? { peak_mb: spread(mb) } : {}) };
}

async function page(url, n, cpu, network) {
  const { chromium } = await import("playwright-core");
  const browser = await chromium.launch();
  const seen = [];
  try {
    for (let i = 0; i < n; i++) {
      // A new context each time, so that nothing is kept from the load before.
      const context = await browser.newContext();
      const tab = await context.newPage();
      const cdp = await context.newCDPSession(tab);
      if (cpu > 1) await cdp.send("Emulation.setCPUThrottlingRate", { rate: cpu });
      if (network === "slow") await cdp.send("Network.emulateNetworkConditions", { offline: false, latency: 400, downloadThroughput: 50_000, uploadThroughput: 50_000 });
      let requests = 0;
      let bytes = 0;
      await cdp.send("Network.enable");
      cdp.on("Network.loadingFinished", (e) => {
        requests++;
        bytes += e.encodedDataLength;
      });
      const start = Date.now();
      // Not "networkidle": a page that keeps a stream open is never idle.
      await tab.goto(url, { waitUntil: "load", timeout: 120_000 });
      await tab.waitForTimeout(1000);
      const paint = await tab.evaluate(
        () =>
          new Promise((done) => {
            const first = performance.getEntriesByName("first-contentful-paint")[0]?.startTime ?? 0;
            new PerformanceObserver((l) => done({ first, largest: l.getEntries().at(-1).startTime })).observe({ type: "largest-contentful-paint", buffered: true });
            setTimeout(() => done({ first, largest: first }), 500);
          }),
      );
      const loaded = await tab.evaluate(() => performance.getEntriesByType("navigation")[0].loadEventEnd);
      seen.push({ ...paint, loaded, requests, kb: bytes / 1024, total: Date.now() - start });
      await context.close();
    }
  } finally {
    await browser.close();
  }
  const of = (key) => spread(seen.map((s) => s[key]));
  return { first_paint_ms: of("first"), largest_paint_ms: of("largest"), load_ms: of("loaded"), requests: of("requests"), kilobytes: of("kb") };
}

async function main([what, ...args]) {
  const flags = what === "run" ? args.slice(0, args.indexOf("--") + 1) : args;
  const flag = (name, usual) => (flags.includes(name) ? flags[flags.indexOf(name) + 1] : usual);
  if (what === "run" && args.includes("--") && args.at(-1) !== "--") return run(args.slice(args.indexOf("--") + 1), Number(flag("-n", 7)));
  if (what === "page" && args[0]) return page(args[0], Number(flag("-n", 5)), Number(flag("--cpu", 1)), flag("--network", ""));
  return null;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const result = await main(process.argv.slice(2));
  console.log(result ? JSON.stringify(result) : HELP);
}
