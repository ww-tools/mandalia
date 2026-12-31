// The rules of vendor/petal/DESIGN.md on every screen listed in tests/design-pages.json. Add each new screen there.
import { test as base, expect } from "@playwright/test";
import { designTests } from "../../../vendor/petal/design/design.spec";
import addresses from "../design-pages.json" with { type: "json" };

// The checks choose a typeface and size as Petal remembers them. mandalia keeps the choice in its settings, which
// would go over that, so the same choice is put there.
const test = base.extend({
  page: async ({ page }, use) => {
    await page.request.post("/test/reset", { data: {} });
    const remember = page.addInitScript.bind(page);
    page.addInitScript = async (script, look) => {
      const { type, size } = JSON.parse(look as string) as { type: string; size: string };
      await page.request.post("/test/state", { data: { settings: { typefaces: type, text_size: size } } });
      return remember(script, look);
    };
    await use(page);
  },
});

// A page takes under 2 s here, but a release once ran past the usual 20 s while the computer built tickets beside it.
test.describe.configure({ timeout: 60_000 });
designTests({ test, expect }, addresses);
