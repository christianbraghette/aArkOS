// SPDX-License-Identifier: GPL-3.0-or-later
//! The JSON a plugin and the host exchange (docs/plan-pocket-ui.md,
//! "ABI"). The same types are in the SDK (src/plugin-sdk).

use serde::{Deserialize, Serialize};

/// A control, as `ui::pocket::page::Control`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Control {
    Action,
    Open(Option<String>),
    Choice { options: Vec<String>, index: usize },
    Toggle(bool),
    Level { value: i32, step: i32 },
    Info(String),
    Detail(String),
    Mark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub sub: Option<String>,
    /// a built-in icon, or one of the plugin's icons.txt
    #[serde(default)]
    pub icon: Option<String>,
    pub control: Control,
    #[serde(default)]
    pub help: Option<String>,
    /// place in the slot: lower first (plugins: 1000 and up)
    #[serde(default = "default_order")]
    pub order: i32,
}

fn default_order() -> i32 {
    1000
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Info {
    #[serde(default)]
    pub kicker: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub line: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    List,
    Grid,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Event {
    Activate,
    Changed(Control),
}

/// host -> plugin
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Msg {
    Items { slot: String },
    Info { slot: String, id: String },
    Event { slot: String, id: String, event: Event },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Open {
    pub id: String,
    pub title: String,
    #[serde(default = "default_layout")]
    pub layout: Layout,
}

fn default_layout() -> Layout {
    Layout::List
}

/// plugin -> host, for an event
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reply {
    None,
    Refresh,
    Toast(String),
    Error(String),
    Open(Open),
    Close,
    Run(Vec<String>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shapes() {
        let it: Item = serde_json::from_str(
            r#"{"id":"a","label":"A","control":{"choice":{"options":["x","y"],"index":1}}}"#,
        )
        .unwrap();
        assert_eq!(it.control, Control::Choice { options: vec!["x".into(), "y".into()], index: 1 });
        assert_eq!(it.order, 1000);
        let c: Control = serde_json::from_str(r#""action""#).unwrap();
        assert_eq!(c, Control::Action);
        let c: Control = serde_json::from_str(r#"{"open":null}"#).unwrap();
        assert_eq!(c, Control::Open(None));
        let r: Reply = serde_json::from_str(r#"{"toast":"hi"}"#).unwrap();
        assert_eq!(r, Reply::Toast("hi".into()));
        let r: Reply = serde_json::from_str(r#""refresh""#).unwrap();
        assert_eq!(r, Reply::Refresh);
        let m = Msg::Event { slot: "s".into(), id: "i".into(), event: Event::Changed(Control::Toggle(true)) };
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"op":"event","slot":"s","id":"i","event":{"changed":{"toggle":true}}}"#
        );
    }
}
