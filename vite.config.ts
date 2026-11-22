import { defineConfig, type Plugin } from "vite";
import legacy from "@vitejs/plugin-legacy";

// webOS 4.5 ships a Chromium 53 web engine: no ES modules, no optional
// chaining, no flex `gap`. We emit only the legacy (SystemJS, ES5) bundle so
// the same output works both from file:// on the TV and in desktop Chrome.
const CHROMIUM_53 = ["chrome >= 53"];

// Packaged webOS apps load from file://. `crossorigin` on <script>/<link>
// tags makes Chromium do a CORS fetch of local files, which fails there.
function stripCrossorigin(): Plugin {
  return {
    name: "strip-crossorigin",
    apply: "build",
    enforce: "post",
    transformIndexHtml(html) {
      return html.replace(/\s+crossorigin(="[^"]*")?/g, "");
    },
  };
}

export default defineConfig({
  base: "./",
  // webos/ holds appinfo.json + icons; copied verbatim into dist/.
  publicDir: "webos",
  plugins: [
    legacy({
      targets: CHROMIUM_53,
      renderModernChunks: false,
    }),
    stripCrossorigin(),
  ],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    // Keep everything in one legacy chunk: fewer file:// round-trips, no
    // dynamic SystemJS imports to go wrong on the TV.
    assetsInlineLimit: 0,
    cssTarget: "chrome53",
    // Legacy chunks are minified by terser (plugin-legacy) anyway.
    chunkSizeWarningLimit: 1024,
    rolldownOptions: {
      output: { codeSplitting: false },
    },
  },
  server: { port: 5173 },
});
