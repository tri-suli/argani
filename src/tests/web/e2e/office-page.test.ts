import { expect, test, type Page } from '@playwright/test';

/** Opens the page and returns what it logged as errors and which requests it sent. */
async function open(page: Page): Promise<{ errors: string[]; requests: string[] }> {
  const errors: string[] = [];
  const requests: string[] = [];
  page.on('console', (message) => {
    if (message.type() === 'error') {
      errors.push(message.text());
    }
  });
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('request', (request) => requests.push(request.url()));
  await page.goto('/', { waitUntil: 'networkidle' });

  return { errors, requests };
}

// req: FR-TEC-022 AC 3
test('the built page starts under the office content security policy', async ({ page, baseURL }) => {
  const { errors, requests } = await open(page);

  await expect(page.getByRole('heading', { name: 'Argani Office' })).toBeVisible();
  await expect(page.locator('#office-loading')).toBeHidden();
  await expect(page.locator('#browser-too-old-en')).toBeHidden();
  await expect(page.locator('#browser-too-old-id')).toBeHidden();
  await expect(page.locator('body')).toHaveCSS('margin-top', '32px');
  expect(errors).toEqual([]);
  expect(requests.filter((url) => !url.startsWith(`${baseURL}/`))).toEqual([]);
});

const messages: Record<string, string> = {
  id: 'Browser Anda terlalu lama untuk office Argani. Perbarui ke Chrome 111, Edge 111, Firefox 128, atau Safari 16.4 atau yang lebih baru, lalu muat ulang halaman ini.',
  en: 'Your browser is too old for the Argani office. Update to Chrome 111, Edge 111, Firefox 128, or Safari 16.4 or newer, then reload this page.',
};

const removals = {
  '@property': () => Reflect.deleteProperty(CSS, 'registerProperty'),
  'color-mix()': () => {
    CSS.supports = () => false;
  },
  'module scripts': () => Reflect.deleteProperty(HTMLScriptElement.prototype, 'noModule'),
};

for (const [feature, remove] of Object.entries(removals)) {
  for (const [locale, shown, other] of [['id', 'id', 'en'], ['en-US', 'en', 'id']]) {
    test.describe(`without ${feature} in ${locale}`, () => {
      test.use({ locale });

      // req: FR-TEC-022 AC 2, FR-TEC-022 AC 8
      test('shows only the fixed message', async ({ page }) => {
        await page.addInitScript(remove);

        const { errors, requests } = await open(page);

        const message = page.locator(`#browser-too-old-${shown}`);
        await expect(message).toBeVisible();
        await expect(message).toHaveText(messages[shown] ?? '');
        await expect(page.locator(`#browser-too-old-${other}`)).toBeHidden();
        await expect(page.locator('#office-loading')).toBeHidden();
        expect(errors).toEqual([]);
        expect(requests.filter((url) => url.includes('/api/'))).toEqual([]);
      });
    });
  }
}
