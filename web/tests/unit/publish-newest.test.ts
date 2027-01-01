// @vitest-environment node
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { expect, test } from "vitest";

const publish = join(import.meta.dirname, "../../../images/step/publish.mjs");

test("the look for newer numbers keeps GitHub's checksum of each packed file", () => {
  const sum = "ab".repeat(32);
  const assets = [
    { name: "petal-0.2.0.tgz", digest: `sha256:${sum}` },
    { name: "petal-0.2.0.tgz.sha256", digest: `sha256:${sum}` },
  ];
  // GitHub, answering for one repository and not for the other.
  const github = `globalThis.fetch = async (url) => ({ ok: url.includes("/ww/petal/"), json: async () => (${JSON.stringify({ tag_name: "v0.2.0", assets })}) });`;
  const known = { "ww/kit": { number: "1.0.0", files: {} } };
  const load = `data:text/javascript,${encodeURIComponent(github)}`;
  const said = execFileSync(process.execPath, ["--import", load, publish, "newest", JSON.stringify(known), "ww/petal", "ww/kit"], { encoding: "utf8" });
  expect(JSON.parse(said)).toEqual({ ...known, "ww/petal": { number: "0.2.0", files: { "petal-0.2.0.tgz": sum } } });
});
