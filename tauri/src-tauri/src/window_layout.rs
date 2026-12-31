use serde::{Deserialize, Serialize};

const MAX_WINDOW_PANES: usize = 8;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowLayout {
    tabs: Vec<TabLayout>,
    active_tab: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TabLayout {
    root: LayoutNode,
    active_pane: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<ShellProfile>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum ShellProfile {
    WindowsCmd,
    WindowsPowershell,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum LayoutNode {
    Pane,
    Split {
        direction: SplitDirection,
        ratio: f64,
        first: Box<Self>,
        second: Box<Self>,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SplitDirection {
    Horizontal,
    Vertical,
}

impl WindowLayout {
    pub fn is_valid(&self) -> bool {
        if self.active_tab >= self.tabs.len() || self.tabs.len() > MAX_WINDOW_PANES {
            return false;
        }
        let mut remaining = MAX_WINDOW_PANES;
        for tab in &self.tabs {
            if tab
                .title
                .as_ref()
                .is_some_and(|title| title.len() > 512 || title.chars().any(char::is_control))
            {
                return false;
            }
            let Some(panes) = tab.root.count_panes(remaining) else {
                return false;
            };
            if tab.active_pane >= panes {
                return false;
            }
            remaining -= panes;
        }
        true
    }
}

impl LayoutNode {
    fn count_panes(&self, budget: usize) -> Option<usize> {
        match self {
            Self::Pane => (budget >= 1).then_some(1),
            Self::Split {
                ratio,
                first,
                second,
                ..
            } if budget >= 2 && (0.2..=0.8).contains(ratio) => {
                let first_count = first.count_panes(budget - 1)?;
                Some(first_count + second.count_panes(budget - first_count)?)
            }
            Self::Split { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn layout_round_trips_split_direction_ratio_and_selection() {
        let layout = json!({ "activeTab": 0, "tabs": [{ "activePane": 1, "root": {
            "kind": "split", "direction": "vertical", "ratio": 0.65,
            "first": { "kind": "pane" }, "second": { "kind": "pane" }
        }}] });
        let decoded: WindowLayout = from_value(layout.clone()).unwrap();
        assert!(decoded.is_valid());
        assert_eq!(to_value(decoded).unwrap(), layout);
    }

    #[test]
    fn desktop_tab_restores_only_supported_profiles_and_plain_titles() {
        let mut data = json!({"activeTab": 0, "tabs": [{
            "activePane": 0, "root": {"kind":"pane"}, "title": "本地会话", "profile": "windows-powershell"
        }]});
        let layout: WindowLayout = from_value(data.clone()).unwrap();
        assert!(layout.is_valid());
        assert_eq!(to_value(layout).unwrap(), data);
        data["tabs"][0]["profile"] = json!("other-command");
        assert!(from_value::<WindowLayout>(data.clone()).is_err());
        data["tabs"][0]["profile"] = json!("windows-cmd");
        data["tabs"][0]["title"] = json!("one\ntwo");
        assert!(!from_value::<WindowLayout>(data).unwrap().is_valid());
    }

    #[test]
    fn rejects_missing_selection_and_excess_panes() {
        let mut layout: WindowLayout = from_value(json!({ "activeTab": 0, "tabs": [{
            "activePane": 1, "root": { "kind": "pane" }
        }] }))
        .unwrap();
        assert!(!layout.is_valid());
        layout.tabs[0].active_pane = 0;
        layout.tabs = vec![layout.tabs[0].clone(); MAX_WINDOW_PANES + 1];
        assert!(!layout.is_valid());
    }
}
