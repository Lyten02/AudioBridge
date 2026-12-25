import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

// WebKitGTK 2.4x on the PC and the Android system WebView are the two engines that show this bundle.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 5183, strictPort: true, host: '127.0.0.1', fs: { allow: ['..'] } },
  build: { target: ['safari17', 'chrome111'], assetsInlineLimit: 0 },
});
