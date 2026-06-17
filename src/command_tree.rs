use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct CommandTree {
    pub version: u32,
    pub endpoint: String,
    pub resources: Vec<Resource>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Resource {
    pub name: String,
    pub ops: Vec<Operation>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Operation {
    pub name: String,
    pub method: String,
    pub path: String,
    pub content_type: Option<String>,
    pub response_binary: bool,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub args: Vec<ArgDef>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ArgDef {
    pub name: String,
    pub flag: String,
    pub source: String,
    pub required: bool,
    pub kind: String,
    pub item_kind: Option<String>,
    pub description: Option<String>,
    pub enum_values: Option<Vec<String>>,
}

pub fn load_command_tree() -> CommandTree {
    let raw = include_str!("../schemas/command_tree.json");
    serde_json::from_str(raw).expect("invalid command_tree.json")
}
