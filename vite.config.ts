import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

// Plain SPA (no SvelteKit), per RESEARCH.md §1. Root is frontend/ so
// Tauri's frontendDist/devUrl story stays: dev server on 1420 is the
// web preview and the Tauri devUrl; build output lands in
// frontend/dist, which tauri.conf.json points at.
export default defineConfig({
  root: 'frontend',
  plugins: [svelte()],
  server: { port: 1420, strictPort: true, host: '127.0.0.1' },
  build: { outDir: 'dist', emptyOutDir: true },
  clearScreen: false,
});
