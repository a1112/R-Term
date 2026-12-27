use serde::{Deserialize, Serialize};

use super::{
    AppShell, PaneLaunch, PaneReconnectSnapshot, PaneReconnectSplit, Tab, TabReconnectSnapshot,
    Workspace,
};

/// Window structure only. The caller supplies one current local launch for every pane.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct WindowLayout {
    workspaces: Vec<WorkspaceLayout>,
    active_workspace: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
struct WorkspaceLayout {
    name: String,
    tabs: Vec<TabLayout>,
    active_tab: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
struct TabLayout {
    title: Option<String>,
    splits: Vec<Option<PaneReconnectSplit>>,
    active_pane: usize,
    pane_activation_order: Vec<usize>,
    zoomed_pane: Option<usize>,
}

impl TabLayout {
    fn capture(tab: &Tab) -> Self {
        let snapshot = TabReconnectSnapshot::from_tab(tab);
        Self {
            title: snapshot.title,
            splits: snapshot.panes.into_iter().map(|pane| pane.split).collect(),
            active_pane: snapshot.active_pane_index,
            pane_activation_order: snapshot.pane_activation_order,
            zoomed_pane: snapshot.zoomed_pane_index,
        }
    }

    fn reconnect(self, launch: &PaneLaunch) -> Option<TabReconnectSnapshot> {
        // A split refers to a pane already placed in the tab. Reject missing
        // parents and cycles before the layout reaches the renderer.
        if self.splits.first() != Some(&None)
            || self
                .splits
                .iter()
                .enumerate()
                .skip(1)
                .any(|(index, split)| split.is_none_or(|split| split.source_pane_index >= index))
        {
            return None;
        }
        Some(TabReconnectSnapshot {
            title: self.title,
            panes: self
                .splits
                .into_iter()
                .map(|split| PaneReconnectSnapshot {
                    launch: launch.clone(),
                    split,
                })
                .collect(),
            active_pane_index: self.active_pane,
            pane_activation_order: self.pane_activation_order,
            zoomed_pane_index: self.zoomed_pane,
        })
    }
}

impl AppShell {
    #[must_use]
    pub fn capture_window_layout(&self) -> WindowLayout {
        WindowLayout {
            active_workspace: self
                .workspaces
                .iter()
                .position(|workspace| workspace.id == self.active_workspace_id)
                .unwrap_or_default(),
            workspaces: self
                .workspaces
                .iter()
                .map(|workspace| WorkspaceLayout {
                    name: workspace.name.clone(),
                    tabs: workspace.tabs.iter().map(TabLayout::capture).collect(),
                    active_tab: workspace
                        .tab_position(workspace.active_tab_id)
                        .unwrap_or_default(),
                })
                .collect(),
        }
    }

    /// Rebuild workspaces, tabs and split relationships with new pane models.
    #[must_use]
    pub fn from_window_layout(layout: WindowLayout, launch: PaneLaunch) -> Option<Self> {
        let mut shell = Self::new(launch);
        shell.workspaces.clear();
        for workspace in layout.workspaces {
            let mut tabs = Vec::with_capacity(workspace.tabs.len());
            for layout in workspace.tabs {
                let snapshot = layout.reconnect(&shell.default_launch)?;
                let pane_ids = (0..snapshot.panes.len())
                    .map(|_| shell.next_pane_id())
                    .collect::<Vec<_>>();
                tabs.push(
                    Tab::from_reconnect_snapshot(shell.next_tab_id(), snapshot, &pane_ids).ok()?,
                );
            }
            let active_tab = tabs.get(workspace.active_tab)?.id();
            let id = shell.next_workspace_id();
            shell
                .workspaces
                .push(Workspace::new(id, workspace.name, tabs, active_tab));
        }
        shell.active_workspace_id = shell.workspaces.get(layout.active_workspace)?.id();
        Some(shell)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_shell::{AppAction, SplitDirection};

    #[test]
    fn layout_round_trip_uses_fresh_launch_configuration() {
        let original = PaneLaunch::local("old-program")
            .with_args(["old-argument"])
            .with_cwd("old-directory")
            .with_environment([("OLD_ENV", "old-value")]);
        let mut shell = AppShell::new(original);
        shell
            .apply_action(AppAction::NewTab { launch: None })
            .unwrap();
        shell
            .apply_action(AppAction::SplitPaneWithSize {
                pane: shell.active_pane_id(),
                direction: SplitDirection::Right,
                launch: None,
                source_size_delta: 7,
            })
            .unwrap();
        let layout = shell.capture_window_layout();
        let encoded = serde_json::to_string(&layout).unwrap();
        assert!(!encoded.contains("old-"));
        let restored = AppShell::from_window_layout(
            serde_json::from_str(&encoded).unwrap(),
            PaneLaunch::local("current-shell"),
        )
        .unwrap();
        assert_eq!(restored.capture_window_layout(), layout);
        assert_eq!(restored.active_tab().panes().len(), 2);
        assert!(
            restored
                .active_tab()
                .panes()
                .iter()
                .all(|pane| pane.launch().program() == "current-shell")
        );
    }

    #[test]
    fn layout_rejects_a_split_with_a_forward_reference() {
        let mut shell = AppShell::new(PaneLaunch::local("shell"));
        shell
            .apply_action(AppAction::SplitPane {
                pane: shell.active_pane_id(),
                direction: SplitDirection::Down,
                launch: None,
            })
            .unwrap();
        let mut layout = shell.capture_window_layout();
        layout.workspaces[0].tabs[0].splits[1]
            .as_mut()
            .unwrap()
            .source_pane_index = 1;
        assert!(AppShell::from_window_layout(layout, PaneLaunch::local("shell")).is_none());
    }
}
