// A stand-in for Tailscale, for tests. Without arguments it is the program that keeps running in its
// container; after "cli" it answers as the `tailscale` command does. What it keeps is in /tmp: whoever
// tests signs in by making /tmp/signed-in.
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";

const [cli, ...args] = process.argv.slice(2);
const SERVED = "/tmp/served.json";
const HOST = "mandalia.tail1234.ts.net";
const served = () => (existsSync(SERVED) ? JSON.parse(readFileSync(SERVED, "utf8")) : {});
const keep = (ports) => writeFileSync(SERVED, JSON.stringify(ports));
const say = (value) => process.stdout.write(JSON.stringify(value));

if (cli !== "cli") {
  setInterval(() => {}, 60_000);
} else if (args[0] === "status") {
  say(
    existsSync("/tmp/signed-in")
      ? { BackendState: "Running", Self: { DNSName: `${HOST}.`, UserID: 1, Online: true }, User: { 1: { LoginName: "test-person@example.com" } }, CertDomains: [HOST] }
      : { BackendState: "NeedsLogin", AuthURL: existsSync("/tmp/asked") ? "https://login.tailscale.com/a/0123456789" : "" },
  );
} else if (args[0] === "up") {
  writeFileSync("/tmp/asked", "");
  process.exitCode = 1;
} else if (args[0] === "logout") {
  rmSync("/tmp/signed-in", { force: true });
} else if (args[1] === "status") {
  const ports = served();
  say({ TCP: Object.fromEntries(Object.keys(ports).map((p) => [p, { HTTPS: true }])), Web: Object.fromEntries(Object.entries(ports).map(([p, to]) => [`${HOST}:${p}`, to])) });
} else if (args[1] === "reset") {
  keep({});
} else {
  const port = args.find((a) => a.startsWith("--https=")).slice("--https=".length);
  const ports = served();
  if (args.at(-1) === "off") delete ports[port];
  else ports[port] = args.at(-1);
  keep(ports);
}
