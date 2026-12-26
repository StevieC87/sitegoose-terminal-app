import { defineConfig } from 'vite';
import { resolve } from 'node:path';

// two pages: the terminal window and the corner pop-up
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    target: ['es2021', 'chrome105', 'safari15'],
    rollupOptions: { input: { main: resolve(import.meta.dirname, 'index.html'), popup: resolve(import.meta.dirname, 'popup.html') } },
  },
  test: { environment: 'jsdom', include: ['test/**/*.test.js'] },
});
