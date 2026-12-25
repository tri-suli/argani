import { defineConfig } from '@playwright/test';

const port = 47318;
const address = `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: 'tests/web/e2e',
  outputDir: 'test-results',
  reporter: 'list',
  forbidOnly: true,
  use: { baseURL: address },
  // Stands in for `argani office` until the office server exists.
  webServer: {
    command: `node tests/web/fixtures/static-server.ts ${port}`,
    url: address,
    reuseExistingServer: false,
  },
});
