import { expect, test } from '@playwright/test';

test('pressed event toggle keeps inverse text on primary fill', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/events?view=calendar');

  const pressed = page.locator('[data-slot="toggle"][aria-pressed="true"]').first();
  await expect(pressed).toBeVisible();
  const colors = await pressed.evaluate((element) => {
    const style = getComputedStyle(element);
    return { color: style.color, background: style.backgroundColor };
  });

  expect(colors.color).toBe('rgb(255, 255, 255)');
  expect(colors.background).toBe('rgb(23, 23, 23)');
});

test('events filters stay in one row at desktop width', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/events');

  const controls = page.locator(
    '[data-slot="input"][type="search"], [data-slot="native-select"]',
  );
  await expect(controls).toHaveCount(4);
  const boxes = await controls.evaluateAll((elements) =>
    elements.map((element) => {
      const rect = element.getBoundingClientRect();
      const style = getComputedStyle(element);
      return { top: rect.top, width: rect.width, paddingLeft: style.paddingLeft };
    }),
  );

  expect(Math.max(...boxes.map((box) => box.top)) - Math.min(...boxes.map((box) => box.top))).toBeLessThan(2);
  expect(boxes[0].width).toBeGreaterThan(200);
  expect(Number.parseFloat(boxes[0].paddingLeft)).toBeGreaterThanOrEqual(38);
  for (const box of boxes.slice(1)) expect(box.width).toBeLessThan(300);
});

test('newsletter checkbox renders as a 24px square', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 });
  await page.goto('/register');

  const checkbox = page.locator('[data-slot="input"][type="checkbox"]');
  const box = await checkbox.boundingBox();
  expect(box).not.toBeNull();
  expect(box?.width).toBe(24);
  expect(box?.height).toBe(24);
});

test('auth submit preserves caller margin and medium button is 36px', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 });
  await page.goto('/login');
  const loginSubmit = page.locator('[data-slot="button"][type="submit"]');
  expect(await loginSubmit.evaluate((element) => getComputedStyle(element).marginTop)).toBe('8px');

  await page.goto('/forgot-password');
  const defaultSubmit = page.locator('[data-slot="button"][type="submit"]');
  expect((await defaultSubmit.boundingBox())?.height).toBe(36);
});
