//! The accounts' offers applied to the catalog: only listed models stay, each run as Codex runs it, speed modes none
//! can use go, Daybreak entries come.

use std::collections::BTreeMap;

use serde_json::json;

use super::{Offer, Shape};
use crate::llm::catalog::{Limit, Model, ModelMode, ProviderInfo, Reasoning, Variant};

pub(super) const DAYBREAK: &str = "daybreak";

/// Ultra: the strongest effort with delegation on every substantive task.
pub(crate) const ULTRA: &str = "ultra";
/// Persistent: works on past a final answer until its goals are met, against a deadline.
pub(crate) const PERSISTENT: &str = "persistent";
/// What Persistent sends as its effort; Codex keeps the level's own name only in its settings.
const PERSISTENT_EFFORT: &str = "disabled";

/// Keeps only the models the list offers people, by the model each entry runs; the backend refuses the rest.
pub(super) fn keep_listed(provider: &mut ProviderInfo, offers: &BTreeMap<String, Offer>) {
    provider.models.retain(|key, model| {
        offers
            .get(model.wire(key))
            .is_some_and(|offer| offer.shape.as_ref().is_none_or(|shape| !shape.hidden))
    });
}

/// Gives every model the list describes its window, its levels and the request Codex sends it.
pub(super) fn shape_models(provider: &mut ProviderInfo, offers: &BTreeMap<String, Offer>) {
    for (key, model) in &mut provider.models {
        if let Some(shape) = offers.get(model.wire(key)).and_then(|offer| offer.shape.as_ref()) {
            shape_model(model, shape);
        }
    }
}

fn shape_model(model: &mut Model, shape: &Shape) {
    let usable = shape.window * shape.usable_percent / 100;
    model.limit = Limit {
        context: shape.window,
        output: model.limit.output,
        input: if usable < shape.window { usable } else { 0 },
        compact: 0,
    };
    if !shape.levels.is_empty() {
        model.variants = shape.levels.iter().filter_map(|level| variant(level, shape)).collect();
    }
    model.effort_updates = shape.effort_updates;
    model.responses_lite = shape.lite;
    model.code_mode = shape.code_mode;
}

/// The level as the backend takes it: Ultra at its own effort, Persistent only with the texts it runs on.
fn variant(level: &str, shape: &Shape) -> Option<Variant> {
    let effort = match level {
        ULTRA => shape.ultra_effort.clone(),
        PERSISTENT => {
            shape.persistent.as_ref()?;
            PERSISTENT_EFFORT.into()
        }
        level => level.into(),
    };

    Some(Variant {
        name: level.into(),
        reasoning: Reasoning::Effort { level: effort },
    })
}

/// Removes modes whose `service_tier` the account's list does not offer for their model; Ultrafast from
/// models.dev describes the API, and the Codex backend quietly serves it at standard speed. Models the
/// list does not name are left as they are.
pub(super) fn drop_unoffered_speeds(provider: &mut ProviderInfo, offers: &BTreeMap<String, Offer>) {
    provider.models.retain(|_, model| {
        let Some(mode) = &model.mode else {
            return true;
        };
        let Some(tier) = mode.body.get("service_tier").and_then(|tier| tier.as_str()) else {
            return true;
        };

        offers
            .get(&mode.base)
            .is_none_or(|offer| offer.tiers.iter().any(|offered| offered == tier))
    });
}

/// Takes the list's word on which models load deferred tools through `tool_search`; models it does not name keep
/// the catalog's.
pub(super) fn mark_tool_search(provider: &mut ProviderInfo, offers: &BTreeMap<String, Offer>) {
    for model in provider.models.values_mut() {
        if let Some(offer) = offers.get(model.wire(&model.id)) {
            model.tool_search = offer.tool_search;
        }
    }
}

/// Adds `<id>-daybreak`, named `<Name> Daybreak`, for every entry whose model the account offers a program for.
pub(super) fn add_daybreak(provider: &mut ProviderInfo, offers: &BTreeMap<String, Offer>) {
    let additions: Vec<_> = provider
        .models
        .values()
        .filter(|model| model.mode.as_ref().is_none_or(|mode| mode.name != DAYBREAK))
        .filter_map(|model| {
            let program = offers.get(model.wire(&model.id))?.program.as_deref()?;
            Some(daybreak(model, program))
        })
        .collect();

    provider
        .models
        .extend(additions.into_iter().map(|model| (model.id.clone(), model)));
}

/// The same model, any speed mode kept, with the program selected in the request body.
fn daybreak(base: &Model, program: &str) -> Model {
    let wire = base.wire(&base.id).to_string();
    let mut mode = base.mode.clone().unwrap_or_else(|| ModelMode {
        name: String::new(),
        base: wire,
        body: Default::default(),
        headers: Default::default(),
    });
    mode.name = DAYBREAK.into();
    mode.body.insert("access_programs".into(), json!({ "cyber": program }));

    Model {
        id: format!("{}-{DAYBREAK}", base.id),
        name: format!("{} Daybreak", base.name),
        mode: Some(mode),
        ..base.clone()
    }
}
