import { type APIRequestContext, expect, type Page, test } from "@playwright/test";

const changes = async (request: APIRequestContext): Promise<unknown> => (await request.get("/test/seen")).json();
/** Only this part: "Remove this product", further down the page, rightly speaks of deleting. */
const libraries = (page: Page) => page.locator(".setting", { has: page.getByRole("heading", { name: "Libraries", exact: true }) });

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("publishing a library is confirmed in a dialog that says what becomes public", async ({ page, request }) => {
  await page.goto("/products/BOOK/how-it-runs");
  const part = libraries(page);
  const open = part.getByRole("button", { name: "Publish it for everyone" });
  const dialog = page.getByRole("dialog", { name: "Publish it for everyone?" });

  // The button is pressed, by mouse and by keyboard, as any other: it is not held, and nothing here speaks of deleting.
  await expect(open).toBeVisible();
  await expect(part).not.toContainText(/to delete/i);
  await open.click();
  await expect(dialog).toBeVisible();
  await expect(part).not.toContainText(/delet/i);
  // Both ways, each with what becomes public. The one that shows less is chosen.
  await expect(dialog.getByRole("radio", { name: "Only the package" })).toBeChecked();
  await expect(dialog).toContainText("The whole product: its repository on GitHub becomes public, with all its code and its whole history.");
  await expect(dialog).toContainText("Only the package: a new public repository, named after the package");
  await expect(dialog).toContainText("The product's repository stays private.");
  await expect(dialog).toContainText("Anyone can read and copy what is public");
  await expect(dialog).toContainText("every new version is put there by itself");
  await expect(dialog).toContainText("first searches the packed file for keys and personal data");
  await dialog.getByRole("radio", { name: "The whole product" }).check();
  await expect(dialog).toContainText("first searches the product and its history for keys and personal data");

  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toBeHidden();
  await open.focus();
  await page.keyboard.press("Enter");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(open).toBeVisible();
  expect(await changes(request)).toEqual([]);

  await open.click();
  await dialog.getByRole("radio", { name: "The whole product" }).check();
  await dialog.getByRole("button", { name: "Publish it", exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(part.getByRole("button", { name: "Stop publishing" })).toBeVisible();
  await expect(part.getByRole("link", { name: "github.com/wren/book-club-votes/releases" })).toBeVisible();
  await expect(part.getByText("Newest version: 0.2.1.")).toBeVisible();
  await expect(part).not.toContainText(/delet/i);
  expect(await changes(request)).toEqual([{ method: "PATCH", path: "/products/BOOK", body: { publish_package: true, package_only: false } }]);
});

test("a library whose repository became public is not said to have a private copy, also after publishing stops", async ({ page, request }) => {
  await page.goto("/products/BOOK/how-it-runs");
  const on = page.locator(".setting", { has: page.getByRole("heading", { name: "On GitHub" }) });
  const part = libraries(page);
  await expect(on.getByRole("radio", { name: "Keep a private copy on GitHub" })).toBeChecked();
  await expect(on.getByText("It is public")).toHaveCount(0);

  await request.patch("/api/v1/products/BOOK", { data: { publish_package: true } });
  await page.reload();
  await expect(part.getByRole("button", { name: "Stop publishing" })).toBeVisible();
  await expect(on.getByRole("radio", { name: "Keep a copy on GitHub", exact: true })).toBeChecked();
  await expect(on.getByText("It is public: anyone can read and copy it.")).toBeVisible();
  await expect(on).not.toContainText(/private copy/i);

  // The repository stays public when no new versions are sent.
  await part.getByRole("button", { name: "Stop publishing" }).click();
  await expect(part.getByText("What is there stays public.")).toBeVisible();
  await expect(on.getByRole("radio", { name: "Keep a copy on GitHub", exact: true })).toBeChecked();
  await expect(on).not.toContainText(/private copy/i);

  // Another product is as before.
  await page.goto("/products/PDF/how-it-runs");
  await expect(page.getByRole("radio", { name: "Keep a private copy on GitHub" })).toBeChecked();
});

test("On GitHub says what GitHub says, whatever was published", async ({ page, request }) => {
  await page.goto("/products/PDF/how-it-runs");
  const on = page.locator(".setting", { has: page.getByRole("heading", { name: "On GitHub" }) });
  await expect(on.getByRole("radio", { name: "Keep a private copy on GitHub" })).toBeChecked();

  // Made public by hand on GitHub: no package, and the copy switched off too.
  await request.post("/test/github-public", { data: { key: "PDF", public: true } });
  await request.patch("/api/v1/products/PDF", { data: { github: false } });
  await expect(on.getByText("It is public: anyone can read and copy it.")).toBeVisible();
  await expect(on.getByRole("radio", { name: "Keep a copy on GitHub", exact: true })).toBeVisible();
  await expect(on).not.toContainText(/private copy/i);

  // And private again.
  await request.post("/test/github-public", { data: { key: "PDF", public: false } });
  await expect(on.getByRole("radio", { name: "Keep a private copy on GitHub" })).toBeVisible();
  await expect(on.getByText("It is public")).toHaveCount(0);
});

test("the Libraries part says of the product's repository what GitHub says", async ({ page, request }) => {
  const github = (isPublic: boolean) => request.post("/test/github-public", { data: { key: "BOOK", public: isPublic } });
  const part = libraries(page);
  const open = part.getByRole("button", { name: "Publish it for everyone" });
  const dialog = page.getByRole("dialog", { name: "Publish it for everyone?" });
  await page.goto("/products/BOOK/how-it-runs");

  // Public although nothing was published: made so by hand, or every version was refused.
  await github(true);
  await expect(page.getByText("It is public: anyone can read and copy it.")).toBeVisible();
  await open.click();
  await expect(dialog.getByRole("radio", { name: "The whole product" })).toBeChecked();
  await expect(dialog).toContainText("its repository on GitHub is public already, with all its code");
  await dialog.getByRole("radio", { name: "Only the package" }).check();
  await expect(dialog).toContainText("The product's repository is public already and stays so.");
  await expect(dialog).not.toContainText("stays private");
  await dialog.getByRole("button", { name: "Publish it", exact: true }).click();
  await expect(part).toContainText("Only the package is put out. The product's repository is public from before.");
  await expect(part).not.toContainText("stays private");

  // Published whole, then made private on GitHub by hand.
  await part.getByRole("button", { name: "Stop publishing" }).click();
  await open.click();
  await dialog.getByRole("radio", { name: "The whole product" }).check();
  await dialog.getByRole("button", { name: "Publish it", exact: true }).click();
  await expect(part).toContainText("The whole product is public, with its history.");
  await github(false);
  await expect(part).toContainText("The product's repository is not public on GitHub at the moment.");
  await part.getByRole("button", { name: "Stop publishing" }).click();
  await expect(part).toContainText("No new versions are sent.");
  await expect(part).not.toContainText("What is there stays public.");
  await open.click();
  await expect(dialog.getByRole("radio", { name: "Only the package" })).toBeChecked();
  await expect(dialog).toContainText("The product's repository stays private.");
});

test("publishing only the package keeps the product private, and switching asks again", async ({ page }) => {
  await page.goto("/products/BOOK/how-it-runs");
  const on = page.locator(".setting", { has: page.getByRole("heading", { name: "On GitHub" }) });
  const part = libraries(page);
  const open = part.getByRole("button", { name: "Publish it for everyone" });
  const dialog = page.getByRole("dialog", { name: "Publish it for everyone?" });
  await open.click();
  await dialog.getByRole("button", { name: "Publish it", exact: true }).click();
  await expect(part).toContainText("Only the package is public. The product's repository stays private.");
  await expect(part.getByRole("link", { name: "github.com/wren/book-club-cards/releases" })).toBeVisible();
  await expect(on.getByRole("radio", { name: "Keep a private copy on GitHub" })).toBeChecked();
  await expect(on.getByText("It is public")).toHaveCount(0);

  // The version that is out already is spoken of only for the way it is not published in.
  await part.getByRole("button", { name: "Stop publishing" }).click();
  await open.click();
  await expect(dialog).not.toContainText("is published already");
  await dialog.getByRole("radio", { name: "The whole product" }).check();
  await expect(dialog).toContainText("Version 0.2.1 is published already. It stays where it is, and is put in the new place too, right away.");
  await dialog.getByRole("button", { name: "Publish it", exact: true }).click();
  await expect(part).toContainText("The whole product is public, with its history.");
  await expect(on.getByText("It is public: anyone can read and copy it.")).toBeVisible();

  // Public from before: that way is offered first, and the other does not promise privacy.
  await part.getByRole("button", { name: "Stop publishing" }).click();
  await open.click();
  await expect(dialog.getByRole("radio", { name: "The whole product" })).toBeChecked();
  await expect(dialog).toContainText("The product's repository is public already and stays so.");
});

test("a harmless find in a library's history can be said to be fine, one at a time", async ({ page, request }) => {
  const found = [
    { kind: "an email address", file: "LICENSE", ids: ["a", "b"] },
    { kind: "a GitHub token", file: null, ids: ["c"] },
  ];
  const pack = {
    publish: true,
    only: false,
    open: false,
    url: null,
    newest: "0.2.1",
    published: null,
    note: "Its history has an email address in LICENSE, so nothing was made public.",
    found,
  };
  const none = { shares: true, uses: [], used_by: [], own: [], products: [], packages: [] };
  await request.post("/test/detail", { data: { key: "BOOK", part: { libraries: { ...none, package: pack } } } });
  await page.goto("/products/BOOK/how-it-runs");
  const part = libraries(page);
  const list = part.getByRole("list", { name: "What was found" });
  await expect(list.getByRole("listitem")).toHaveText([
    "An email address in LICENSE (2 places)That is fine",
    "A GitHub key in the notes on its changesThat is fine",
  ]);

  await list.getByRole("button", { name: "That is fine: an email address in LICENSE" }).click();
  await expect(list.getByRole("listitem")).toHaveCount(1);
  await page.reload();
  await expect(list.getByRole("listitem")).toHaveCount(1);
  await expect(part).toContainText("so nothing was made public");

  await list.getByRole("button", { name: /That is fine/ }).click();
  await expect(list).toHaveCount(0);
  await expect(part).not.toContainText("so nothing was made public");
});

test("after a change of way the page goes on naming where the published version is", async ({ page, request }) => {
  // What the engine says between the yes and the sending, which waits while the copy on GitHub is held back.
  const say = (pack: object) =>
    page.route("**/api/v1/products/BOOK", async (route) => {
      const answer = await route.fetch();
      const body = await answer.json();
      await route.fulfill({ response: answer, json: { ...body, libraries: { ...body.libraries, package: pack } } });
    });
  const part = libraries(page);
  const shown = { publish: true, newest: "0.2.1", published: "0.2.1", note: null, found: [] };
  await say({ ...shown, only: false, open: false, url: "https://github.com/wren/book-club-cards/releases" });
  await page.goto("/products/BOOK/how-it-runs");
  await expect(part.getByRole("link", { name: "github.com/wren/book-club-cards/releases" })).toBeVisible();
  await expect(part).not.toContainText("Nothing is published yet");
  await expect(part).toContainText(
    "The whole product becomes public, with its history, once its copy on GitHub is up to date. Version 0.2.1 is then put there too.",
  );

  await page.unrouteAll();
  await request.post("/test/github-public", { data: { key: "BOOK", public: true } });
  await say({ ...shown, only: true, open: true, url: "https://github.com/wren/book-club-votes/releases" });
  await page.reload();
  await expect(part.getByRole("link", { name: "github.com/wren/book-club-votes/releases" })).toBeVisible();
  await expect(part).not.toContainText("Nothing is published yet");
  await expect(part).toContainText("Only the package is put out. The product's repository is public from before.");
});

test("a product whose copy is held back can still publish only the package", async ({ page, request }) => {
  const { products } = await (await request.get("/api/v1/state")).json();
  const held = (p: { key: string }) => (p.key === "BOOK" ? { ...p, github_url: null, github_sent_at: null } : p);
  await request.post("/test/state", { data: { products: products.map(held) } });
  await page.goto("/products/BOOK/how-it-runs");
  const part = libraries(page);
  await part.getByRole("button", { name: "Publish it for everyone" }).click();
  await page.getByRole("dialog", { name: "Publish it for everyone?" }).getByRole("button", { name: "Publish it", exact: true }).click();
  await expect(part).toContainText("Only the package is public. The product's repository stays private.");
});

test("a product's page and the library's page name a package's versions by number", async ({ page, request }) => {
  const behind = { behind: 2, why: "the newest one does not fit here yet", ticket: "PDF-1" };
  const none = { count: null, failed: false, ticket: null };
  const empty = { shares: false, uses: [], used_by: [], own: [], products: [], package: null, packages: [] };
  const petal = { slug: "petal", name: "Petal", key: "BOOK", copy: "newest", version: "0.4.2", numbered: { behind: 0, why: null, ticket: null } };
  await request.post("/test/detail", { data: { key: "PDF", part: { libraries: { ...empty, uses: [petal] } } } });
  await page.goto("/products/PDF/how-it-runs");
  const used = page.getByRole("list", { name: "It uses" });
  await expect(used.getByRole("listitem")).toHaveText("Petal0.4.2, the newest");

  const user = { key: "PDF", name: "PDF Binder", copy: "older", version: "0.4.0", numbered: behind };
  const watched = { ...user, leftovers: none, exceptions: [] };
  await request.post("/test/detail", {
    data: { key: "PDF", part: { libraries: { ...empty, uses: [{ ...petal, ...user, slug: "petal", name: "Petal", key: "BOOK" }] } } },
  });
  await request.post("/test/detail", { data: { key: "BOOK", part: { libraries: { ...empty, shares: true, used_by: [user], products: [watched] } } } });
  await page.reload();
  await expect(used.getByRole("listitem")).toContainText("Petal0.4.0, 2 versions behind: the newest one does not fit here yet. PDF-1");
  await expect(used.getByRole("link", { name: "PDF-1" })).toBeVisible();

  await page.goto("/products/BOOK/how-it-runs");
  const row = page.getByRole("list", { name: "Products" }).getByRole("listitem");
  await expect(row).toContainText("0.4.0, 2 versions behind: the newest one does not fit here yet");
  await expect(row).not.toContainText("copy");
});

test("a package of a library that is not on this computer names its update ticket", async ({ page, request }) => {
  const url = "https://github.com/ww-tools/petal/releases";
  const petal = { name: "petal", version: "0.4.0", newest: "0.5.0", why: "the newest one is about to be put in", ticket: "PDF-1", url };
  const part = { libraries: { shares: false, uses: [], used_by: [], own: [], products: [], package: null, packages: [petal] } };
  await request.post("/test/detail", { data: { key: "PDF", part } });
  await page.goto("/products/PDF/how-it-runs");
  const used = page.getByRole("list", { name: "It uses" });
  await expect(used.getByRole("listitem")).toHaveText("petal0.4.0. The newest is 0.5.0: the newest one is about to be put in. PDF-1");
  await used.getByRole("link", { name: "PDF-1" }).click();
  await expect(page).toHaveURL(/\/ticket\/PDF-1$/);
});
