use std::time::{Duration, Instant};

use futures_util::future::join_all;

use super::{GatewayService, locked};

pub const READINESS_CACHE_SECONDS: f64 = 10.0;

impl GatewayService {
    pub async fn readiness(&self) -> bool {
        self.readiness_problem().await.is_none()
    }

    pub async fn readiness_problem(&self) -> Option<String> {
        if !self.configured() {
            return Some("No local model is configured; set one on the Models page".into());
        }
        {
            let (checked_at, problem) = &*locked(&self.readiness);
            if let Some(at) = checked_at
                && at.elapsed() < Duration::from_secs_f64(READINESS_CACHE_SECONDS)
            {
                return problem.clone();
            }
        }
        let problem = self.check_providers().await;
        *locked(&self.readiness) = (Some(Instant::now()), problem.clone());
        problem
    }

    /// One model has to respond for the analysis, and one on each side that has any.
    async fn check_providers(&self) -> Option<String> {
        let checks = self.providers.iter().map(|(name, provider)| async move {
            let checked = provider.health_check().await;
            if let Err(error) = &checked {
                tracing::warn!("Provider {name} is not reachable: {error}");
            }
            (name.as_str(), checked.is_ok())
        });
        let reachable: std::collections::HashMap<_, _> =
            join_all(checks).await.into_iter().collect();
        let down = |name: &str| !reachable.get(name).copied().unwrap_or(false);

        let routing = self.engine.config();
        let defaults = &routing.defaults;
        let silent = [&routing.analysis, &defaults.local, &defaults.cloud]
            .into_iter()
            .find_map(|chain| {
                let names = chain.iter().map(|target| target.provider.as_str());
                let mut usable = names.filter(|name| self.engine.is_available(name));
                let first = usable.next()?;
                (down(first) && usable.all(down)).then_some(first)
            });
        silent.map(|name| format!("Provider '{name}' is not reachable; see the server logs"))
    }

    pub fn provider_status(&self) -> Vec<(String, String)> {
        let mut names: Vec<&String> = self.providers.keys().collect();
        names.sort();
        names
            .into_iter()
            .map(|name| {
                let state = self.health.status(name).as_str().to_string();
                (name.clone(), state)
            })
            .collect()
    }
}
