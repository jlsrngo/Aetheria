import { test, expect } from "@playwright/test";

test("Settings exposes MCP endpoint, scopes, and client JSON copy actions", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("button", { name: /^MCP$/ }).click();

  await expect(page.getByRole("heading", { name: "MCP connections" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Engine status" })).toBeVisible();
  await expect(page.getByRole("status")).toContainText(/Engine info (available|unavailable) \(MCP not probed\)/);
  await expect(page.locator("code").filter({ hasText: "/mcp" }).first()).toBeVisible();

  const scope = page.getByRole("combobox", { name: "Tool access scope" });
  await expect(scope.locator("option")).toHaveText(["Read only", "Studio author", "Studio render"]);
  await scope.selectOption("render");
  await expect(page.locator("pre code")).toContainText('"--scope",\n        "render"');

  for (const client of ["Claude Code", "Codex", "Cursor"]) {
    await expect(page.getByRole("button", { name: `Copy ${client} JSON` })).toBeVisible();
  }
  await expect(page.getByText("aetheria-engine --mcp --scope render")).toBeVisible();
});
