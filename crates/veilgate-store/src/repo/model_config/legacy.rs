//! Settings from before the list of models: one local and one cloud model with
//! fields of their own, and extra models that only answered when asked for.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;
use veilgate_core::model::{Locality, Reasoning};

use super::{Purpose, StoredAnalysisMode, StoredModel, StoredModels, first_free, free_id};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Connection {
    base_url: String,
    api_key: String,
    model: String,
    alias: String,
    reasoning: Reasoning,
    input_cost_per_million: f64,
    output_cost_per_million: f64,
}

impl Connection {
    fn into_model(self, id: &str, locality: Locality) -> StoredModel {
        StoredModel {
            id: id.into(),
            base_url: self.base_url,
            api_key: self.api_key,
            model: self.model,
            alias: self.alias,
            reasoning: self.reasoning,
            input_cost_per_million: self.input_cost_per_million,
            output_cost_per_million: self.output_cost_per_million,
            ..StoredModel::new(locality)
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Local {
    #[serde(flatten)]
    connection: Connection,
    analysis_model: String,
    embedding_model: String,
}

#[derive(Deserialize)]
struct Extra {
    #[serde(flatten)]
    connection: Connection,
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default = "cloud")]
    locality: Locality,
}

fn cloud() -> Locality {
    Locality::Cloud
}

#[derive(Deserialize)]
#[serde(default)]
struct Legacy {
    local: Local,
    cloud_enabled: bool,
    cloud: Connection,
    analysis_mode: StoredAnalysisMode,
    show_thinking: bool,
    extra: Vec<Extra>,
    order: Vec<String>,
}

impl Default for Legacy {
    fn default() -> Self {
        Self {
            local: Local::default(),
            cloud_enabled: false,
            cloud: Connection::default(),
            analysis_mode: StoredAnalysisMode::default(),
            show_thinking: true,
            extra: Vec::new(),
            order: Vec::new(),
        }
    }
}

pub(super) fn is_legacy(data: &Value) -> bool {
    data.get("models").is_none()
        && ["local", "cloud", "extra"]
            .iter()
            .any(|key| data.get(key).is_some())
}

/// The local and the cloud model stay the defaults of their side; the extra
/// models follow them in the order they were shown in.
pub(super) fn upgrade(data: Value) -> Result<StoredModels, String> {
    let old: Legacy = serde_json::from_value(data).map_err(|e| e.to_string())?;
    let Local {
        connection,
        analysis_model,
        embedding_model,
    } = old.local;
    let local = connection.into_model("local", Locality::Local);
    let helpers = [
        (analysis_model, Purpose::Analysis),
        (embedding_model, Purpose::Embedding),
    ]
    .into_iter()
    .filter(|(model, purpose)| {
        !model.is_empty() && !(*purpose == Purpose::Analysis && *model == local.model)
    })
    .map(|(model, purpose)| StoredModel {
        id: String::new(),
        purpose,
        alias: String::new(),
        model,
        ..local.clone()
    })
    .collect::<Vec<_>>();
    let cloud = StoredModel {
        enabled: old.cloud_enabled,
        ..old.cloud.into_model("cloud", Locality::Cloud)
    };

    let mut extra = old.extra;
    let place = |id: &str| old.order.iter().position(|other| other == id);
    extra.sort_by_key(|m| place(&m.id).unwrap_or(usize::MAX));
    let extra = extra.into_iter().map(|old| {
        let mut model = old.connection.into_model(&old.id, old.locality);
        if model.alias.is_empty() && old.name != "Model" {
            model.alias = old.name;
        }
        model
    });

    let mut models: Vec<StoredModel> = [local, cloud]
        .into_iter()
        .filter(|m| !m.is_empty())
        .map(|m| StoredModel {
            enabled: m.usable(),
            ..m
        })
        .chain(extra)
        .chain(helpers)
        .collect();
    make_different(&mut models);
    Ok(StoredModels {
        models,
        analysis_mode: old.analysis_mode,
        learn: false,
        show_thinking: old.show_thinking,
    })
}

/// Nothing kept two models from having one name before.
fn make_different(models: &mut [StoredModel]) {
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for model in models {
        if model.id.is_empty() || ids.contains(&model.id) {
            model.id = free_id(&model.model, &ids);
        }
        ids.insert(model.id.clone());
        let name = model.public_name().to_string();
        if model.purpose != Purpose::Chat || name.is_empty() {
            continue;
        }
        let free = first_free(&name, " ", |name| {
            !names.contains(&(model.locality, name.to_string()))
        });
        if free != name {
            model.alias.clone_from(&free);
        }
        names.insert((model.locality, free));
    }
}
