import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

/** Sonner injects a runtime `<style>` tag without a CSP nonce; we bundle `sonner/dist/styles.css` in `studio.css` instead. */
function sonnerNoInlineStyle(): Plugin {
  return {
    name: "sonner-no-inline-style",
    transform(code, id) {
      if (!id.includes("/sonner/") && !id.includes("\\sonner\\")) return null;
      if (!code.includes("__insertCSS(")) return null;
      return code
        .replace(/function __insertCSS\([^)]*\)\s*\{[\s\S]*?\n\}/, "function __insertCSS() {}")
        .replace(/^__insertCSS\("[\s\S]*?"\);/gm, "");
    },
  };
}

export default defineConfig({
  plugins: [sonnerNoInlineStyle(), react(), tailwindcss()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    cssCodeSplit: false,
    rollupOptions: {
      output: {
        entryFileNames: "studio.js",
        chunkFileNames: "studio-[name].js",
        assetFileNames: (assetInfo) => {
          if (assetInfo.names?.some((n) => n.endsWith(".css"))) {
            return "studio.css";
          }
          return "assets/[name][extname]";
        },
        manualChunks: undefined,
      },
    },
  },
  server: {
    port: 5173,
    strictPort: false,
    proxy: {
      "/api": {
        target: "http://127.0.0.1:8787",
        changeOrigin: false,
      },
    },
  },
});
