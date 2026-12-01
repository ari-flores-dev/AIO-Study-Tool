import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// On a phone, `tauri android dev` / `tauri ios dev` serve the UI over the network and set
// TAURI_DEV_HOST to this computer's address.
// (Read through globalThis so this file type-checks without Node types.)
const host = (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env.TAURI_DEV_HOST;

// The UI source lives in ui/; Tauri loads the built files from dist/.
export default defineConfig({
  root: "ui",
  plugins: [svelte()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 5174 } : undefined,
  },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: "es2022",
    // pdf.js is one ~500 kB chunk, loaded only when a PDF is opened.
    chunkSizeWarningLimit: 700,
  },
});
