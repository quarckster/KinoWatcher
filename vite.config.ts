import { defineConfig, type Plugin } from "vite";
import legacy from "@vitejs/plugin-legacy";
import { setAppinfoVersion, version } from "./scripts/version.mjs";

const VERSION = version();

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

// appinfo.json carries the last release (webOS wants plain X.Y.Z); the
// app itself shows the full version (a dev build's included).
function appinfoVersion(): Plugin {
  return {
    name: "appinfo-version",
    apply: "build",
    writeBundle(options) {
      setAppinfoVersion((options.dir || "dist") + "/appinfo.json", VERSION.release);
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
    appinfoVersion(),
  ],
  define: {
    __APP_VERSION__: JSON.stringify(VERSION.full),
  },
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
  // The dev server only needs the web app. By default it would scan every
  // HTML file in the tree for dependencies and watch everything, including
  // the webOS SDK (toolchain/) and Rust's build output: thousands of files,
  // enough to run Node out of memory.
  optimizeDeps: { entries: ["index.html"] },
  server: {
    port: 5173,
    watch: { ignored: ["**/toolchain/**", "**/native/**", "**/out/**", "**/dist/**", "**/*_files/**"] },
  },
});
