import { expect, test } from 'vitest';

import { captureTabLayout, restoreTabLayout, type WorkspaceNode } from './workspace-layout';

test('restores nested splits and the active pane with fresh identities', () => {
  const root: WorkspaceNode = {
    kind: 'split', id: 'old-outer', direction: 'horizontal', ratio: 0.66,
    first: { kind: 'pane', paneId: 'old-left' },
    second: {
      kind: 'split', id: 'old-inner', direction: 'vertical', ratio: 0.4,
      first: { kind: 'pane', paneId: 'old-top' },
      second: { kind: 'pane', paneId: 'old-bottom' },
    },
  };
  const saved = captureTabLayout(root, 'old-top');
  expect(saved.activePane).toBe(1);
  expect(JSON.stringify(saved)).not.toContain('old-');
  let pane = 0;
  let split = 0;
  const restored = restoreTabLayout(saved, () => `pane-${++pane}`, () => `split-${++split}`);
  expect(restored.activePaneId).toBe('pane-2');
  expect(pane).toBe(3);
  expect(split).toBe(2);
  expect(captureTabLayout(restored.root, restored.activePaneId)).toEqual(saved);
});
