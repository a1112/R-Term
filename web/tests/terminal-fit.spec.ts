import { expect, test } from '@playwright/test';

test('last terminal cell remains visible in desktop and compact layouts', async ({ page }) => {
  let lastSize = '';
  await page.routeWebSocket('**/api/v1/terminal', (socket) => {
    socket.onMessage((message) => {
      if (typeof message !== 'string') return;
      const control = JSON.parse(message) as { type: string; cols?: number; rows?: number };
      if ((control.type !== 'open' && control.type !== 'resize') || !control.cols || !control.rows) return;
      if (control.type === 'open') {
        socket.send(JSON.stringify({ type: 'opened', protocol: 1, sessionId: 'fit-test',
          cols: control.cols, rows: control.rows }));
      }
      lastSize = `${control.cols} × ${control.rows}`;
      // Paint the entire last cell red, including its bottom and right edges.
      socket.send(Buffer.from(`\x1b[?25l\x1b[2J\x1b[${control.rows};${control.cols}H\x1b[48;2;255;0;0m \x1b[0m`));
    });
  });
  await page.goto('/');
  await expect(page.locator('#connection-status')).toHaveText('Connected');

  for (const viewport of [{ width: 1200, height: 760 }, { width: 640, height: 360 }, { width: 390, height: 400 }]) {
    lastSize = '';
    await page.setViewportSize(viewport);
    await expect.poll(() => lastSize).not.toBe('');
    await expect(page.locator('#terminal-size')).toHaveText(lastSize);
    const screen = page.locator('.workspace-view:not([hidden]) .xterm-screen');
    await expect(screen).toBeVisible();
    await expect.poll(async () => screen.evaluate((element) => {
      const screenBounds = element.getBoundingClientRect();
      let node: HTMLElement | null = element.parentElement;
      while (node) {
        const style = getComputedStyle(node);
        const bounds = node.getBoundingClientRect();
        if (style.overflowX !== 'visible' && screenBounds.right > bounds.right + 0.5) return false;
        if (style.overflowY !== 'visible' && screenBounds.bottom > bounds.bottom + 0.5) return false;
        node = node.parentElement;
      }
      return true;
    })).toBe(true);

    await expect.poll(async () => {
      const bounds = await screen.boundingBox();
      if (!bounds) return [];
      const screenshot = await page.screenshot();
      return page.evaluate(async ({ base64, x, y }) => {
        const image = new Image();
        image.src = `data:image/png;base64,${base64}`;
        await image.decode();
        const canvas = document.createElement('canvas');
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext('2d')!;
        context.drawImage(image, 0, 0);
        return Array.from(context.getImageData(Math.floor(x), Math.floor(y), 1, 1).data).slice(0, 3);
      }, { base64: screenshot.toString('base64'), x: bounds.x + bounds.width - 2, y: bounds.y + bounds.height - 2 });
    }, { timeout: 10_000 }).toEqual([255, 0, 0]);
  }
});
