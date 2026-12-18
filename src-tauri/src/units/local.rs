//! Use the same resolved profiles for preview and run preparation. A failed expansion or
//! endpoint resolution leaves a role missing. No action is delegated here.
use super::{charter::*, Definition};
use crate::{inference::Settings, profiles::{self, Launchable, Worktree}};
use std::{collections::BTreeMap, path::Path};

pub(crate) fn resolve(dir: &Path, unit: &Definition) -> (Installation, BTreeMap<String, Launchable>) {
    let mut here = Installation::default();
    let mut roles = BTreeMap::new();
    let loaded = profiles::load(dir);
    let settings = Settings::load(dir);
    for (id, member) in &unit.spec.members {
        let name = &member.role;
        let Some(entry) = loaded.profiles.iter().find(|e| e.profile.id.split_once('@').is_some_and(|(_, role)| role == name)) else { continue };
        let p = entry.profile.clone();
        let mut inference = Inference {
            model: p.inference.model.clone(),
            fallback_model: p.inference.fallback_model.clone(),
            effort: p.inference.effort.clone(),
            endpoint: None,
        };
        if Settings::applies(&p.adapter, Some(&p.inference)) {
            let Ok(settings) = &settings else { continue };
            let Ok(resolved) = settings.resolve(&p.adapter, Some(&p.inference)) else { continue };
            if let Some(resolved) = resolved {
                let e = resolved.endpoint;
                inference.model = Some(resolved.model);
                inference.endpoint = Some(Endpoint { id: e.id, base_url: e.base_url, api: e.api.as_str().into() });
            }
        }
        let advisory = [
            (!p.context.mcp.require.is_empty(), Advisory::Mcp),
            (!p.context.skills.is_empty(), Advisory::Skills),
            (!p.contract.done.is_empty(), Advisory::Done),
            (p.contract.report_status_every_min.is_some(), Advisory::ReportCadence),
            (p.limits.tokens_soft.is_some(), Advisory::TokensSoft),
            (!p.limits.reservations.is_empty(), Advisory::Reservations),
        ];
        here.roles.insert(name.clone(), Role {
            rules: Some(p.role.as_str().into()),
            plan_first: p.plans_first(),
            owner_words: p.owner_words().into_iter().collect(),
            agent: p.adapter,
            mode: p.permissions.mode,
            push: serde_json::to_value(p.permissions.push).ok().and_then(|v| v.as_str().map(String::from)),
            scratch_worktree: p.permissions.worktree == Some(Worktree::Scratch),
            max_executors: p.limits.max_executors,
            definition: p.definition,
            only: p.tools.only.map(|v| v.into_iter().collect()),
            deny: p.tools.deny.into_iter().collect(),
            advisory: advisory.into_iter().filter_map(|(set, field)| set.then_some(field)).collect(),
            inference,
            ..Role::default()
        });
        roles.insert(id.clone(), Launchable {
            profile: entry.profile.clone(), text: entry.text.clone(), digest: entry.digest.clone(),
            lowered: false, ceiling: None, undelivered: false,
        });
    }
    (here, roles)
}
