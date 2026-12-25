// @vitest-environment happy-dom
import { beforeEach, expect, test } from 'vitest';
import startOffice from '@/components/start-office';

beforeEach(() => {
  delete window.arganiBrowserTooOld;
  document.body.innerHTML = '<p id="office-loading">Loading…</p>';
});

test('removes the loading text in a supported browser', () => {
  startOffice();

  expect(document.getElementById('office-loading')?.hidden).toBe(true);
});

// req: FR-TEC-022
test('does not start in a browser that is too old', () => {
  window.arganiBrowserTooOld = true;

  startOffice();

  expect(document.getElementById('office-loading')?.hidden).toBe(false);
});
