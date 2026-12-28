// @vitest-environment node
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { keeper } from "../mock/files.ts";

vi.mock("node:timers/promises", () => ({ setTimeout: (ms: number) => new Promise((done) => setTimeout(done, ms)) }));

const FILE = new URL("file:///dist/index.html");
const failure = (code: string) => Object.assign(new Error(code), { code });

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("a file is read once and kept", async () => {
  const read = vi.fn(async () => Buffer.from("page"));
  const file = keeper(read);
  expect(String(await file(FILE))).toBe("page");
  expect(String(await file(FILE))).toBe("page");
  expect(read).toHaveBeenCalledTimes(1);
});

test("a read that finds no memory is tried again", async () => {
  const read = vi
    .fn(async () => Buffer.from("page"))
    .mockRejectedValueOnce(failure("ENOMEM"))
    .mockRejectedValueOnce(failure("ENOMEM"));
  const got = keeper(read)(FILE);
  await vi.runAllTimersAsync();
  expect(String(await got)).toBe("page");
  expect(read).toHaveBeenCalledTimes(3);
});

test("a shortage that stays is shown after a few tries", async () => {
  const read = vi.fn(async (): Promise<Buffer> => Promise.reject(failure("ENOMEM")));
  const got = expect(keeper(read)(FILE)).rejects.toThrow("ENOMEM");
  await vi.runAllTimersAsync();
  await got;
  expect(read).toHaveBeenCalledTimes(5);
});

test("any other error shows at once", async () => {
  const read = vi.fn(async (): Promise<Buffer> => Promise.reject(failure("ENOENT")));
  await expect(keeper(read)(FILE)).rejects.toThrow("ENOENT");
  expect(read).toHaveBeenCalledTimes(1);
});
