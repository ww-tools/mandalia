// Stands in for Cloudflare's program in tests, with its real wording. It signs in after two seconds, and
// later while a test keeps /pub/hold there.
import { existsSync, writeFileSync } from "node:fs";

const args = process.argv.slice(2).join(" ");
const signedIn = "/pub/signed-in";
if (args.startsWith("whoami")) process.exit(existsSync(signedIn) ? 0 : 1);
if (args.startsWith("login")) {
  console.log("To authorize Wrangler, please visit:\n\n  https://dash.cloudflare.com/oauth2/device/verify\n\nand enter the code:\n\n  niaL9h9k\n\nYou have 5 minutes to approve this request.");
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  await wait(2000);
  for (let i = 0; i < 600 && existsSync("/pub/hold"); i++) await wait(200);
  writeFileSync(signedIn, "");
}
if (args.startsWith("pages project create") && existsSync("/pub/made")) {
  console.error("A project with this name already exists.");
  process.exit(1);
}
if (args.startsWith("pages project create")) writeFileSync("/pub/made", "");
if (args.startsWith("pages deploy")) {
  if (!existsSync("/site/index.html")) process.exit(1);
  console.log("Deployment complete! Take a peek over at https://1a2b3c4d.test-site.pages.dev");
}
