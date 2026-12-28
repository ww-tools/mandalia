import { type APIRequestContext, expect, test } from "@playwright/test";

const ACCOUNT = { account: "wren", places: ["wren", "paper-club", "1984"] };

const changes = async (request: APIRequestContext): Promise<unknown> => (await request.get("/test/seen")).json();
const github = (request: APIRequestContext, data: Record<string, unknown>) => request.post("/test/github", { data });

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("connecting shows GitHub's page and the code, which can be copied", async ({ page, context, request }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await github(request, { state: "idle" });
  await page.goto("/settings/github");
  await expect(page.getByText("Nothing is public unless you publish a library yourself.")).toBeVisible();
  await page.getByRole("button", { name: "Connect GitHub" }).click();
  await expect(page.getByText("ABCD-1234")).toBeVisible();
  await expect(page.getByRole("link", { name: "Open GitHub" })).toHaveAttribute("href", "https://github.com/login/device");
  await expect(page.getByText("The code works for 15 minutes.")).toBeVisible();
  await page.getByRole("button", { name: "Copy the code" }).click();
  await expect(page.locator(".toast")).toContainText("The code is copied.");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("ABCD-1234");
});

test("the page follows the sign-in by itself", async ({ page, request }) => {
  await github(request, { state: "starting" });
  await page.goto("/settings/github");
  await expect(page.getByText("Asking GitHub for a code")).toBeVisible();
  await github(request, { state: "connected", account: "wren", places: ["wren"], place: "wren" });
  await expect(page.getByText("Connected to GitHub as wren.")).toBeVisible();
  // Without an organization there is nothing to choose.
  await expect(page.getByRole("radio")).toHaveCount(0);
});

test("where new repositories go is asked once, and can be changed later", async ({ page, request }) => {
  await github(request, { state: "choose_place", ...ACCOUNT });
  await page.goto("/settings/github");
  await expect(page.getByRole("radio")).toHaveCount(3);
  await expect(page.getByRole("radio", { name: "wren, your own account (recommended)" })).toBeChecked();
  await expect(page.getByRole("radio").first()).toBeChecked();
  await page.getByText("paper-club").click();
  await page.getByRole("button", { name: "Put them there" }).click();
  await expect(page.getByText("Connected to GitHub as wren.")).toBeVisible();
  await expect(page.getByRole("radio", { name: "paper-club" })).toBeChecked();
  await expect(page.getByText("counts for new repositories only")).toBeVisible();
  await page.getByText("1984").click();
  await expect(page.getByRole("radio", { name: "1984" })).toBeChecked();
  expect(await changes(request)).toEqual([
    { method: "POST", path: "/github/place", body: { place: "paper-club" } },
    { method: "POST", path: "/github/place", body: { place: "1984" } },
  ]);
});

test("being signed out is said in plain words, with one button to connect again", async ({ page, request }) => {
  await github(request, { state: "failed", message: "GitHub signed you out. Connect again to go on." });
  await page.goto("/settings/github");
  await expect(page.getByText("GitHub signed you out. Connect again to go on.")).toBeVisible();
  await expect(page.locator(".setting").getByRole("button")).toHaveCount(1);
  await page.getByRole("button", { name: "Connect again" }).click();
  await expect(page.getByText("ABCD-1234")).toBeVisible();
});

test("disconnecting says what stays, with a link to GitHub's list of programs", async ({ page, request }) => {
  await github(request, { state: "connected", account: "wren", places: ["wren"], place: "wren" });
  await page.goto("/settings/github");
  await page.getByRole("button", { name: "Disconnect" }).click();
  await expect(page.getByText("Your repositories on GitHub stay as they are.")).toBeVisible();
  await expect(page.getByRole("link", { name: "https://github.com/settings/applications" })).toHaveAttribute(
    "href",
    "https://github.com/settings/applications",
  );
  await expect(page.getByRole("button", { name: "Connect GitHub" })).toBeVisible();
  expect(await changes(request)).toEqual([{ method: "DELETE", path: "/github", body: {} }]);
});
