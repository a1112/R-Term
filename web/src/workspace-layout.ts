export type SplitDirection = 'horizontal' | 'vertical';

export type SplitNode = {
  kind: 'split';
  id: string;
  direction: SplitDirection;
  ratio: number;
  first: WorkspaceNode;
  second: WorkspaceNode;
};
export type WorkspaceNode = { kind: 'pane'; paneId: string } | SplitNode;

type SavedNode = { kind: 'pane' } | {
  kind: 'split';
  direction: SplitDirection;
  ratio: number;
  first: SavedNode;
  second: SavedNode;
};
export type WindowsProfile = 'windows-cmd' | 'windows-powershell';
export type SavedTabLayout = { root: SavedNode; activePane: number; title?: string; profile?: WindowsProfile };
export type WindowLayout = { tabs: SavedTabLayout[]; activeTab: number };

export function captureTabLayout(root: WorkspaceNode, activePaneId: string): SavedTabLayout {
  let nextPane = 0;
  let activePane = 0;
  const capture = (node: WorkspaceNode): SavedNode => {
    if (node.kind === 'pane') {
      if (node.paneId === activePaneId) {
        activePane = nextPane;
      }
      nextPane += 1;
      return { kind: 'pane' };
    }
    const { direction, ratio, first, second } = node;
    return { kind: 'split', direction, ratio, first: capture(first), second: capture(second) };
  };
  return { root: capture(root), activePane };
}

export function restoreTabLayout(
  layout: SavedTabLayout,
  createPaneId: () => string,
  createSplitId: () => string,
): { root: WorkspaceNode; activePaneId: string } {
  const paneIds: string[] = [];
  const restore = (node: SavedNode): WorkspaceNode => {
    if (node.kind === 'pane') {
      const paneId = createPaneId();
      paneIds.push(paneId);
      return { kind: 'pane', paneId };
    }
    return { ...node, id: createSplitId(), first: restore(node.first), second: restore(node.second) };
  };
  return { root: restore(layout.root), activePaneId: paneIds[layout.activePane] ?? paneIds[0] };
}
