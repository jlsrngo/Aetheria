import { test, expect } from "@playwright/test";
import { startLiveStack, type LiveStack } from "./live-stack.mjs";

test.describe("Settings MCP Connections E2E (Real Engine + Browser)", () => {
  let stack: LiveStack;

  test.beforeEach(async () => {
    stack = await startLiveStack();
  });

  test.afterEach(async () => {
    await stack?.stop();
  });

  test("Settings exposes MCP endpoint, scopes, and client config copy actions", async ({ page, context }) => {
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    await page.goto(`${stack.webUrl}/settings`);
    await page.getByRole("button", { name: /^MCP$/ }).click();

    await expect(page.getByRole("heading", { name: "MCP connections" })).toBeVisible();
    await expect(page.getByText("Engine status")).toBeVisible();
    await expect(page.getByRole("status")).toContainText("Engine info available (MCP not probed)", { timeout: 10_000 });
    await expect(page.locator("code").filter({ hasText: "/mcp" }).first()).toBeVisible();

    const scope = page.getByRole("combobox", { name: "Tool access scope" });
    await expect(scope.locator("option")).toHaveText(["Read only", "Studio author", "Studio render"]);
    await scope.selectOption("render");
    await expect(page.locator("pre code")).toContainText('"--scope",\n        "render"');

    for (const client of ["Claude Code", "Codex", "Cursor"]) {
      await expect(page.getByRole("button", { name: `Copy ${client} config` })).toBeVisible();
    }

    await page.getByRole("button", { name: "Copy Codex config" }).click();
    const codexText = await page.evaluate(() => navigator.clipboard.readText());
    expect(codexText).toContain("[mcp_servers.aetheria]");
    expect(codexText).toContain('"--scope", "render"');

    await expect(page.getByText("aetheria-engine --mcp --scope render")).toBeVisible();
  });
});
