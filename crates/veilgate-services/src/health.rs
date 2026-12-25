//! Which models respond right now, for everything that asks one: what one
//! request finds out saves the next one the wait.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use veilgate_config::settings::Settings;
use veilgate_core::error::GatewayError;
use veilgate_providers::{Provider, ProviderError};
use veilgate_routing::{CircuitBreaker, CircuitState, Route};

pub struct Health {
    providers: HashMap<String, Arc<dyn Provider>>,
    fresh: CircuitBreaker,
    rest: Duration,
    /// By provider and model.
    models: Mutex<HashMap<(String, String), CircuitBreaker>>,
}

impl Health {
    pub fn new(settings: &Settings, providers: HashMap<String, Arc<dyn Provider>>) -> Arc<Self> {
        let rest = Duration::from_secs_f64(settings.circuit_cooldown_seconds.max(0.0));
        Arc::new(Self {
            providers,
            fresh: CircuitBreaker::new(settings.circuit_failure_threshold, rest),
            rest,
            models: Mutex::new(HashMap::new()),
        })
    }

    /// Whether to ask this model while another one can take over. One that
    /// failed is left alone for a while and then looked at in the background,
    /// so that nobody waits to find out whether it is back.
    pub fn responds(self: &Arc<Self>, route: &Route) -> bool {
        let state = self.with(route, |breaker| {
            let state = breaker.state();
            if state == CircuitState::HalfOpen {
                breaker.rest();
            }
            state
        });
        if state == CircuitState::HalfOpen {
            tokio::spawn(self.clone().look_at(route.clone()));
        }
        state == CircuitState::Closed
    }

    /// Whether to ask it when there is no other: only not after it failed
    /// again and again.
    pub fn worth_a_try(&self, route: &Route) -> bool {
        self.with(route, |breaker| breaker.worth_a_try())
    }

    pub fn worked(&self, route: &Route) {
        self.with(route, CircuitBreaker::record_success);
    }

    pub fn failed(&self, route: &Route, error: &GatewayError) {
        // These say nothing about the server, but the next answer is the same.
        let refused = matches!(error.status_code(), Some(401..=404));
        // Waiting for it once is enough.
        let slow = matches!(error, GatewayError::ProviderTimeout(_));
        tracing::warn!("{} could not answer: {error}", route.model.public_id());
        self.with(route, |breaker| {
            if !refused {
                breaker.record_failure();
            }
            if refused || slow {
                breaker.rest();
            }
        });
    }

    /// The ones that respond, and then the others.
    pub fn sorted<T>(
        self: &Arc<Self>,
        models: impl IntoIterator<Item = T>,
        route: impl Fn(&T) -> &Route,
    ) -> (Vec<T>, Vec<T>) {
        models
            .into_iter()
            .partition(|model| self.responds(route(model)))
    }

    /// A provider is as well as the best of its models.
    pub fn status(&self, provider: &str) -> CircuitState {
        let models = self.lock();
        let states = models
            .iter()
            .filter(|((name, _), _)| name == provider)
            .map(|(_, breaker)| breaker.state());
        states
            .min_by_key(|state| match state {
                CircuitState::Closed => 0,
                CircuitState::HalfOpen => 1,
                CircuitState::Open => 2,
            })
            .unwrap_or(CircuitState::Closed)
    }

    async fn look_at(self: Arc<Self>, route: Route) {
        let Some(provider) = self.providers.get(&route.provider.name) else {
            return;
        };
        let back = match tokio::time::timeout(self.rest, provider.health_check()).await {
            Ok(Ok(())) => true,
            // Not every server has a list of models to show.
            Ok(Err(ProviderError::Status { status, .. })) => matches!(status, 400 | 404 | 405),
            _ => false,
        };
        if back {
            self.worked(&route);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String), CircuitBreaker>> {
        self.models.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn with<R>(&self, route: &Route, f: impl FnOnce(&mut CircuitBreaker) -> R) -> R {
        let key = (route.provider.name.clone(), route.model.id.clone());
        f(self.lock().entry(key).or_insert_with(|| self.fresh.clone()))
    }
}

/// What went wrong at a model, for the request that asked it.
pub(crate) fn gateway_error(message: String, error: &ProviderError) -> GatewayError {
    let status_code = error.status_code();
    match error {
        ProviderError::Timeout(_) => GatewayError::ProviderTimeout(message),
        error if error.is_outage() => GatewayError::ProviderOutage {
            message,
            status_code,
        },
        _ => GatewayError::ProviderRequest {
            message,
            status_code,
        },
    }
}
