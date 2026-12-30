//! The settings the catalogue is judged by, declared on the delegation chain as the host starts
//! (docs/catalogue.md, 「The settings」).

use serde::Deserialize;
use serde_json::{Value, json};

use super::registries::Registry;

#[derive(Deserialize)]
struct Declared {
  kind: Vec<Value>,
}

/// The body of each kind: the organisation's, and one switch per registry this build carries an adapter for.
pub(crate) fn kinds() -> Vec<Value> {
  let declared: Declared =
    toml::from_str(include_str!("settings.toml")).expect("the built-in settings.toml reads");
  let registries = Registry::ALL.map(|registry| {
    json!({
      "key": registry.attached_key(),
      "description": format!(
        "Whether the store searches and installs from {} under this link: a link turns the registry off for \
         everyone below it; none turns it back on.",
        registry.title()
      ),
      "shape": "flag",
      "choices": [],
      "mode": "narrowing",
      "rules": true,
      "levels": ["platform", "unit"],
      "unitPermission": "manage",
      "personWriter": "heads",
      "default": registry.attached_by_default(),
    })
  });

  declared.kind.into_iter().chain(registries).collect()
}
