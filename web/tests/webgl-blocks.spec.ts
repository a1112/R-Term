import { expect, test } from '@playwright/test';

type RendererFixture = {
  write(data: string): Promise<void>;
  useGpu(enabled: boolean, upstream?: boolean): void;
};

declare global {
  interface Window { rendererFixture: RendererFixture }
}

const SCENE = '\x1b[2J\x1b[H\x1b[38;2;240;30;20m\x1b[48;2;10;20;220m▀▄█' +
  '\x1b[0m\x1b[2;1H\x1b[38;2;20;220;30m\x1b[48;2;10;20;220mA' +
  '\x1b[4m▀\x1b[24m▀\x1b[0m' +
  '\x1b[3;1H\x1b[38;2;240;30;20m\x1b[48;2;10;20;220m▌▐▖▗▘▙▚▛▜▝▞▟\x1b[0m\x1b[?25l';

async function sampleScreen(page: import('@playwright/test').Page) {
  const screen = page.locator('.xterm-screen');
  const box = await screen.boundingBox();
  if (!box) throw new Error('terminal screen has no layout box');
  const shot = await page.screenshot();
  return page.evaluate(async ({ screenshot, box }) => {
    const image = new Image();
    image.src = `data:image/png;base64,${screenshot}`;
    await image.decode();
    const canvas = document.createElement('canvas');
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext('2d')!;
    context.drawImage(image, 0, 0);
    const imageData = context.getImageData(0, 0, canvas.width, canvas.height).data;
    const cellWidth = box.width / 24;
    const cellHeight = box.height / 8;
    function pixel(col: number, row: number, x: number, y: number): number[] {
      const px = Math.floor(box.x + (col + x) * cellWidth);
      const py = Math.floor(box.y + (row + y) * cellHeight);
      const offset = (py * canvas.width + px) * 4;
      return Array.from(imageData.slice(offset, offset + 3));
    }
    function hasColor(col: number, row: number, color: number[]): boolean {
      for (let y = 0.1; y < 0.9; y += 0.05) {
        for (let x = 0.1; x < 0.9; x += 0.05) {
          if (pixel(col, row, x, y).every((value, i) => Math.abs(value - color[i]) <= 3)) return true;
        }
      }
      return false;
    }
    function cellPixels(col: number, row: number): number[] {
      const pixels: number[] = [];
      const left = Math.floor(box.x + col * cellWidth);
      const top = Math.floor(box.y + row * cellHeight);
      const right = Math.floor(box.x + (col + 1) * cellWidth);
      const bottom = Math.floor(box.y + (row + 1) * cellHeight);
      for (let y = top; y < bottom; y++) {
        for (let x = left; x < right; x++) {
          const offset = (y * canvas.width + x) * 4;
          pixels.push(...imageData.slice(offset, offset + 3));
        }
      }
      return pixels;
    }
    return {
      upperTop: pixel(0, 0, 0.5, 0.25), upperBottom: pixel(0, 0, 0.5, 0.75),
      lowerTop: pixel(1, 0, 0.5, 0.25), lowerBottom: pixel(1, 0, 0.5, 0.75),
      fullTop: pixel(2, 0, 0.5, 0.25), fullBottom: pixel(2, 0, 0.5, 0.75),
      textHasForeground: hasColor(0, 1, [20, 220, 30]),
      underlinedTop: pixel(1, 1, 0.5, 0.25),
      underlinedPixels: cellPixels(1, 1),
      plainPixels: cellPixels(2, 1),
      quadrantPixels: Array.from({ length: 12 }, (_, col) => cellPixels(col, 2)),
      leftHalfForeground: pixel(0, 2, 0.25, 0.4), leftHalfBackground: pixel(0, 2, 0.75, 0.4),
      rightHalfForeground: pixel(1, 2, 0.75, 0.4), rightHalfBackground: pixel(1, 2, 0.25, 0.4),
    };
  }, { screenshot: shot.toString('base64'), box });
}

function largestPixelDifference(actual: number[][], expected: number[][] | undefined): number {
  if (!expected || actual.length !== expected.length) return Infinity;
  let difference = 0;
  for (let index = 0; index < actual.length; index++) {
    if (actual[index].length !== expected[index].length) return Infinity;
    for (let pixel = 0; pixel < actual[index].length; pixel++) {
      difference = Math.max(difference, Math.abs(actual[index][pixel] - expected[index][pixel]));
    }
  }
  return difference;
}

for (const fontSize of [19, 20]) {
test(`renders RGB block geometry at ${fontSize}px across renderer switches`, async ({ page }) => {
  await page.goto(`/tests/fixtures/renderer.html?font=${fontSize}`);
  await page.waitForFunction(() => Boolean(window.rendererFixture));
  await page.evaluate(async (scene) => {
    window.rendererFixture.useGpu(true);
    await window.rendererFixture.write(scene);
  }, SCENE);
  await expect(page.locator('.xterm-screen canvas')).not.toHaveCount(0);

  const red = [240, 30, 20];
  const blue = [10, 20, 220];
  const green = [20, 220, 30];
  // Reuse the same slot with a solid background and then restore a two-tone
  // block. Both transitions must repaint the previously visible geometry.
  await expect.poll(async () => (await sampleScreen(page)).upperTop).toEqual(red);
  await page.evaluate(() => window.rendererFixture.write('\x1b[H\x1b[38;2;10;20;220m\x1b[48;2;10;20;220m▀'));
  await expect.poll(() => sampleScreen(page)).toMatchObject({ upperTop: blue, upperBottom: blue });
  await page.evaluate(() => window.rendererFixture.write('\x1b[H\x1b[38;2;240;30;20m▀\x1b[0m'));
  await expect.poll(() => sampleScreen(page)).toMatchObject({ upperTop: red, upperBottom: blue });
  let upstreamUnderline: number[] | undefined;
  let upstreamQuadrants: number[][] | undefined;
  let cpuQuadrants: number[][] | undefined;
  for (const renderer of ['cpu', 'upstream', 'patched', 'cpu', 'patched'] as const) {
    await page.evaluate((kind) => window.rendererFixture.useGpu(kind !== 'cpu', kind === 'upstream'), renderer);
    await expect.poll(() => sampleScreen(page), { timeout: 15_000 }).toMatchObject({
      upperTop: red, upperBottom: blue, lowerTop: blue, lowerBottom: red,
      fullTop: red, fullBottom: red, textHasForeground: true,
      underlinedTop: green,
      ...(renderer !== 'cpu' ? {
        leftHalfForeground: red, leftHalfBackground: blue,
        rightHalfForeground: red, rightHalfBackground: blue,
      } : {}),
    });
    if (renderer === 'cpu' && !cpuQuadrants) {
      cpuQuadrants = (await sampleScreen(page)).quadrantPixels;
    } else if (renderer === 'cpu') {
      await expect.poll(async () => largestPixelDifference((await sampleScreen(page)).quadrantPixels, cpuQuadrants),
        { timeout: 15_000 }).toBeLessThanOrEqual(1);
    } else if (renderer === 'upstream') {
      const pixels = await sampleScreen(page);
      expect(pixels.underlinedPixels).not.toEqual(pixels.plainPixels);
      upstreamUnderline = pixels.underlinedPixels;
      upstreamQuadrants = pixels.quadrantPixels;
    } else if (renderer === 'patched') {
      await expect.poll(async () => (await sampleScreen(page)).underlinedPixels, { timeout: 15_000 })
        .toEqual(upstreamUnderline);
      await expect.poll(async () => largestPixelDifference((await sampleScreen(page)).quadrantPixels, upstreamQuadrants),
        { timeout: 15_000 }).toBeLessThanOrEqual(1);
    }
  }
});
}
