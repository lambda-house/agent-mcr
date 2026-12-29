use super::{profiles, Book, Facts, Launchable, Plan, Roles};
use crate::{agents, roles, secret_shape::looks_secret};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, BTreeSet}, path::Path};

pub(super) type Choices = BTreeMap<String, Choice>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Choice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl Choice {
    pub fn of(role: &Launchable) -> Self {
        let inference = &role.profile.inference;
        Self { model: inference.model.clone(), effort: inference.effort.clone() }
    }

    fn apply(&self, role: &mut Launchable) -> Result<(), String> {
        let inference = &mut role.profile.inference;
        if let Some(model) = &self.model {
            inference.model = Some(model.clone());
            inference.fallback_model = None;
        }
        if self.effort.is_some() {
            inference.effort.clone_from(&self.effort);
        }
        role.text = toml::to_string(&role.profile).map_err(|e| e.to_string())?;
        role.profile = profiles::parse(&role.text, profiles::Origin::Operator)?;
        role.digest = profiles::digest(role.text.as_bytes());
        Ok(())
    }
}

// Feature Delivery accepts only Claude roles on their own provider.
pub(super) fn check(choices: &Choices) -> Result<(), String> {
    let can = agents::adapter("claude").expresses();
    for (name, choice) in choices {
        if !matches!(name.as_str(), "supervisor" | "engineer" | "validator") {
            return Err("Choose models only for supervisor, engineer and validator".into());
        }
        if choice.model.as_ref().is_some_and(|m| !can.model || !profiles::model_id(m) || looks_secret(m)) {
            return Err(format!("{name}: use a model ID of up to 64 characters, starting with a letter or digit, without secrets"));
        }
        if choice.effort.as_ref().is_some_and(|e| !can.efforts.contains(&e.as_str())) {
            return Err(format!("{name}: effort must be one of {}", can.efforts.join(", ")));
        }
    }
    Ok(())
}

impl Plan {
    // Change only the copies pinned for launch. The charter and standing grant keep the original roles.
    pub(super) fn for_run(&self, choices: &Choices) -> Result<Roles, String> {
        check(choices)?;
        let mut roles = self.roles.clone();
        for (name, choice) in choices {
            choice.apply(roles.get_mut(name).ok_or_else(|| format!("{name}: missing role"))?)
                .map_err(|why| format!("{name}: {why}"))?;
        }
        if choices.contains_key("supervisor") {
            let lead = roles["supervisor"].reference();
            if let Some(engineer) = roles.get_mut("engineer") {
                engineer.ceiling = Some(lead);
            }
        }
        Ok(roles)
    }

    pub(super) fn offers(&self, dir: &Path) -> Value {
        let shipped = roles::parse(roles::SEED).map(|file| roles::expand_all(&file).0).unwrap_or_default();
        let own = profiles::load(dir);
        let all = own.profiles.iter().map(|e| &e.profile).chain(&shipped);
        self.roles.iter().map(|(name, role)| {
            let agent = &role.profile.adapter;
            let can = agents::adapter(agent).expresses();
            let models: BTreeSet<_> = all.clone().filter(|p| &p.adapter == agent && p.inference.endpoint.is_none())
                .flat_map(|p| p.inference.model.iter().chain(&p.inference.fallback_model)).filter(|m| !looks_secret(m)).collect();
            (name.clone(), json!({"defaults": Choice::of(role), "model": can.model, "models": models, "efforts": can.efforts}))
        }).collect()
    }
}

impl Book {
    pub(super) fn choices(&self, run: &str) -> Option<&Choices> {
        self.manifests.get(run).map(|m| m.choices()).or_else(|| {
            self.records.iter().find(|e| e.run_id == run).map(|e| &e.local_choices)
        })
    }
}
