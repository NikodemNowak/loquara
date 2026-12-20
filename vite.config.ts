import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  // Two pages: the main window, and the dictation pill, which stays loaded
  // for the life of the app and so carries only its own code.
  build: {
    rollupOptions: {
      input: {
        // Relative to the project root, where Vite and Tauri run it.
        main: "index.html",
        overlay: "overlay.html",
      },
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
});
