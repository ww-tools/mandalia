import { type APIRequestContext, expect, test } from "@playwright/test";

const ADDRESS = "https://mandalia.tail1234.ts.net";
const LINK = "https://login.tailscale.com/a/0123456789";

const set = (request: APIRequestContext, data: Record<string, unknown>) => request.post("/test/phone", { data });
const changes = async (request: APIRequestContext): Promise<unknown> => (await request.get("/test/seen")).json();

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("Settings leads through signing in, shows the address with a QR code and the steps for the phone, and disconnects", async ({ page, request }) => {
  await set(request, { state: "off" });
  await page.goto("/settings/look");
  await page.getByRole("link", { name: "Phone" }).click();
  await expect(page.getByText("public list of certificates")).toBeVisible();
  await page.getByRole("button", { name: "Connect your phone" }).click();
  await expect(page.getByRole("link", { name: "Open Tailscale" })).toHaveAttribute("href", LINK);

  await set(request, { state: "https", link: "https://login.tailscale.com/f/serve?node=1" });
  await expect(page.getByText("Before you do: the name of this computer")).toBeVisible();

  await set(request, { state: "connected", address: ADDRESS });
  await expect(page.getByRole("img", { name: "QR code of the address" })).toBeVisible();
  await expect(page.getByRole("link", { name: ADDRESS })).toHaveAttribute("href", ADDRESS);
  await expect(page.getByRole("listitem").filter({ hasText: "App Store or Google Play" })).toBeVisible();
  await expect(page.getByRole("listitem").filter({ hasText: "same account" })).toBeVisible();
  await expect(page.getByText("on and awake with Docker running")).toBeVisible();
  await expect(page.locator("main")).not.toContainText(/container|\bport\b|token/i);

  await page.getByRole("button", { name: "Disconnect" }).click();
  await expect(page.getByRole("button", { name: "Connect your phone" })).toBeVisible();
  expect(await changes(request)).toEqual([
    { method: "POST", path: "/phone/connect", body: {} },
    { method: "DELETE", path: "/phone", body: {} },
  ]);
});

test("a broken connection is said in plain words with what to do", async ({ page, request }) => {
  await set(request, { state: "signed_out" });
  await page.goto("/settings/phone");
  await expect(page.getByText("Tailscale signed this computer out")).toBeVisible();
  await expect(page.getByText("Disable key expiry")).toBeVisible();
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("link", { name: "Open Tailscale" })).toBeVisible();
  await set(request, { state: "unreachable" });
  await expect(page.getByText("Check that this computer is online. mandalia keeps trying")).toBeVisible();
  await set(request, { state: "failed" });
  await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
});
