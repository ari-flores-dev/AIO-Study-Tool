import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// The UI source lives in ui/; Tauri loads the built files from dist/.
export default defineConfig({
  root: "ui",
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: "es2022",
    // pdf.js is one ~500 kB chunk, loaded only when a PDF is opened.
    chunkSizeWarningLimit: 700,
  },
});
