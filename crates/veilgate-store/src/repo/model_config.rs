mod legacy;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use veilgate_config::routing::{
    Defaults, MeasuredAuto, ModelConfig, PrivacyConfig, ProviderConfig, RoutingConfig, Target,
};
use veilgate_config::settings::{AnalysisMode, Settings};
use veilgate_core::model::{Locality, Reasoning};

use crate::secret_box::SecretBox;

pub const MODELS_SETTING: &str = "models";
pub const MAX_MODELS: usize = 50;

/// What a model is for. Only a chat model answers people.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    #[default]
    Chat,
    Analysis,
    Embedding,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredModel {
    /// Names the model in requests to the server; made from the model when it
    /// is missing.
    #[serde(default)]
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub locality: Locality,
    #[serde(default)]
    pub purpose: Purpose,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub reasoning: Reasoning,
    #[serde(default)]
    pub input_cost_per_million: f64,
    #[serde(default)]
    pub output_cost_per_million: f64,
}

impl StoredModel {
    pub fn new(locality: Locality) -> Self {
        Self {
            id: String::new(),
            enabled: true,
            locality,
            purpose: Purpose::Chat,
            base_url: String::new(),
            api_key: String::new(),
            model: String::new(),
            alias: String::new(),
            reasoning: Reasoning::default(),
            input_cost_per_million: 0.0,
            output_cost_per_million: 0.0,
        }
    }

    /// The name people see.
    pub fn public_name(&self) -> &str {
        if self.alias.is_empty() {
            &self.model
        } else {
            &self.alias
        }
    }

    /// Servers on this machine often take any key.
    pub fn complete(&self) -> bool {
        !self.base_url.is_empty()
            && !self.model.is_empty()
            && (!self.api_key.is_empty() || self.locality == Locality::Local)
    }

    pub fn usable(&self) -> bool {
        self.enabled && self.complete()
    }

    fn is_empty(&self) -> bool {
        self.base_url.is_empty() && self.api_key.is_empty() && self.model.is_empty()
    }

    fn target(&self) -> Target {
        Target::provider(&self.id)
    }

    fn provider(&self) -> ProviderConfig {
        ProviderConfig {
            name: self.id.clone(),
            locality: self.locality,
            base_url: Some(self.base_url.clone()),
            api_key: Some(self.api_key.clone()),
            api_key_env: None,
            models: vec![ModelConfig {
                input_cost_per_million: self.input_cost_per_million,
                output_cost_per_million: self.output_cost_per_million,
                reasoning: self.reasoning,
                ..ModelConfig::new(
                    &self.model,
                    (!self.alias.is_empty()).then(|| self.alias.clone()),
                )
            }],
        }
    }

    fn validate(&self) -> Result<(), String> {
        for (name, value, max) in [
            ("base_url", &self.base_url, 500),
            ("api_key", &self.api_key, 500),
            ("model", &self.model, 200),
            ("alias", &self.alias, 100),
        ] {
            if value.chars().count() > max {
                return Err(format!(
                    "{}.{name}: String should have at most {max} characters",
                    self.id
                ));
            }
        }
        if !valid_id(&self.id) {
            return Err(format!(
                "id: String should match pattern '^[a-z0-9][a-z0-9-]{{0,31}}$': {}",
                self.id
            ));
        }
        for cost in [self.input_cost_per_million, self.output_cost_per_million] {
            if !(cost.is_finite() && cost >= 0.0) {
                return Err("Input should be greater than or equal to 0".into());
            }
        }
        // Both read text that is not masked.
        if self.purpose != Purpose::Chat && self.locality != Locality::Local {
            return Err(format!(
                "'{}' can only chat: analysis and embeddings stay on local models",
                self.public_name()
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StoredAnalysisMode {
    #[default]
    Hybrid,
    Llm,
}

/// Every model of the gateway. The order is the one in which the models of a
/// side are tried: the first one that is on is its default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredModels {
    pub models: Vec<StoredModel>,
    pub analysis_mode: StoredAnalysisMode,
    pub show_thinking: bool,
    /// Picks the model by how the answers of each one were received.
    pub learn: bool,
}

impl Default for StoredModels {
    fn default() -> Self {
        Self {
            models: Vec::new(),
            analysis_mode: StoredAnalysisMode::default(),
            show_thinking: true,
            learn: false,
        }
    }
}

impl StoredModels {
    pub fn from_value(data: Value) -> Result<Self, String> {
        Self::parse(data)?.checked()
    }

    fn parse(data: Value) -> Result<Self, String> {
        if legacy::is_legacy(&data) {
            legacy::upgrade(data)
        } else {
            serde_json::from_value(data).map_err(|e| e.to_string())
        }
    }

    /// Gives models without an id one, or says what is wrong with the list.
    pub fn checked(mut self) -> Result<Self, String> {
        self.name_models();
        self.validate()?;
        Ok(self)
    }

    pub fn find(&self, id: &str) -> Option<&StoredModel> {
        self.models.iter().find(|m| m.id == id)
    }

    /// The usable models of a side with this purpose, in the order in which
    /// they are tried.
    pub fn usable(
        &self,
        locality: Locality,
        purpose: Purpose,
    ) -> impl Iterator<Item = &StoredModel> {
        self.models
            .iter()
            .filter(move |m| m.usable() && m.locality == locality && m.purpose == purpose)
    }

    /// Gives every model without an id one that says which model it is.
    fn name_models(&mut self) {
        let mut taken: HashSet<String> = self.models.iter().map(|m| m.id.clone()).collect();
        for model in self.models.iter_mut().filter(|m| m.id.is_empty()) {
            model.id = free_id(&model.model, &taken);
            taken.insert(model.id.clone());
        }
    }

    fn validate(&self) -> Result<(), String> {
        if self.models.len() > MAX_MODELS {
            return Err(format!(
                "models: List should have at most {MAX_MODELS} items"
            ));
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for model in &self.models {
            model.validate()?;
            if !ids.insert(&model.id) {
                return Err("Model ids must be different".into());
            }
            let name = model.public_name();
            if model.purpose == Purpose::Chat
                && !name.is_empty()
                && !names.insert((model.locality, name))
            {
                return Err(format!(
                    "Two {} models are called '{name}'; give one of them another name",
                    model.locality.as_str()
                ));
            }
        }
        Ok(())
    }

    fn map_keys(mut self, change: impl Fn(&str) -> String) -> Self {
        for model in &mut self.models {
            model.api_key = change(&model.api_key);
        }
        self
    }
}

fn default_true() -> bool {
    true
}

fn valid_id(id: &str) -> bool {
    id.len() <= 32
        && id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `models/Gemini-2.5:pro` becomes `gemini-2-5-pro`, or `gemini-2-5-pro-2`
/// when that one is taken.
fn free_id(model: &str, taken: &HashSet<String>) -> String {
    let words: Vec<String> = (model.rsplit('/').next().unwrap_or_default())
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let mut base: String = words.join("-").chars().take(28).collect();
    base.truncate(base.trim_end_matches('-').len());
    if base.is_empty() {
        base = "model".into();
    }
    first_free(&base, "-", |id| !taken.contains(id))
}

/// `base`, or the first of `base 2`, `base 3` … that is free.
fn first_free(base: &str, separator: &str, free: impl Fn(&str) -> bool) -> String {
    std::iter::once(base.to_string())
        .chain((2..).map(|n| format!("{base}{separator}{n}")))
        .find(|name| free(name))
        .expect("numbers do not run out")
}

pub fn sealed(stored: &StoredModels, sealer: &SecretBox) -> Value {
    let sealed = stored.clone().map_keys(|key| sealer.seal(key));
    serde_json::to_value(sealed).unwrap_or(Value::Null)
}

pub fn unsealed(data: Value, sealer: &SecretBox) -> Result<StoredModels, String> {
    StoredModels::parse(data)?
        .map_keys(|key| sealer.open(key))
        .checked()
}

/// The local and the cloud model that the environment names.
pub fn from_settings(settings: &Settings) -> StoredModels {
    let local = StoredModel {
        id: "local".into(),
        base_url: settings.local_base_url.clone(),
        api_key: match settings.local_api_key.as_str() {
            "local" => String::new(),
            key => key.into(),
        },
        model: settings.local_model.clone(),
        alias: settings.local_model_alias.clone(),
        ..StoredModel::new(Locality::Local)
    };
    let cloud = StoredModel {
        id: "cloud".into(),
        base_url: match settings.cloud_base_url.as_str() {
            "" if !settings.cloud_api_key.is_empty() => "https://api.openai.com/v1".into(),
            url => url.into(),
        },
        api_key: settings.cloud_api_key.clone(),
        model: settings.cloud_model.clone(),
        alias: settings.cloud_model_alias.clone(),
        ..StoredModel::new(Locality::Cloud)
    };
    StoredModels {
        models: [local, cloud]
            .into_iter()
            .filter(|m| !m.model.is_empty())
            .map(|m| StoredModel {
                enabled: m.complete(),
                ..m
            })
            .collect(),
        analysis_mode: match settings.analysis_mode {
            AnalysisMode::Llm => StoredAnalysisMode::Llm,
            _ => StoredAnalysisMode::Hybrid,
        },
        show_thinking: true,
        learn: false,
    }
}

/// Without a local chat model there is no `defaults.local`: nothing can be
/// answered yet.
pub fn to_routing(stored: &StoredModels) -> RoutingConfig {
    let chain = |locality, purpose| -> Vec<Target> {
        stored
            .usable(locality, purpose)
            .map(StoredModel::target)
            .collect()
    };
    let local = chain(Locality::Local, Purpose::Chat);
    RoutingConfig {
        providers: stored
            .models
            .iter()
            .filter(|m| m.usable())
            .map(StoredModel::provider)
            .collect(),
        defaults: Defaults {
            local: local.clone(),
            cloud: chain(Locality::Cloud, Purpose::Chat),
        },
        // The local chat models step in for the ones kept for the analysis.
        analysis: [chain(Locality::Local, Purpose::Analysis), local].concat(),
        // Vectors of different models cannot be compared, so nothing stands in.
        embedding: chain(Locality::Local, Purpose::Embedding)
            .into_iter()
            .next(),
        privacy: PrivacyConfig::default(),
        show_thinking: stored.show_thinking,
        measured_auto: stored.learn.then(MeasuredAuto::learned),
    }
}

fn key_hint(key: &str) -> String {
    let count = key.chars().count();
    if count > 8 {
        let tail: String = key.chars().skip(count - 4).collect();
        format!("…{tail}")
    } else if key.is_empty() {
        String::new()
    } else {
        "set".into()
    }
}

/// What the Models page shows: everything but the keys.
pub fn public_view(stored: &StoredModels) -> Value {
    let mut view = serde_json::to_value(stored).unwrap_or(Value::Null);
    let shown = view["models"].as_array_mut().into_iter().flatten();
    for (shown, model) in shown.zip(&stored.models) {
        if let Some(fields) = shown.as_object_mut() {
            fields.remove("api_key");
            fields.insert("has_api_key".into(), json!(!model.api_key.is_empty()));
            fields.insert("api_key_hint".into(), json!(key_hint(&model.api_key)));
        }
    }
    view
}
