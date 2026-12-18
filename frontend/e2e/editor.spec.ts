import { expect, test } from '@playwright/test';

test('editor flow: create, add/connect nodes, run, inspect output, save and reopen', async ({ page }) => {
  await page.goto('/');

  // Create a workflow.
  await page.getByRole('button', { name: /new workflow/i }).click();
  await expect(page.getByRole('button', { name: /run/i })).toBeVisible();

  // Add a second node from the palette.
  await page.getByRole('button', { name: 'String Operations', exact: true }).click();
  await expect(page.locator('.node-card')).toHaveCount(2);

  // Connect trigger output -> string operation input.
  await page.locator('.port-dot[title="Payload (any)"]').click();
  await page.locator('.port-dot[title="Text (any)"]').click();
  await expect(page.locator('.edge-line')).toHaveCount(1);

  // Run and inspect the node output.
  await page.getByRole('button', { name: /run/i }).click();
  await expect(page.locator('.toast').last()).toContainText(/Execution succeeded/, { timeout: 15_000 });
  await expect(page.locator('.output-card').first()).toBeVisible();

  // Save.
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.locator('.toast').last()).toContainText('Workflow saved');

  // Reopen after a reload: the graph is restored from local storage.
  await page.reload();
  await page.getByRole('button', { name: /Workflow Editor/ }).click();
  await page.locator('.open-item').first().click();
  await expect(page.locator('.node-card')).toHaveCount(2);
  await expect(page.locator('.edge-line')).toHaveCount(1);
});
