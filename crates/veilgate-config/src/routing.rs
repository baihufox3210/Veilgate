use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};
use veilgate_core::model::{Locality, Reasoning};

use crate::settings::{ConfigError, invalid};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelCapability {
    Image,
    Audio,
    File,
    Tools,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelConfig {
    pub id: String,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub input_cost_per_million: f64,
    #[serde(default)]
    pub output_cost_per_million: f64,
    #[serde(default)]
    pub reasoning: Reasoning,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Vec<ModelCapability>>,
}

impl ModelConfig {
    pub fn new(id: impl Into<String>, alias: Option<String>) -> Self {
        Self {
            id: id.into(),
            alias,
            input_cost_per_million: 0.0,
            output_cost_per_million: 0.0,
            reasoning: Reasoning::default(),
            capabilities: None,
        }
    }

    pub fn public_id(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.id)
    }

    pub fn answers_to(&self, name: &str) -> bool {
        name == self.id || self.alias.as_deref() == Some(name)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub name: String,
    pub locality: Locality,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub api_key_env: Option<String>,
    pub models: Vec<ModelConfig>,
}

impl ProviderConfig {
    pub fn resolved_api_key(&self) -> String {
        if let Some(env) = self.api_key_env.as_deref().filter(|e| !e.is_empty()) {
            return std::env::var(env).unwrap_or_default();
        }
        match self.api_key.as_deref().filter(|k| !k.is_empty()) {
            Some(key) => key.to_string(),
            None if self.locality == Locality::Local => "local".to_string(),
            None => String::new(),
        }
    }

    pub fn model(&self, model_id: &str) -> Option<&ModelConfig> {
        self.models.iter().find(|m| m.answers_to(model_id))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub provider: String,
    #[serde(default)]
    pub model: Option<String>,
}

impl Target {
    pub fn provider(name: &str) -> Self {
        Self {
            provider: name.into(),
            model: None,
        }
    }
}

/// The models of each side that answer without being asked for by name. The
/// first one is used, and the next one when it does not respond.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Defaults {
    #[serde(deserialize_with = "one_or_many")]
    pub local: Vec<Target>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub cloud: Vec<Target>,
}

impl Defaults {
    pub fn on(&self, locality: Locality) -> &[Target] {
        match locality {
            Locality::Local => &self.local,
            Locality::Cloud => &self.cloud,
        }
    }
}

/// `local: {provider: ollama}` is short for a list with one entry.
fn one_or_many<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Target>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Targets {
        Many(Vec<Target>),
        One(Target),
    }
    Ok(match Option::<Targets>::deserialize(deserializer)? {
        None => Vec::new(),
        Some(Targets::One(target)) => vec![target],
        Some(Targets::Many(targets)) => targets,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PrivacyConfig {
    #[serde(default)]
    pub never_cloud: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasuredRoute {
    pub provider: String,
    pub model: String,
    pub intent: String,
    pub samples: u64,
    pub quality: f64,
    pub generation_cost_usd: f64,
    pub first_text_p95_ms: f64,
    pub max_context_chars: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasuredAuto {
    pub min_samples: u64,
    pub min_quality: f64,
    pub max_first_text_p95_ms: f64,
    #[serde(default)]
    pub profiles: Vec<MeasuredRoute>,
    /// Also measures every model by how its answers are received, and tries
    /// the next one when a model does badly at a kind of task.
    #[serde(default)]
    pub learn: bool,
}

impl MeasuredAuto {
    /// Everything that is known comes from past answers.
    pub fn learned() -> Self {
        Self {
            min_samples: 5,
            min_quality: 0.7,
            max_first_text_p95_ms: 20_000.0,
            profiles: Vec::new(),
            learn: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutingConfig {
    pub providers: Vec<ProviderConfig>,
    pub defaults: Defaults,
    /// Looks for personal data before anything leaves. The next one is asked
    /// when the first cannot answer.
    #[serde(deserialize_with = "one_or_many")]
    pub analysis: Vec<Target>,
    /// Answers `/v1/embeddings` only, never a chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding: Option<Target>,
    #[serde(default)]
    pub privacy: PrivacyConfig,
    #[serde(default = "default_true")]
    pub show_thinking: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_auto: Option<MeasuredAuto>,
}

impl RoutingConfig {
    pub fn from_value(value: serde_json::Value) -> Result<Self, ConfigError> {
        let config: Self = serde_json::from_value(value).map_err(|e| invalid(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    pub fn from_yaml(text: &str) -> Result<Self, ConfigError> {
        let config: Self = serde_yaml::from_str(text).map_err(|e| invalid(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.providers.is_empty() {
            return Err(invalid("providers: List should have at least 1 item"));
        }
        for provider in &self.providers {
            if provider.name.is_empty() {
                return Err(invalid(
                    "providers.name: String should have at least 1 character",
                ));
            }
            if provider.models.is_empty() {
                return Err(invalid(
                    "providers.models: List should have at least 1 item",
                ));
            }
            for model in &provider.models {
                if model.id.is_empty() || model.alias.as_deref() == Some("") {
                    return Err(invalid(
                        "providers.models: id and alias need at least 1 character",
                    ));
                }
                if model.input_cost_per_million < 0.0 || model.output_cost_per_million < 0.0 {
                    return Err(invalid(
                        "providers.models: cost should be greater than or equal to 0",
                    ));
                }
            }
        }

        let mut names = HashSet::new();
        if !self.providers.iter().all(|p| names.insert(p.name.as_str())) {
            return Err(invalid("Provider names must be unique"));
        }

        self.validate_targets()?;

        if let Some(auto) = &self.measured_auto {
            if auto.min_samples == 0
                || !(0.0..=1.0).contains(&auto.min_quality)
                || !auto.max_first_text_p95_ms.is_finite()
                || auto.max_first_text_p95_ms <= 0.0
                || (auto.profiles.is_empty() && !auto.learn)
            {
                return Err(invalid(
                    "measured_auto: invalid thresholds or empty profiles",
                ));
            }
            let mut profiles = HashSet::new();
            for profile in &auto.profiles {
                let model = self
                    .provider(&profile.provider)
                    .and_then(|provider| provider.model(&profile.model))
                    .ok_or_else(|| invalid("measured_auto: unknown profile provider or model"))?;
                if !matches!(
                    profile.intent.as_str(),
                    "summarize"
                        | "translate"
                        | "rewrite"
                        | "extract"
                        | "explain"
                        | "create"
                        | "compare"
                ) {
                    return Err(invalid(
                        "measured_auto: unsupported intent for evidence strategy",
                    ));
                }
                if profile.intent.is_empty()
                    || profile.samples == 0
                    || profile.max_context_chars == 0
                    || !(0.0..=1.0).contains(&profile.quality)
                    || !profile.generation_cost_usd.is_finite()
                    || profile.generation_cost_usd < 0.0
                    || !profile.first_text_p95_ms.is_finite()
                    || profile.first_text_p95_ms <= 0.0
                    || !profiles.insert((&profile.provider, &model.id, &profile.intent))
                {
                    return Err(invalid("measured_auto: invalid or duplicate model profile"));
                }
            }
        }

        Ok(())
    }

    fn validate_targets(&self) -> Result<(), ConfigError> {
        if self.defaults.local.is_empty() {
            return Err(invalid("defaults.local: name at least one model"));
        }
        if self.analysis.is_empty() {
            return Err(invalid("analysis: name at least one model"));
        }
        let one = |target| std::slice::from_ref(target);
        let places = [
            (
                "defaults.local",
                self.defaults.local.as_slice(),
                Locality::Local,
            ),
            ("defaults.cloud", &self.defaults.cloud, Locality::Cloud),
            // Both see text that is not masked.
            ("analysis", &self.analysis, Locality::Local),
            (
                "embedding",
                self.embedding.as_ref().map_or(&[], one),
                Locality::Local,
            ),
        ];
        for (place, targets, locality) in places {
            let mut models = HashSet::new();
            for target in targets {
                let provider = self.provider(&target.provider).ok_or_else(|| {
                    invalid(format!("{place}: unknown provider '{}'", target.provider))
                })?;
                let Some((_, model)) = self.resolve(target) else {
                    return Err(invalid(format!(
                        "{place}: provider '{}' has no model '{}'",
                        provider.name,
                        target.model.as_deref().unwrap_or_default()
                    )));
                };
                if provider.locality != locality {
                    return Err(invalid(format!(
                        "{place} must use a {} provider",
                        locality.as_str()
                    )));
                }
                if !models.insert((&provider.name, &model.id)) {
                    return Err(invalid(format!(
                        "{place}: '{}' is listed twice",
                        model.public_id()
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn provider(&self, name: &str) -> Option<&ProviderConfig> {
        self.providers.iter().find(|p| p.name == name)
    }

    pub fn resolve(&self, target: &Target) -> Option<(&ProviderConfig, &ModelConfig)> {
        let provider = self.provider(&target.provider)?;
        let model = match &target.model {
            Some(name) => provider.model(name)?,
            None => provider.models.first()?,
        };
        Some((provider, model))
    }

    /// Every model that can answer a chat. One that is only named under
    /// `analysis` or `embedding` is kept for that.
    pub fn chat_models(&self) -> impl Iterator<Item = (&ProviderConfig, &ModelConfig)> {
        let resolved = |target| self.resolve(target).map(|(p, m)| (&p.name, &m.id));
        let chats: HashSet<_> = (self.defaults.local.iter())
            .chain(&self.defaults.cloud)
            .filter_map(resolved)
            .collect();
        let helpers: HashSet<_> = self
            .analysis
            .iter()
            .chain(&self.embedding)
            .filter_map(resolved)
            .filter(|model| !chats.contains(model))
            .collect();
        self.providers
            .iter()
            .flat_map(|p| p.models.iter().map(move |m| (p, m)))
            .filter(move |(p, m)| !helpers.contains(&(&p.name, &m.id)))
    }

    /// The model people know by this name, or the one a server knows by it.
    /// Servers may use one name for different models; the names people see are
    /// their own on each side.
    pub fn find_model(
        &self,
        name: &str,
        locality: Option<Locality>,
    ) -> Option<(&ProviderConfig, &ModelConfig)> {
        let on_side = |p: &ProviderConfig| locality.is_none_or(|side| p.locality == side);
        let find = |known: fn(&ModelConfig, &str) -> bool| {
            self.chat_models()
                .find(|(p, m)| on_side(p) && known(m, name))
        };
        find(|m, name| m.public_id() == name).or_else(|| find(|m, name| m.id == name))
    }
}

pub fn load_routing_config(path: impl AsRef<Path>) -> Result<RoutingConfig, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|e| invalid(e.to_string()))?;
    RoutingConfig::from_yaml(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn base() -> Value {
        json!({
            "providers": [
                {"name": "ollama", "locality": "local", "models": [{"id": "qwen"}]},
                {"name": "gemini", "locality": "cloud", "api_key": "k",
                 "models": [{"id": "flash", "output_cost_per_million": 2.5}, {"id": "pro"}]},
            ],
            "defaults": {"local": {"provider": "ollama"}, "cloud": {"provider": "gemini"}},
            "analysis": {"provider": "ollama"},
            "privacy": {"never_cloud": ["taiwan_id"]},
        })
    }

    fn config(overrides: Value) -> Result<RoutingConfig, ConfigError> {
        let mut data = base();
        for (key, value) in overrides.as_object().unwrap() {
            data[key] = value.clone();
        }
        RoutingConfig::from_value(data)
    }

    #[test]
    fn example_file_is_valid() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../routing.example.yaml");
        let loaded = load_routing_config(path).unwrap();
        assert_eq!(
            loaded.find_model("gemini-2.5-pro", None).unwrap().0.name,
            "gemini"
        );
    }

    #[test]
    fn invalid_configs_are_rejected() {
        let cases = [
            (
                json!({"analysis": {"provider": "gemini"}}),
                "analysis must use a local provider",
            ),
            (
                json!({"defaults": {"local": {"provider": "gemini"}}}),
                "defaults.local must use",
            ),
            (json!({"rules": []}), "unknown field `rules`"),
            (
                json!({"defaults": {"local": {"provider": "ollama", "model": "ultra"}}}),
                "has no model 'ultra'",
            ),
        ];
        for (overrides, message) in cases {
            let error = config(overrides).unwrap_err().to_string();
            assert!(error.contains(message), "{error:?} lacks {message:?}");
        }
    }

    #[test]
    fn duplicate_provider_names_are_rejected() {
        let provider = json!({"name": "a", "locality": "local", "models": [{"id": "m"}]});
        let error = config(json!({"providers": [provider.clone(), provider]}))
            .unwrap_err()
            .to_string();
        assert!(error.contains("unique"));
    }

    #[test]
    fn a_side_can_have_several_defaults() {
        let targets = json!([{"provider": "gemini"}, {"provider": "gemini", "model": "pro"}]);
        let several = config(json!({
            "defaults": {"local": {"provider": "ollama"}, "cloud": targets},
        }))
        .unwrap();
        let names: Vec<_> = several
            .defaults
            .cloud
            .iter()
            .map(|t| several.resolve(t).unwrap().1.id.as_str())
            .collect();
        assert_eq!(names, ["flash", "pro"]);
        assert_eq!(several.defaults.local.len(), 1);

        let none =
            config(json!({"defaults": {"local": {"provider": "ollama"}, "cloud": null}})).unwrap();
        assert!(none.defaults.cloud.is_empty());

        let twice = json!([{"provider": "gemini"}, {"provider": "gemini", "model": "flash"}]);
        let error = config(json!({"defaults": {"local": {"provider": "ollama"}, "cloud": twice}}))
            .unwrap_err();
        assert!(error.to_string().contains("'flash' is listed twice"));
    }

    #[test]
    fn a_name_people_see_wins_over_a_name_on_a_server() {
        let found = config(json!({"providers": [
            {"name": "ollama", "locality": "local", "models": [{"id": "qwen", "alias": "fast"}, {"id": "nomic"}]},
            {"name": "second", "locality": "local", "models": [{"id": "qwen"}]},
            {"name": "gemini", "locality": "cloud", "api_key": "k", "models": [{"id": "qwen"}]},
        ], "embedding": {"provider": "ollama", "model": "nomic"}}))
        .unwrap();
        let provider = |name, side| found.find_model(name, side).map(|(p, _)| p.name.as_str());
        assert_eq!(provider("qwen", None), Some("second"));
        assert_eq!(provider("fast", None), Some("ollama"));
        assert_eq!(provider("qwen", Some(Locality::Cloud)), Some("gemini"));
        assert_eq!(provider("fast", Some(Locality::Cloud)), None);
        // It makes no answers, so it cannot be asked for one.
        assert_eq!(provider("nomic", None), None);
    }

    #[test]
    fn the_analysis_may_have_several_models_of_its_own_side() {
        let analysis = |targets: Value| config(json!({"analysis": targets}));
        let ollama = json!({"provider": "ollama"});
        assert_eq!(analysis(ollama.clone()).unwrap().analysis.len(), 1);
        for (targets, problem) in [
            (json!([]), "analysis: name at least one model"),
            (json!([ollama, ollama]), "is listed twice"),
            (
                json!([ollama, {"provider": "gemini"}]),
                "analysis must use a local provider",
            ),
        ] {
            let error = analysis(targets).unwrap_err().to_string();
            assert!(error.contains(problem), "{error}");
        }
    }

    #[test]
    fn a_model_kept_for_the_analysis_does_not_chat() {
        let models = json!([
            {"name": "ollama", "locality": "local", "models": [{"id": "qwen"}, {"id": "small"}]},
        ]);
        let chats = |analysis: &str| {
            config(json!({
                "providers": models,
                "defaults": {"local": {"provider": "ollama"}},
                "analysis": {"provider": "ollama", "model": analysis},
            }))
            .unwrap()
            .chat_models()
            .map(|(_, m)| m.id.clone())
            .collect::<Vec<_>>()
        };
        assert_eq!(chats("small"), ["qwen"]);
        assert_eq!(chats("qwen"), ["qwen", "small"]);
    }

    #[test]
    fn empty_yaml_is_rejected() {
        assert!(RoutingConfig::from_yaml("").is_err());
    }
}
