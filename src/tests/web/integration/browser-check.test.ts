// @vitest-environment happy-dom
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { LANGUAGE_STORAGE_KEY } from '@/constants/language';

const resources = join(import.meta.dirname, '../../../resources');
const page = readFileSync(join(resources, 'views/index.html'), 'utf8');
const script = readFileSync(join(resources, 'static/browser-check.js'), 'utf8');

function hidden(id: string): boolean | undefined {
  return document.getElementById(id)?.hasAttribute('hidden');
}

beforeEach(() => {
  delete window.arganiBrowserTooOld;
  localStorage.clear();
  document.body.innerHTML = page.slice(page.indexOf('<main>'), page.indexOf('</main>'));
  // The DOM of the test lacks the features, so every run of the check fails.
  vi.stubGlobal('CSS', undefined);
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

// req: FR-TEC-022 AC 7
test('shows the message in the stored language', () => {
  localStorage.setItem(LANGUAGE_STORAGE_KEY, 'id');

  new Function(script)();

  expect(hidden('browser-too-old-id')).toBe(false);
  expect(hidden('browser-too-old-en')).toBe(true);
  expect(hidden('office-loading')).toBe(true);
});

// req: FR-TEC-022
test('falls back to the browser language when storage is blocked', () => {
  vi.stubGlobal('localStorage', {
    getItem: () => {
      throw new Error('blocked');
    },
  });

  new Function(script)();

  expect(hidden('browser-too-old-en')).toBe(false);
  expect(window.arganiBrowserTooOld).toBe(true);
});

test('the entry module starts the office', async () => {
  await import('@/main');

  expect(hidden('office-loading')).toBe(true);
});
