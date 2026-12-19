use std::collections::HashSet;

use veilgate_config::routing::{ModelConfig, ProviderConfig, RoutingConfig, Target};
use veilgate_core::GatewayError;
use veilgate_core::model::Locality;
use veilgate_privacy::schemas::RequestAnalysis;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Selection {
    #[default]
    Auto,
    Local,
    Cloud,
}

impl Selection {
    fn manual(self) -> Option<(Locality, &'static str)> {
        match self {
            Self::Auto => None,
            Self::Local => Some((Locality::Local, "Local")),
            Self::Cloud => Some((Locality::Cloud, "Cloud")),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub provider: ProviderConfig,
    pub model: ModelConfig,
    pub reason: String,
    pub rule: Option<String>,
}

impl Route {
    pub fn locality(&self) -> Locality {
        self.provider.locality
    }
}

#[derive(Debug, Clone)]
pub struct RuleEngine {
    config: RoutingConfig,
    available: HashSet<String>,
}

impl RuleEngine {
    pub fn new(config: RoutingConfig) -> Self {
        let available = config.providers.iter().map(|p| p.name.clone()).collect();
        Self { config, available }
    }

    pub fn with_available(config: RoutingConfig, available: HashSet<String>) -> Self {
        Self { config, available }
    }

    pub fn config(&self) -> &RoutingConfig {
        &self.config
    }

    pub fn is_available(&self, provider: &str) -> bool {
        self.available.contains(provider)
    }

    fn route_for(&self, target: &Target, reason: String, rule: Option<String>) -> Option<Route> {
        let (provider, model) = self.config.resolve(target)?;
        Some(Route {
            provider: provider.clone(),
            model: model.clone(),
            reason,
            rule,
        })
    }

    fn local_default(&self) -> Result<Route, GatewayError> {
        self.default_route(Locality::Local).ok_or_else(|| {
            GatewayError::ProviderUnavailable("Local provider is unavailable".into())
        })
    }

    pub fn default_route(&self, locality: Locality) -> Option<Route> {
        let target = match locality {
            Locality::Local => Some(&self.config.defaults.local),
            Locality::Cloud => self.config.defaults.cloud.as_ref(),
        }?;
        if !self.available.contains(&target.provider) {
            return None;
        }
        let name = locality.as_str();
        self.route_for(target, format!("Default {name} model."), None)
    }

    pub fn decide(
        &self,
        analysis: &RequestAnalysis,
        selection: Selection,
        model: Option<&str>,
    ) -> Result<Route, GatewayError> {
        if let Some(name) = model.filter(|m| !m.is_empty())
            && self.config.find_model(name).is_none()
        {
            return Err(GatewayError::ModelNotFound(format!(
                "The model '{name}' does not exist"
            )));
        }
        let route = self.choose(selection, model)?;
        let auto_can_use_cloud = selection == Selection::Auto
            && model.is_none_or(str::is_empty)
            && self.config.defaults.cloud.is_some();
        if route.locality() == Locality::Local && !auto_can_use_cloud {
            return Ok(route);
        }
        let mut blocked: Vec<&str> = self
            .config
            .privacy
            .never_cloud
            .iter()
            .filter(|t| analysis.personal_data_types.contains(t))
            .map(String::as_str)
            .collect();
        blocked.sort_unstable();
        blocked.dedup();
        if blocked.is_empty() {
            return Ok(route);
        }
        let local = if route.locality() == Locality::Cloud {
            self.local_default()?
        } else {
            route
        };
        Ok(Route {
            reason: format!("Contains {}; policy keeps it local.", blocked.join(", ")),
            rule: Some("privacy.never_cloud".into()),
            ..local
        })
    }

    fn choose(
        &self,
        selection: Selection,
        model: Option<&str>,
    ) -> Result<Route, GatewayError> {
        if let Some(name) = model.filter(|m| !m.is_empty())
            && let Some((provider, found)) = self.config.find_model(name)
            && self.available.contains(&provider.name)
        {
            return Ok(Route {
                provider: provider.clone(),
                model: found.clone(),
                reason: format!("Model {name} requested."),
                rule: None,
            });
        }

        if let Some((locality, label)) = selection.manual() {
            let route = self.default_route(locality).ok_or_else(|| {
                GatewayError::ProviderUnavailable(format!("{label} provider is unavailable"))
            })?;
            return Ok(Route {
                reason: format!("{label} model selected manually."),
                ..route
            });
        }

        let local = self.local_default()?;
        Ok(Route {
            reason: "Local model selected by the default routing policy.".into(),
            ..local
        })
    }

    pub fn models(&self) -> Vec<String> {
        self.config
            .providers
            .iter()
            .filter(|p| self.available.contains(&p.name))
            .flat_map(|p| p.models.iter().map(|m| m.public_id().to_string()))
            .collect()
    }

    pub fn resolve(&self, target: &Target) -> Option<Route> {
        self.route_for(target, String::new(), None)
    }
}

#[cfg(test)]
mod tests;
