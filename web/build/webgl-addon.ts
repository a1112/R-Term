import { build } from 'esbuild';
import { readFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Plugin } from 'vite';

const web = fileURLToPath(new URL('../', import.meta.url));
const addon = join(web, 'node_modules/@xterm/addon-webgl/src');
const core = join(web, 'node_modules/@xterm/xterm/src');
const publicId = '@xterm/addon-webgl';
const moduleId = '\0rterm-webgl-addon';

// Build the pinned MIT addon from its published TypeScript. Keep upstream handling
// of cell resolution, text, decorations, backgrounds and context loss intact.
export function webglBlocks(): Plugin {
  return {
    name: 'rterm-webgl-blocks',
    enforce: 'pre',
    resolveId(id) {
      if (id === publicId) return moduleId;
    },
    async load(id) {
      if (id !== moduleId) return;
      this.addWatchFile(join(web, 'build/truecolor-blocks.ts'));
      const result = await build({
        entryPoints: [join(addon, 'WebglAddon.ts')],
        bundle: true,
        write: false,
        format: 'esm',
        target: 'es2022',
        alias: {
          browser: join(core, 'browser'), common: join(core, 'common'), vs: join(core, 'vs'),
          'rterm-blocks': join(web, 'build/truecolor-blocks.ts'),
        },
        tsconfigRaw: { compilerOptions: { experimentalDecorators: true, useDefineForClassFields: false } },
        plugins: [{
          name: 'solid-block-glyphs',
          setup(builder) {
            builder.onLoad({ filter: /[/\\]GlyphRenderer\.ts$/ }, async ({ path }) => {
              const source = await readFile(path, 'utf8');
              const fragment = 'if (v_texpage == 0) {';
              const lookup = '    // Get the glyph';
              const vertexOutput = 'out vec2 v_texcoord;';
              const fragmentInput = 'in vec2 v_texcoord;';
              const texcoord = 'v_texcoord = a_texcoord + a_unitquad * a_texsize;';
              if (![fragment, lookup, vertexOutput, fragmentInput, texcoord].every(part => source.includes(part))) {
                throw new Error('Review the block renderer against the installed xterm addon');
              }
              const shader = `if (v_texpage < 0) {
    int packed = -1 - v_texpage;
    int mask = packed >> 8;
    float opacity = 1.0;
    if (mask != 0) {
      vec2 coverage = clamp(v_blocksize * 0.5 - floor(v_blockpos * v_blocksize), 0.0, 1.0);
      float left = coverage.x;
      float top = coverage.y;
      float a = 0.0;
      float b = 0.0;
      // Match the upstream custom glyph's overlapping rectangles at odd sizes.
      if (mask == 13) { a = left; b = 1.0 - top; }
      else if (mask == 9) { a = left * top; b = (1.0 - left) * (1.0 - top); }
      else if (mask == 7) { a = left; b = (1.0 - left) * top; }
      else if (mask == 11) { a = top; b = 1.0 - left; }
      else if (mask == 6) { a = (1.0 - left) * top; b = left * (1.0 - top); }
      else if (mask == 14) { a = 1.0 - left; b = 1.0 - top; }
      else {
        if ((mask & 1) != 0) a += left * top;
        if ((mask & 2) != 0) a += (1.0 - left) * top;
        if ((mask & 4) != 0) a += left * (1.0 - top);
        if ((mask & 8) != 0) a += (1.0 - left) * (1.0 - top);
      }
      opacity = a + b - a * b;
    }
    outColor = vec4(v_texcoord, float(packed & 255) / 255.0, opacity);
  } else `;
              const fastPath = `    if (this._optionsService.rawOptions.customGlyphs !== false &&
        writeBlockVertices(array, $i, code, fg, bg, ext, width, this._dimensions.device.cell, this._dimensions.device.canvas)) {
      return;
    }`;
              return {
                contents: "import { writeBlockVertices } from 'rterm-blocks';\n" +
                  source
                    .replace(vertexOutput, vertexOutput + '\nout vec2 v_blockpos;\nflat out vec2 v_blocksize;')
                    .replace(fragmentInput, fragmentInput + '\nin vec2 v_blockpos;\nflat in vec2 v_blocksize;')
                    .replace(texcoord, 'v_texcoord = a_texpage < 0.0 ? a_texcoord : a_texcoord + a_unitquad * a_texsize;\n  v_blockpos = a_unitquad;\n  v_blocksize = a_texsize;')
                    .replace(fragment, shader + fragment)
                    .replace(lookup, () => fastPath + '\n' + lookup),
                loader: 'ts', resolveDir: dirname(path),
              };
            });
          },
        }],
      });
      return result.outputFiles[0].text;
    },
  };
}
