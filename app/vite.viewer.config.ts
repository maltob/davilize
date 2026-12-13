// The interactive report viewer (src/viewer/main.tsx), built as one ES module and one stylesheet
// in dist/viewer/, next to the DuckDB-Wasm engine files under fixed names. A single-file report
// loads these from the Davilize site, or carries them inside it (crates/dv-render/src/interactive.rs).
// Run after the web build: `vite build --config vite.viewer.config.ts`.

import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { gzipSync } from "node:zlib";

import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { type Plugin, defineConfig } from "vite";

const require = createRequire(import.meta.url);

/**
 * The engine files under fixed names. The app imports them with `?url`; the viewer is told where
 * they are by its page instead, so those imports become empty strings rather than second copies.
 * The engine is stored packed (src/web/packed.ts); pages still name it "duckdb.wasm".
 */
function engineFiles(): Plugin {
  const stub = "\0davilize-engine-stub";
  return {
    name: "davilize-viewer-engine",
    enforce: "pre",
    resolveId(id) {
      return /duckdb-((base|threads)\.wasm|browser-(base|threads)(\.pthread)?\.worker\.js)\?url$/.test(id) ? stub : null;
    },
    load(id) {
      return id === stub ? 'export default "";' : null;
    },
    generateBundle() {
      const files: [string, string][] = [
        ["duckdb.wasm.gz", "@duckdb/duckdb-wasm/dist/duckdb-base.wasm"],
        ["duckdb-worker.js", "@duckdb/duckdb-wasm/dist/duckdb-browser-base.worker.js"],
      ];
      for (const [fileName, module] of files) {
        const source = readFileSync(require.resolve(module));
        this.emitFile({ type: "asset", fileName, source: fileName.endsWith(".gz") ? gzipSync(source, { level: 9 }) : source });
      }
    },
  };
}

export default defineConfig({
  base: "./",
  plugins: [react(), tailwindcss(), engineFiles()],
  publicDir: false,
  build: {
    target: "es2022",
    outDir: "dist/viewer",
    emptyOutDir: true,
    cssCodeSplit: false,
    chunkSizeWarningLimit: 4000,
    rollupOptions: {
      input: "src/viewer/main.tsx",
      preserveEntrySignatures: "exports-only",
      output: {
        format: "es",
        entryFileNames: "viewer.js",
        assetFileNames: "viewer.[ext]",
        inlineDynamicImports: true,
      },
    },
  },
});
