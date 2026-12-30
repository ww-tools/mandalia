import { expect, type Locator, type Page, test } from "@playwright/test";

test.use({ permissions: ["clipboard-read", "clipboard-write"] });
test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

const field = (page: Page) => page.getByLabel("Or answer in your own words");
const box = (page: Page) => page.locator(".reply").filter({ has: field(page) });

/** Ctrl+V with a picture on the clipboard, as after a screenshot. */
async function paste(page: Page, into: Locator): Promise<void> {
  await page.evaluate(async () => {
    const canvas = Object.assign(document.createElement("canvas"), { width: 60, height: 40 });
    canvas.getContext("2d")?.fillRect(10, 10, 40, 20);
    const picture = await new Promise<Blob>((done) => canvas.toBlob((made) => done(made as Blob), "image/png"));
    await navigator.clipboard.write([new ClipboardItem({ "image/png": picture })]);
  });
  await into.click();
  await page.keyboard.press("ControlOrMeta+V");
}

async function drop(page: Page, names: string[]): Promise<void> {
  const files = await page.evaluateHandle((all) => {
    const carried = new DataTransfer();
    for (const name of all) carried.items.add(new File([`what is in ${name}`], name, { type: "text/plain" }));
    return carried;
  }, names);
  await box(page).dispatchEvent("dragover", { dataTransfer: files });
  await box(page).dispatchEvent("drop", { dataTransfer: files });
}

/** How many files the browser has written down: writing takes a moment that no person can beat, but a test can. */
const written = (page: Page) =>
  page.evaluate(
    () =>
      new Promise<number>((done) => {
        const opening = indexedDB.open("mandalia");
        opening.onsuccess = () => {
          const all = opening.result.transaction("drafts").objectStore("drafts").getAll();
          all.onsuccess = () => done((all.result as File[][]).flat().length);
        };
      }),
  );

async function answer(page: Page, words: string): Promise<void> {
  await paste(page, field(page));
  await expect(box(page).getByRole("img", { name: "pasted picture 1.png" })).toBeVisible();
  await drop(page, ["notes.txt", "list.csv"]);
  await expect(box(page).getByRole("button", { name: /^Remove / })).toHaveCount(3);
  await box(page).getByRole("button", { name: "Remove list.csv" }).click();
  await field(page).fill(words);
  await expect.poll(() => written(page)).toBe(2);
  // What was typed and added is still there after the page is loaded again.
  await page.reload();
  await expect(field(page)).toHaveValue(words);
  await expect(box(page).getByRole("button", { name: /^Remove / })).toHaveCount(2);
  await box(page).getByRole("button", { name: "Send answer" }).click();
}

async function onTheTicket(page: Page, question: string, words: string): Promise<void> {
  const comment = page.locator(".comment").filter({ hasText: words });
  await expect(comment).toContainText(`Answer to “${question}”`);
  const picture = comment.getByRole("img", { name: "pasted picture 1.png" });
  await expect(picture).toBeVisible();
  expect(await picture.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(60);
  await expect(comment.getByRole("link", { name: "notes.txt" })).toBeVisible();
  await expect(page.getByText("list.csv")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Send answer" })).toHaveCount(0);
}

test("A browser test pastes a picture and drops two files, takes one out, sends, and finds the answer with its picture on the ticket. It does the same from Home.", async ({
  page,
  request,
}) => {
  await page.goto("/ticket/PDF-10");
  const question = await page.locator(".question h3").innerText();
  await answer(page, "Like in this picture.");
  await onTheTicket(page, question, "Like in this picture.");

  await request.post("/test/reset", { data: {} });
  await page.goto("/");
  await expect(page.locator(".question h3")).toHaveText(question);
  await answer(page, "Sent from Home.");
  await expect(page.getByRole("heading", { name: question })).toHaveCount(0);
  await page.goto("/ticket/PDF-10");
  await onTheTicket(page, question, "Sent from Home.");
});

test("an answer that cannot be sent stays, a choice takes the words along, and a file too large is named", async ({ page, request }) => {
  await page.goto("/ticket/PDF-10");
  await field(page).fill("Keep me");
  await page.route("**/api/v1/questions/*/answer", (route) => route.abort());
  await box(page).getByRole("button", { name: "Send answer" }).click();
  await expect(box(page).getByRole("alert")).toContainText("was not saved");
  await expect(field(page)).toHaveValue("Keep me");
  await page.unroute("**/api/v1/questions/*/answer");
  await box(page)
    .locator('input[type="file"]')
    .setInputFiles({ name: "film.mov", mimeType: "video/quicktime", buffer: Buffer.alloc(20_000_001) });
  await expect(box(page).getByRole("status")).toContainText("film.mov was not added: a file can be at most 20 MB");
  await expect(box(page).getByRole("button", { name: /^Remove / })).toHaveCount(0);
  await page.locator(".choice").first().click();
  await expect(page.locator(".comment").filter({ hasText: "Keep me" })).toContainText("Chose “");
  const seen = (await (await request.get("/test/seen")).json()) as { body: { option?: number; words?: string } }[];
  expect(seen.at(-1)?.body).toMatchObject({ option: 0, words: "Keep me" });
});

test("a comment takes pictures, and a ticket that waits without a question takes an answer", async ({ page, request }) => {
  await page.goto("/ticket/PDF-4");
  const comment = page.getByLabel("A comment for Claude");
  await paste(page, comment);
  await page.getByRole("button", { name: "Add comment" }).click();
  await expect(page.locator(".comment").getByRole("img", { name: "pasted picture 1.png" })).toBeVisible();
  await expect(comment).toHaveValue("");

  await request.post("/test/ticket", { data: { key: "PDF-12", part: { status: "needs_you" } } });
  await page.goto("/ticket/PDF-12");
  await page.getByLabel("Answer in your own words").fill("Go on with this.");
  await page.getByRole("button", { name: "Send answer" }).click();
  await expect(page.getByText("This ticket waits for you")).toHaveCount(0);
  await expect(page.locator(".comment").filter({ hasText: "Go on with this." })).toBeVisible();
});
