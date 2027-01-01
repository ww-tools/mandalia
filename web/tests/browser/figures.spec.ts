// The rule that a changing number does not jiggle, measured in mandalia's own pages.
import { expect, test } from "@playwright/test";
// Not the library's index: that brings its style sheets, which a test cannot load.
import { lookChoices } from "../../node_modules/petal/ui/look.js";

test("every digit of a changing number is equally wide in mandalia's own typefaces", async ({ page, request }) => {
  await request.post("/test/reset", { data: {} });
  // The computer chooses the font of "System".
  for (const typefaces of Object.keys(lookChoices.type).filter((type) => type !== "system")) {
    await request.post("/test/state", { data: { settings: { typefaces } } });
    await page.goto("/");
    await expect(page.locator("html")).toHaveAttribute("data-type", typefaces);
    const measured = await page.evaluate(async () => {
      const widths: Record<string, number[]> = {};
      let family = "";
      for (const [weight, tag] of [
        ["400", "span"],
        ["700", "b"],
      ] as const) {
        const element = document.body.appendChild(document.createElement(tag));
        element.className = "figures";
        element.style.cssText = `font-weight: ${weight}; white-space: nowrap; overflow-wrap: normal`;
        family = getComputedStyle(element).fontFamily;
        await document.fonts.load(`${weight} 16px ${family}`, "0123456789");
        widths[weight] = [..."0123456789"].map((digit) => {
          element.textContent = digit.repeat(100);
          return Math.round(element.getBoundingClientRect().width) / 100;
        });
        element.remove();
      }
      const even = [...document.fonts].filter((face) => face.family.includes("Even Sans") && face.status === "loaded");
      return { widths, family, even: even.map((face) => face.weight).sort() };
    });
    for (const [weight, widths] of Object.entries(measured.widths)) {
      expect(widths[0], `${typefaces} ${weight}`).toBeGreaterThan(5);
      expect(new Set(widths).size, `${typefaces} ${weight}: ${widths.join(" ")}`).toBe(1);
    }
    if (typefaces === "averia") expect(measured.even, "Even Sans is loaded").toEqual(["400", "700"]);
    else expect(measured.family, typefaces).not.toContain("Even Sans");
  }
  await request.post("/test/reset", { data: {} });
});
