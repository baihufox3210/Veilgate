//! The models that can answer, and which of them was asked for.

use serde_json::Value;

use crate::types::Provider;

/// A model that can answer a chat. The first one of a side is its default, and
/// the others stand in for it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelOption {
    pub name: String,
    pub side: Provider,
}

impl ModelOption {
    pub fn list(config: &Value) -> Option<Vec<Self>> {
        let models = config["models"].as_array()?;
        Some(
            models
                .iter()
                .filter_map(|model| {
                    Some(Self {
                        name: model["name"].as_str()?.to_string(),
                        side: Provider::from_name(model["locality"].as_str()?),
                    })
                })
                .collect(),
        )
    }
}

pub fn first_on(models: &[ModelOption], side: Provider) -> Option<&str> {
    models
        .iter()
        .find(|m| m.side == side)
        .map(|m| m.name.as_str())
}

/// Who should answer. Written down as `auto`, `local` or `cloud:gemini-pro`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Choice {
    #[default]
    Auto,
    /// Any model of this side.
    Side(Provider),
    /// This model and no other.
    Model(Provider, String),
}

impl Choice {
    pub fn read(text: &str) -> Self {
        let (side, name) = text.split_once(':').unwrap_or((text, ""));
        let side = match side {
            "local" => Provider::Local,
            "cloud" => Provider::Cloud,
            _ => return Self::Auto,
        };
        if name.is_empty() {
            Self::Side(side)
        } else {
            Self::Model(side, name.into())
        }
    }

    pub fn write(&self) -> String {
        match self {
            Self::Model(side, name) => format!("{}:{name}", side.name()),
            _ => self.selection().into(),
        }
    }

    pub fn side(&self) -> Option<Provider> {
        match self {
            Self::Auto => None,
            Self::Side(side) | Self::Model(side, _) => Some(*side),
        }
    }

    pub fn model(&self) -> Option<&str> {
        match self {
            Self::Model(_, name) => Some(name),
            _ => None,
        }
    }

    /// What the gateway calls the side, and the class of its mark.
    pub fn selection(&self) -> &'static str {
        self.side().map_or("auto", Provider::name)
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Auto => "Auto",
            Self::Side(side) => side.label(),
            Self::Model(_, name) => name,
        }
    }

    /// The same choice, or the nearest one that is still there. What was kept
    /// on this machine stays on it when its model is gone.
    pub fn among(self, models: &[ModelOption]) -> Self {
        let Some(side) = self.side() else {
            return self;
        };
        let there = |name: &str| models.iter().any(|m| m.side == side && m.name == name);
        if self.model().is_some_and(there) {
            self
        } else if side == Provider::Local || first_on(models, side).is_some() {
            Self::Side(side)
        } else {
            Self::Auto
        }
    }

    /// The model of a side that would be tried first.
    pub fn first_on<'a>(&'a self, side: Provider, models: &'a [ModelOption]) -> Option<&'a str> {
        match self {
            Self::Model(own, name) if *own == side => Some(name),
            _ => first_on(models, side),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn models() -> Vec<ModelOption> {
        ModelOption::list(&json!({"models": [
            {"name": "qwen", "locality": "local"},
            {"name": "llama", "locality": "local"},
            {"name": "flash", "locality": "cloud"},
        ]}))
        .unwrap()
    }

    #[test]
    fn a_choice_is_read_as_it_was_written() {
        for text in [
            "auto",
            "local",
            "cloud",
            "local:qwen3:8b",
            "cloud:models/pro",
        ] {
            assert_eq!(Choice::read(text).write(), text);
        }
        let named = Choice::read("local:qwen3:8b");
        assert_eq!((named.selection(), named.label()), ("local", "qwen3:8b"));
        assert_eq!(Choice::read("nonsense"), Choice::Auto);
        assert_eq!(Choice::read("cloud").label(), "Cloud");
    }

    #[test]
    fn a_model_that_is_gone_leaves_its_side() {
        let left = |text: &str, models: &[ModelOption]| Choice::read(text).among(models).write();
        assert_eq!(left("local:llama", &models()), "local:llama");
        assert_eq!(left("local:gone", &models()), "local");
        assert_eq!(left("cloud:gone", &models()), "cloud");
        // A name only counts on its own side.
        assert_eq!(left("cloud:llama", &models()), "cloud");
        let only_local = &models()[..2];
        assert_eq!(left("cloud:flash", only_local), "auto");
        assert_eq!(left("cloud", only_local), "auto");
        assert_eq!(left("local:gone", &[]), "local");
    }

    #[test]
    fn the_first_model_of_a_side_is_tried_first() {
        let models = models();
        let first = |text: &str, side| Choice::read(text).first_on(side, &models).map(String::from);
        assert_eq!(first("auto", Provider::Local).as_deref(), Some("qwen"));
        assert_eq!(
            first("local:llama", Provider::Local).as_deref(),
            Some("llama")
        );
        assert_eq!(
            first("local:llama", Provider::Cloud).as_deref(),
            Some("flash")
        );
    }
}
