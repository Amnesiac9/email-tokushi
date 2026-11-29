import { defineConfig, type Plugin } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import path from 'path';

const host = process.env.TAURI_DEV_HOST;

/**
 * A component's <style> module (`X.svelte?svelte&type=style&lang.css`) is
 * served from vite-plugin-svelte's compile cache.  If it's requested before
 * the component has compiled in this server session, Vite falls back to the
 * raw .svelte file and the CSS pipeline fails ("Invalid declaration:
 * `settingsStore`").  Compile the component first.
 */
function compileSvelteBeforeStyle(): Plugin {
  return {
    name: 'tokushi:compile-svelte-before-style',
    apply: 'serve',
    enforce: 'pre',
    async load(id) {
      const q = id.indexOf('.svelte?svelte&type=style');
      const env = this.environment;
      if (q === -1 || !('transformRequest' in env)) return null;
      const component = id.slice(0, q + '.svelte'.length);
      if (!env.moduleGraph.getModuleById(component)?.transformResult) {
        // Same pipeline as a browser request, so the result is cached too.
        await env.transformRequest(component);
      }
      return null; // vite-plugin-svelte serves the now-cached CSS
    },
  };
}

/**
 * Tailwind for app.css only.  Otherwise it treats every Svelte <style> block
 * as a Tailwind root and rescans the project for each one; components don't
 * use Tailwind features.
 */
function tailwindForAppCss(): Plugin[] {
  return tailwindcss().map((plugin) => {
    const hook = plugin.transform;
    if (!hook) return plugin;
    const handler = typeof hook === 'function' ? hook : hook.handler;
    const transform: typeof handler = function (code, id, opts) {
      if (id.includes('.svelte?')) return;
      return handler.call(this, code, id, opts);
    };
    return { ...plugin, transform: typeof hook === 'function' ? transform : { ...hook, handler: transform } };
  });
}

export default defineConfig({
  plugins: [
    compileSvelteBeforeStyle(),
    tailwindForAppCss(),
    svelte(),
  ],
  resolve: {
    alias: {
      $lib: path.resolve('./src/lib'),
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: 'ws', host, port: 1421 } : undefined,
    // Rust sources and the Cargo build folder: cargo creates and deletes
    // files there while it builds, and a vanished file crashes the watcher.
    watch: { ignored: ['**/src-tauri/**', '**/crates/**', '**/target/**'] },
  },
  build: {
    target: ['es2021', 'chrome105', 'safari15'],
    minify: !process.env.TAURI_DEBUG ? 'esbuild' : false,
    sourcemap: !!process.env.TAURI_DEBUG,
  },
});
