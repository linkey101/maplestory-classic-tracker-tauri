import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

// Builds tests/stress-entry.ts to a single IIFE file the happy-dom
// driver can eval. Separate from the app build on purpose.
export default defineConfig({
  root: 'frontend',
  plugins: [svelte()],
  build: {
    outDir: '../tests/.stress-dist',
    emptyOutDir: true,
    lib: { entry: '../tests/stress-entry.ts', formats: ['iife'], name: 'Stress' },
    rollupOptions: { output: { inlineDynamicImports: true } },
  },
  clearScreen: false,
});
