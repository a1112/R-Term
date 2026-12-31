import { defineConfig } from 'vite';

import { webglBlocks } from './build/webgl-addon';
import { xtermInput } from './build/xterm-input';

const backendPort = process.env.RTERM_WEB_BACKEND_PORT ?? '7798';
const settingsScope = '#settings-popover[data-r-ui-theme]';
const controlSelector = /^\.r-(?:select|button(?:--subtle)?)(?=$|:)/;
const themeSelectors = new Map([
  [':root', settingsScope],
  ['[data-theme]', settingsScope],
  ['[data-theme="light"]', `${settingsScope}[data-r-ui-theme="light"]`],
  ['[data-theme="dark"]', `${settingsScope}[data-r-ui-theme="dark"]`],
  [':root:not([data-theme="light"])', `${settingsScope}:not([data-r-ui-theme="light"])`],
  [':focus-visible', `${settingsScope} :is(.r-select, .r-button):focus-visible`],
]);

function settingsSelector(selector: string): string[] {
  const themed = themeSelectors.get(selector);
  if (themed) {
    return [themed];
  }
  return controlSelector.test(selector) ? [`${settingsScope} ${selector}`] : [];
}

export default defineConfig({
  plugins: [webglBlocks(), xtermInput()],
  css: {
    postcss: {
      plugins: [{
        postcssPlugin: 'rterm-settings-surfaces',
        Once(root) {
          // Vite expands the package import first. Keep its tokens and the
          // two controls while leaving the exported page resets out of R-Term.
          root.walkAtRules('layer', (layer) => {
            if (layer.params !== 'r-ui-settings' || !layer.nodes) {
              return;
            }
            layer.walkRules((rule) => {
              const selectors = [...new Set(rule.selectors.flatMap(settingsSelector))];
              if (selectors.length === 0) {
                rule.remove();
              } else {
                rule.selectors = selectors;
              }
            });
            layer.replaceWith(...layer.nodes);
          });
        },
      }],
    },
  },
  optimizeDeps: { exclude: ['@xterm/addon-webgl', '@xterm/xterm'] },
  server: {
    host: '127.0.0.1',
    port: 5173,
    proxy: {
      '/api': {
        target: `http://127.0.0.1:${backendPort}`,
        ws: true,
        changeOrigin: true,
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    rollupOptions: {
      output: {
        // Cache the pinned xterm runtime separately from the desktop UI.
        manualChunks(id) {
          if (id.includes('/@xterm/xterm/lib/') || id === '\0rterm-webgl-addon') return 'terminal-renderer';
        },
      },
    },
  },
});
