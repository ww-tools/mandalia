// Stands in for GitHub's program in tests, with its real wording. It signs in after two seconds, and
// later while a test keeps /gh/hold there. /gh/orgs lists organizations, one a line. With /gh/rejected
// GitHub no longer takes the sign-in, and with /gh/offline it cannot be reached.
import { existsSync, readFileSync, writeFileSync } from "node:fs";

const args = process.argv.slice(2).join(" ");
const signedIn = `${process.env.GH_CONFIG_DIR}/signed-in`;
const fail = (words) => {
  console.error(words);
  process.exit(1);
};

if (args.startsWith("auth login")) {
  console.error("\n! First copy your one-time code: ABCD-1234\nOpen this URL to continue in your web browser: https://github.com/login/device");
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  await wait(2000);
  for (let i = 0; i < 600 && existsSync("/gh/hold"); i++) await wait(200);
  writeFileSync(signedIn, "");
  console.error("✓ Authentication complete.");
} else if (!existsSync(signedIn)) fail("You are not logged into any GitHub hosts. To log in, run: gh auth login");
else if (args.startsWith("api") && existsSync("/gh/offline")) fail("error connecting to api.github.com");
else if (args.startsWith("api") && existsSync("/gh/rejected")) fail("gh: Bad credentials (HTTP 401)");
else if (args.startsWith("api user/orgs")) process.stdout.write(existsSync("/gh/orgs") ? readFileSync("/gh/orgs", "utf8") : "");
else if (args.startsWith("api user")) console.log("test-person");
