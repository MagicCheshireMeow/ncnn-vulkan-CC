

pub mod defaults;
pub mod migrate;
pub mod store;

pub use defaults::{deep_merge, default_update_manager_value, UpdateManager};
pub use store::ConfigStore;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};


#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(flatten)]
    pub data: Map<String, Value>,
}

impl Config {

    pub fn new() -> Self {
        Self::default()
    }


    pub fn from_value(value: Value) -> Self {
        match value {
            Value::Object(map) => Self { data: map },
            _ => Self::default(),
        }
    }


    pub fn as_value(&self) -> Value {
        Value::Object(self.data.clone())
    }


    pub fn update_manager(&self) -> Option<&Value> {
        self.data.get("updateManager")
    }


    pub fn update_manager_mut(&mut self) -> &mut Value {
        if !self.data.contains_key("updateManager") {
            self.data
                .insert("updateManager".into(), Value::Object(Map::new()));
        }
        self.data
            .get_mut("updateManager")
            .expect("刚插入的键必然存在")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn config_preserves_top_level_unknown_fields() {
        let raw = json!({
            "updateManager": {"source": "modelscope"},
            "customRootKey": {"keep": [1, 2, 3]},
        });
        let cfg = Config::from_value(raw);
        assert_eq!(cfg.as_value()["customRootKey"]["keep"], json!([1, 2, 3]));
        assert_eq!(cfg.update_manager().unwrap()["source"], "modelscope");

        let mut cfg = Config::new();
        cfg.update_manager_mut()["probe"] = json!(true);
        assert_eq!(cfg.update_manager().unwrap()["probe"], true);
    }

    #[test]
    fn config_non_object_input_degrades_to_empty() {
        assert_eq!(Config::from_value(json!(42)).as_value(), json!({}));
        assert_eq!(Config::from_value(json!("bad")).as_value(), json!({}));
    }
}
