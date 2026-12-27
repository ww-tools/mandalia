// The moving effects of the template, measured as they are seen: each one is stopped partway and looked at there,
// in a product made from the template. That a rule or a running animation exists proves nothing.
import { type ChildProcess, spawn } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readdirSync, rmSync, symlinkSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";

declare global {
  interface Window {
    /** Waits until something matching `want` moves, then stops every movement at `ms`. */
    hold(ms: number, want: string): Promise<void>;
    /** Brings every movement to its end. */
    letGo(): Promise<void>;
    /** Two frames later: whatever was going to move has started by then. */
    settled(): Promise<number>;
    y(element: Element | null): number;
    /** The digits of a number that are in sight: the ones that rolled away are still there, hidden. */
    digits(selector: string): string;
  }
}

const web = join(import.meta.dirname, "../..");
const template = join(web, "../template");
const servers: ChildProcess[] = [];
let dir = "";
/** A product as it comes from the template, and one whose only page shows the shared parts. */
let plain = "";
let parts = "";

const run = (command: string, args: string[], cwd: string): Promise<void> =>
  new Promise((resolve, reject) => {
    let said = "";
    const child = spawn(command, args, { cwd });
    child.stdout.on("data", (d) => (said += d));
    child.stderr.on("data", (d) => (said += d));
    child.on("exit", (code) => (code === 0 ? resolve() : reject(new Error(`${args.join(" ")} failed:\n${said}`))));
  });

const freePort = (): Promise<number> =>
  new Promise((resolve) => {
    const server = createServer().listen(0, () => {
      const address = server.address();
      server.close(() => resolve(typeof address === "object" && address ? address.port : 0));
    });
  });

/** Builds a copy of the template, with another App.tsx when one is given, and serves it. */
async function product(name: string, app?: string): Promise<string> {
  const copy = join(dir, name);
  cpSync(template, copy, { recursive: true, filter: (from) => !/[\\/](node_modules|dist)$/.test(from) });
  // A real directory with a link to each package: Vite writes in it, and the packages may be read-only.
  mkdirSync(join(copy, "node_modules"));
  for (const entry of readdirSync(join(web, "node_modules"))) {
    if (!entry.startsWith(".")) symlinkSync(join(web, "node_modules", entry), join(copy, "node_modules", entry), "junction");
  }
  if (app) cpSync(app, join(copy, "src/App.tsx"));
  await run(process.execPath, [join(web, "node_modules/vite/bin/vite.js"), "build"], copy);
  const port = await freePort();
  servers.push(spawn(process.execPath, ["server.js"], { cwd: copy, env: { ...process.env, PORT: String(port) }, stdio: "ignore" }));
  const url = `http://127.0.0.1:${port}`;
  await expect
    .poll(
      () =>
        fetch(`${url}/api/health`).then(
          (r) => r.ok,
          () => false,
        ),
      { timeout: 10_000 },
    )
    .toBe(true);
  return url;
}

test.beforeAll(async () => {
  test.setTimeout(120_000);
  dir = mkdtempSync(join(tmpdir(), "effects-"));
  [plain, parts] = await Promise.all([product("plain"), product("parts", join(import.meta.dirname, "effects/App.tsx"))]);
});
test.afterAll(() => {
  for (const server of servers) server.kill();
  if (dir) rmSync(dir, { recursive: true, force: true });
});

// The end of a Band gives only where the system has no such effect of its own, so the browser says it runs on Linux.
test.use({ userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36" });

let errors: string[] = [];
test.beforeEach(async ({ page }) => {
  errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(() => {
    const frame = (): Promise<number> => new Promise((resolve) => requestAnimationFrame(resolve));
    window.hold = async (ms, want) => {
      const until = performance.now() + 5000;
      for (;;) {
        const all = document.getAnimations();
        const wanted = all.some((animation) => {
          const effect = animation.effect as KeyframeEffect | null;
          if (want.startsWith("::")) return effect?.pseudoElement === want;
          return !effect?.pseudoElement && effect?.target?.matches(want);
        });
        if (wanted) {
          for (const animation of all) {
            animation.pause();
            animation.currentTime = ms;
          }
          return;
        }
        if (performance.now() > until) throw new Error(`nothing moved: ${want}`);
        await frame();
      }
    };
    window.letGo = async () => {
      for (const animation of document.getAnimations()) animation.finish();
      await frame();
      await frame();
    };
    window.settled = async () => {
      await frame();
      await frame();
      return document.getAnimations().length;
    };
    window.y = (element) => (element ? new DOMMatrix(getComputedStyle(element).transform).m42 : Number.NaN);
    window.digits = (selector) => [...document.querySelectorAll(`${selector} .roll-place > :not([data-old])`)].map((digit) => digit.textContent).join("");
  });
});

const show = (page: Page, view: string) => page.goto(`${parts}/?show=${view}`);
const press = (page: Page, name: string) =>
  page.evaluate((name) => [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === name)?.click(), name);

/** The colour of the page's ground as the style has it now. */
const ground = (page: Page) => page.evaluate(() => (getComputedStyle(document.documentElement).backgroundColor.match(/\d+/g) ?? []).map(Number).slice(0, 3));

/** The colours of the screen near the left and the right edge, where nothing but the ground is. */
async function edges(page: Page): Promise<{ left: number[]; right: number[] }> {
  const shot = (await page.screenshot()).toString("base64");
  const reader = await page.context().newPage();
  const seen = await reader.evaluate(async (shot) => {
    const picture = await createImageBitmap(await (await fetch(`data:image/png;base64,${shot}`)).blob());
    const canvas = new OffscreenCanvas(picture.width, picture.height);
    const pen = canvas.getContext("2d");
    pen?.drawImage(picture, 0, 0);
    const at = (x: number): number[] => [...(pen?.getImageData(x, picture.height - 60, 1, 1).data ?? [])].slice(0, 3);
    return { left: at(12), right: at(picture.width - 12) };
  }, shot);
  await reader.close();
  return seen;
}

/** A third of the way through the wipe the left of the page is lamplight and the right still day; then all is lamplight. */
async function wipes(page: Page, how: string, change: () => Promise<unknown>): Promise<void> {
  await expect.poll(() => page.evaluate(() => document.documentElement.dataset.light)).toBe("day");
  const day = await ground(page);
  const held = page.evaluate(() => window.hold(80, "::view-transition-new(root)"));
  await change();
  await held;
  const lamplight = await ground(page);
  expect(lamplight, how).not.toEqual(day);
  const clip = await page.evaluate(() => getComputedStyle(document.documentElement, "::view-transition-new(root)").clipPath);
  const partway = await edges(page);
  expect(partway, `${how}, 80 ms into the wipe (clip ${clip})`).toEqual({ left: lamplight, right: day });
  await page.evaluate(() => window.letGo());
  expect(await edges(page), `${how}, after the wipe`).toEqual({ left: lamplight, right: lamplight });
  expect(await page.evaluate(() => document.documentElement.dataset.light)).toBe("lamplight");
}

test("every shared effect is seen partway and ends in place", async ({ page }) => {
  test.setTimeout(90_000);

  await test.step("day to lamplight wipes across, in a product that uses no shared part", async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.goto(plain);
    await wipes(page, "the computer's light changes", () => page.emulateMedia({ colorScheme: "dark" }));
    await page.emulateMedia({ colorScheme: "light" });
    await page.evaluate(() => window.letGo());
  });

  await test.step("a product's own switch wipes too, and quick switching ends in the right light", async () => {
    await show(page, "light");
    await wipes(page, "shine()", () => press(page, "Lamplight"));
    for (const name of ["Day", "Lamplight", "Day", "Lamplight"]) await press(page, name);
    await expect.poll(() => page.evaluate(() => document.getAnimations().length)).toBe(0);
    expect(await page.evaluate(() => document.documentElement.dataset.light)).toBe("lamplight");
    const lamplight = await ground(page);
    expect(await edges(page)).toEqual({ left: lamplight, right: lamplight });
  });

  await test.step("a changed digit rolls up for more and down for less, and a count pulses only when it goes up", async () => {
    await show(page, "numbers");
    const roll = (name: string) =>
      page.evaluate(async (name) => {
        [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === name)?.click();
        await window.hold(60, "#number [data-new]");
        const old = document.querySelector("#number [data-old]");
        const partway = {
          comes: window.y(document.querySelector("#number [data-new]")),
          goes: window.y(old),
          oldSeen: old && getComputedStyle(old).visibility,
          count: Number.parseFloat(getComputedStyle(document.querySelector(".count") as Element).scale) || 1,
        };
        await window.letGo();
        return {
          ...partway,
          rest: window.y(document.querySelector("#number [data-new]")),
          text: window.digits("#number"),
        };
      }, name);
    const more = await roll("More");
    expect(more.comes, "the new digit comes from below").toBeGreaterThan(2);
    expect(more.goes, "the old digit leaves upwards").toBeLessThan(-2);
    expect(more.oldSeen).toBe("visible");
    expect(more.count, "the count is larger partway").toBeGreaterThan(1.05);
    expect([more.rest, more.text]).toEqual([0, "6"]);
    const less = await roll("Less");
    expect(less.comes, "the new digit comes from above").toBeLessThan(-2);
    expect(less.goes, "the old digit leaves downwards").toBeGreaterThan(2);
    expect(less.count, "no pulse when it goes down").toBe(1);
    expect([less.rest, less.text]).toEqual([0, "5"]);
    // Nested corners: outer radius = inner radius + padding.
    const corners = await page.evaluate(() => {
      const nest = document.querySelector(".nest") as Element;
      const px = (element: Element, what: "borderRadius" | "padding") => Number.parseFloat(getComputedStyle(element)[what]);
      return { outer: px(nest, "borderRadius"), inner: px(nest.firstElementChild as Element, "borderRadius"), padding: px(nest, "padding") };
    });
    expect(corners.outer).toBe(corners.inner + corners.padding);
    expect(corners.padding).toBeGreaterThan(0);
  });

  await test.step("a checked result appears letter by letter", async () => {
    await show(page, "result");
    await expect(page.locator(".reveal")).toHaveText("Checking your answer");
    const letters = await page.evaluate(async () => {
      [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Check")?.click();
      await window.hold(60, "[data-letter]");
      return [...document.querySelectorAll("[data-letter]")].map((letter) => Number(getComputedStyle(letter).opacity));
    });
    expect(letters.length).toBe("Right,welldone".length);
    expect(letters[0], "the first letter is nearly there").toBeGreaterThan(0.5);
    expect(letters.at(-1), "the last letter is not yet seen").toBe(0);
    expect(letters, "each letter is no further than the one before").toEqual([...letters].sort((a, b) => b - a));
    await page.evaluate(() => window.letGo());
    // Then it is plain text again.
    await expect(page.locator(".reveal [data-letter]")).toHaveCount(0);
    await expect(page.locator(".reveal")).toHaveText("Right, well done");
  });

  await test.step("a card grows into its page and shrinks back", async () => {
    await show(page, "cards");
    const size = (selector: string) =>
      page.evaluate((selector) => {
        const box = (document.querySelector(selector) as Element).getBoundingClientRect();
        return { width: box.width, height: box.height };
      }, selector);
    const between = (selector: string) =>
      page.evaluate(async (selector) => {
        (document.querySelector(selector) as HTMLElement).click();
        await window.hold(110, "::view-transition-group(grows)");
        const group = getComputedStyle(document.documentElement, "::view-transition-group(grows)");
        const partway = { width: Number.parseFloat(group.width), height: Number.parseFloat(group.height) };
        await window.letGo();
        return partway;
      }, selector);
    const card = await size('[data-card="Soup"]');
    const growing = await between('[data-card="Soup"]');
    const opened = await size(".opened");
    for (const side of ["width", "height"] as const) {
      expect(opened[side], side).toBeGreaterThan(card[side] + 40);
      expect(growing[side], `${side} while it grows`).toBeGreaterThan(card[side] + 10);
      expect(growing[side], `${side} while it grows`).toBeLessThan(opened[side] - 10);
    }
    await expect(page.locator(".opened h2")).toHaveText("Soup");
    await expect(page.locator(".opened h2")).toBeFocused();
    expect(new URL(page.url()).searchParams.get("recipe")).toBe("Soup");
    const shrinking = await between(".opened .head button");
    for (const side of ["width", "height"] as const) {
      expect(shrinking[side], `${side} while it shrinks`).toBeGreaterThan(card[side] + 10);
      expect(shrinking[side], `${side} while it shrinks`).toBeLessThan(opened[side] - 10);
    }
    await expect(page.locator(".opened")).toHaveCount(0);
    await expect(page.locator('[data-card="Soup"]')).toBeFocused();
    expect(await size('[data-card="Soup"]')).toEqual(card);
  });

  await test.step("a first view comes in from top to bottom, once", async () => {
    await show(page, "view");
    const parts = await page.evaluate(async () => {
      document.querySelector<HTMLElement>("#view button")?.click();
      await window.hold(60, "#view .stack > p");
      return [...document.querySelectorAll("#view .stack > p")].map((part) => Number(getComputedStyle(part).opacity));
    });
    expect(parts.length).toBe(7);
    expect(parts[0], "the first part is nearly there").toBeGreaterThan(0.3);
    expect(parts[0]).toBeLessThan(1);
    expect(parts[5], "a late part is not yet seen").toBe(0);
    await page.evaluate(() => window.letGo());
    await page.reload();
    const again = await page.evaluate(async () => {
      document.querySelector<HTMLElement>("#view button")?.click();
      const moving = await window.settled();
      return { moving, seen: [...document.querySelectorAll("#view .stack > p")].map((part) => Number(getComputedStyle(part).opacity)) };
    });
    expect(again, "the second visit").toEqual({ moving: 0, seen: Array(7).fill(1) });
  });

  await test.step("avatars fan out", async () => {
    await show(page, "people");
    const spread = () =>
      page.evaluate(() => {
        const circles = [...document.querySelectorAll(".avatars li")].map((circle) => circle.getBoundingClientRect());
        return (circles.at(-1)?.right ?? 0) - (circles[0]?.left ?? 0);
      });
    const closed = await spread();
    const held = page.evaluate(() => window.hold(90, ".avatars li"));
    await page.hover(".avatars ul");
    await held;
    const partway = await spread();
    await page.evaluate(() => window.letGo());
    const fanned = await spread();
    expect(fanned).toBe(closed + 3 * 20);
    expect(partway, "partway they are moving apart").toBeGreaterThan(closed + 5);
    expect(partway).toBeLessThan(fanned - 5);
    await expect(page.locator(".avatars-names")).toHaveText(/Ada Lovelace|Grace Hopper|Alan Turing|Edsger Dijkstra/);
  });

  await test.step("the carousel's neighbours are smaller than the middle one", async () => {
    await show(page, "slides");
    const widths = () =>
      page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>(".slide")].map((slide) => Math.round((slide.getBoundingClientRect().width / slide.offsetWidth) * 100) / 100),
      );
    expect((await widths()).slice(0, 2)).toEqual([1, 0.84]);
    await press(page, "Next");
    await page.evaluate(() => window.hold(100, ".slide"));
    const [leaving = 0, coming = 0] = await widths();
    for (const size of [leaving, coming]) {
      expect(size, "partway between a neighbour's size and the middle one's").toBeGreaterThan(0.86);
      expect(size).toBeLessThan(0.98);
    }
    await page.evaluate(() => window.letGo());
    expect(await widths()).toEqual([0.84, 1, 0.84]);
    await expect(page.locator(".slide.middle")).toHaveText("Soup");
    await expect(page.locator(".carousel-controls p")).toContainText("2 of 3");
  });

  await test.step("the end of a Band gives and springs back", async () => {
    await show(page, "band");
    await page.locator(".band").hover();
    await page.evaluate(() => {
      const band = document.querySelector(".band") as Element;
      band.scrollTop = band.scrollHeight;
    });
    await page.evaluate(() => window.settled());
    const seen = page.evaluate(async () => {
      const content = document.querySelector(".band-hold > div") as HTMLElement;
      const pulled = await new Promise<number>((resolve) => {
        new MutationObserver((_, watch) => {
          watch.disconnect();
          resolve(window.y(content));
        }).observe(content, { attributes: true, attributeFilter: ["style"] });
      });
      await window.hold(100, ".band-hold > div");
      const returning = window.y(content);
      await window.letGo();
      return { pulled, returning, rest: window.y(content) };
    });
    await page.mouse.wheel(0, 240);
    const { pulled, returning, rest } = await seen;
    expect(pulled, "pulled past its end").toBeLessThan(-20);
    expect(pulled, "but never far").toBeGreaterThanOrEqual(-48);
    expect(returning, "on its way back").toBeLessThan(-1);
    expect(returning).toBeGreaterThan(pulled + 1);
    expect(rest).toBe(0);
    // 200 counts with hidden words in them do not make the page longer than the screen.
    expect(await page.evaluate(() => document.documentElement.scrollHeight <= innerHeight)).toBe(true);
  });

  expect(errors).toEqual([]);
});

test("with reduced motion no shared effect moves and each still works", async ({ page }) => {
  test.setTimeout(90_000);
  await page.emulateMedia({ reducedMotion: "reduce", colorScheme: "light" });
  /** Nothing moves after what was just done. */
  const still = async (what: string) => expect(await page.evaluate(() => window.settled()), what).toBe(0);

  await test.step("the light changes at once", async () => {
    await page.goto(plain);
    const day = await ground(page);
    await page.emulateMedia({ reducedMotion: "reduce", colorScheme: "dark" });
    await still("the computer's light changes");
    const lamplight = await ground(page);
    expect(lamplight).not.toEqual(day);
    expect(await edges(page)).toEqual({ left: lamplight, right: lamplight });
    await page.emulateMedia({ reducedMotion: "reduce", colorScheme: "light" });
    await show(page, "light");
    expect(await edges(page)).toEqual({ left: day, right: day });
    await press(page, "Lamplight");
    await still("shine()");
    expect(await edges(page)).toEqual({ left: lamplight, right: lamplight });
  });

  await test.step("a number and a count change at once", async () => {
    await show(page, "numbers");
    for (const [name, value] of [
      ["More", "6"],
      ["More", "7"],
      ["Less", "6"],
    ] as const) {
      await press(page, name);
      await still(name);
      const seen = await page.evaluate(() => ({
        number: window.digits("#number"),
        shifted: window.y(document.querySelector("#number [data-new]")),
        old: [...document.querySelectorAll("[data-old]")].map((old) => getComputedStyle(old).visibility),
        count: window.digits(".count"),
        scale: getComputedStyle(document.querySelector(".count") as Element).scale,
      }));
      expect(seen).toEqual({ number: value, shifted: 0, old: ["hidden", "hidden"], count: value, scale: "none" });
    }
  });

  await test.step("a checked result stands there at once", async () => {
    await show(page, "result");
    await press(page, "Check");
    await still("the result");
    await expect(page.locator(".reveal")).toHaveText("Right, well done");
    await expect(page.locator(".reveal [data-letter]")).toHaveCount(0);
  });

  await test.step("a card opens and closes at once", async () => {
    await show(page, "cards");
    await page.evaluate(() => document.querySelector<HTMLElement>('[data-card="Soup"]')?.click());
    await still("opening");
    await expect(page.locator(".opened h2")).toHaveText("Soup");
    await expect(page.locator(".opened h2")).toBeFocused();
    await expect(page.locator(".opened")).toContainText("Step 8 of Soup");
    await page.evaluate(() => document.querySelector<HTMLElement>(".opened .head button")?.click());
    await expect(page.locator(".opened")).toHaveCount(0);
    await still("closing");
    await expect(page.locator('[data-card="Soup"]')).toBeFocused();
    await expect(page.locator(".card")).toHaveCount(3);
  });

  await test.step("a first view stands there at once", async () => {
    await show(page, "view");
    await press(page, "Show the view");
    await still("the first view");
    expect(
      await page.evaluate(() => [...document.querySelectorAll("#view .stack > p")].map((part) => `${getComputedStyle(part).opacity} ${window.y(part)}`)),
    ).toEqual(Array(7).fill("1 0"));
  });

  await test.step("avatars are apart at once and tell their names", async () => {
    await show(page, "people");
    await page.hover(".avatars ul");
    await expect(page.locator(".avatars.fanned")).toHaveCount(1);
    await still("the avatars");
    const circles = await page.evaluate(() => [...document.querySelectorAll(".avatars li")].map((circle) => circle.getBoundingClientRect().left));
    expect(circles.map((left) => left - (circles[0] ?? 0))).toEqual([0, 44, 88, 132]);
    await expect(page.locator(".avatars-names")).toHaveText(/Ada Lovelace|Grace Hopper|Alan Turing|Edsger Dijkstra/);
  });

  await test.step("the next slide is there at once", async () => {
    await show(page, "slides");
    await press(page, "Next");
    await still("the carousel");
    expect(
      await page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>(".slide")].map((slide) => Math.round((slide.getBoundingClientRect().width / slide.offsetWidth) * 100) / 100),
      ),
    ).toEqual([0.84, 1, 0.84]);
    await expect(page.locator(".slide.middle")).toHaveText("Soup");
    await expect(page.locator(".carousel-controls p")).toContainText("2 of 3");
  });

  await test.step("the end of a Band stays where it is, and the Band still scrolls", async () => {
    await show(page, "band");
    await page.locator(".band").hover();
    await page.mouse.wheel(0, 200);
    await expect.poll(() => page.evaluate(() => document.querySelector(".band")?.scrollTop)).toBeGreaterThan(100);
    await page.evaluate(() => {
      const band = document.querySelector(".band") as Element;
      band.scrollTop = band.scrollHeight;
    });
    await page.evaluate(() => window.settled());
    const pulled = page.evaluate(
      () =>
        new Promise<boolean>((resolve) => {
          const content = document.querySelector(".band-hold > div") as HTMLElement;
          let changed = false;
          new MutationObserver(() => {
            changed = true;
          }).observe(content, { attributes: true, attributeFilter: ["style"] });
          // Longer than the rest after which a pulled end springs back.
          document.querySelector(".band")?.addEventListener("wheel", () => setTimeout(() => resolve(changed || window.y(content) !== 0), 200));
        }),
    );
    await page.mouse.wheel(0, 240);
    expect(await pulled, "the end was pulled").toBe(false);
    await still("the band");
  });

  expect(errors).toEqual([]);
});
