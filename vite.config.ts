import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

// Tauri expects a fixed port and no screen clearing so Rust errors stay visible.
export default defineConfig({
  clearScreen: false,
  plugins: [svelte()],
  server: {
    port: 1420,
    strictPort: true,
    // Only src/ is the frontend; the Rust crates and the Android app have busy build folders.
    watch: { ignored: ["**/src-tauri/**", "**/phone-core/**", "**/phone-android/**", "**/relay/**", "**/relay-proto/**", "**/target/**", "**/android/**", "**/docs/**"] },
  },
  build: {
    target: "es2021",
    outDir: "dist",
  },
});
