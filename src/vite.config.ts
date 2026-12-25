/// <reference types="vitest/config" />
import { resolve } from 'node:path';
import { defineConfig } from 'vite';

const source = import.meta.dirname;

export default defineConfig({
  root: resolve(source, 'resources/views'),
  // The office serves the whole build folder under /assets/ and the page itself at /.
  base: '/assets/',
  publicDir: resolve(source, 'resources/static'),
  resolve: {
    alias: { '@': resolve(source, 'resources/js') },
  },
  build: {
    outDir: resolve(source, 'public/build'),
    emptyOutDir: true,
    assetsDir: '',
    assetsInlineLimit: 0,
    sourcemap: false,
    target: ['chrome111', 'edge111', 'firefox128', 'safari16.4'],
  },
  test: {
    root: source,
    include: ['tests/web/unit/**/*.test.ts', 'tests/web/integration/**/*.test.ts'],
    coverage: {
      enabled: true,
      provider: 'v8',
      include: ['resources/js/**/*.ts'],
      exclude: ['**/*.d.ts'],
      reporter: ['text'],
      thresholds: { 100: true },
    },
  },
});
