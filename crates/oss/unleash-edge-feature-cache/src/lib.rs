use dashmap::DashMap;
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::broadcast;
use tokio::sync::{Mutex, OwnedMutexGuard};
use unleash_edge_types::tokens::EdgeToken;
use unleash_types::client_features::ClientFeaturesDelta;
use unleash_types::{
    Deduplicate,
    client_features::{ClientFeature, ClientFeatures, Segment},
};

#[derive(Debug, Clone)]
pub enum UpdateType {
    Full(String),
    Update(String),
    Deletion,
}

#[derive(Debug, Clone)]
pub struct FeatureCache {
    // Only refreshes and evictions acquire these locks. Feature-serving requests
    // read the cache and engine directly without waiting on a refresh lock.
    refresh_locks: DashMap<String, Arc<Mutex<()>>>,
    features: DashMap<String, ClientFeatures>,
    update_sender: broadcast::Sender<UpdateType>,
}

impl FeatureCache {
    pub fn new(features: DashMap<String, ClientFeatures>) -> Self {
        for mut environment_state in features.iter_mut() {
            sort_for_serving(&mut environment_state);
        }
        let (tx, _rx) = tokio::sync::broadcast::channel::<UpdateType>(16);
        Self {
            refresh_locks: DashMap::new(),
            features,
            update_sender: tx,
        }
    }

    /// Hold this guard from the first cache mutation through the engine update
    /// and metric publication. Otherwise a concurrent refresh for the same
    /// environment could replace the snapshot before we fingerprint it.
    pub async fn lock_refresh(&self, token: &EdgeToken) -> OwnedMutexGuard<()> {
        let environment = token.environment.as_deref().unwrap_or("*");
        let lock = self
            .refresh_locks
            .entry(environment.to_owned())
            .or_default()
            .clone();
        lock.lock_owned().await
    }

    pub fn len(&self) -> usize {
        self.features.len()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<UpdateType> {
        self.update_sender.subscribe()
    }
    pub fn get(&self, key: &str) -> Option<dashmap::mapref::one::Ref<'_, String, ClientFeatures>> {
        self.features.get(key)
    }

    pub fn insert(
        &self,
        key: String,
        mut environment_state: ClientFeatures,
    ) -> Option<ClientFeatures> {
        sort_for_serving(&mut environment_state);
        let previous_state = self.features.insert(key.clone(), environment_state);
        self.send_full_update(key);
        previous_state
    }

    pub fn send_full_update(&self, cache_key: String) {
        let _ = self.update_sender.send(UpdateType::Full(cache_key));
    }

    pub fn remove(&self, key: &str) -> Option<(String, ClientFeatures)> {
        let removed_entry = self.features.remove(key);
        self.send_full_update(key.to_string());
        removed_entry
    }

    pub fn keep_wanted_environments(&self, wanted: &HashSet<String>) {
        self.features.retain(|k, _| wanted.contains(k));
    }

    pub fn modify(&self, key: String, token: &EdgeToken, incoming_features: ClientFeatures) {
        let mut environment_state = self
            .features
            .entry(key.clone())
            .and_modify(|existing_features| {
                *existing_features =
                    update_client_features(token, existing_features, &incoming_features);
            })
            .or_insert(incoming_features);
        sort_for_serving(&mut environment_state);
        drop(environment_state);
        self.send_full_update(key);
    }

    pub fn apply_delta(&self, key: String, delta: &ClientFeaturesDelta) -> Option<usize> {
        let revision_id = delta
            .events
            .iter()
            .map(|event| event.get_event_id() as usize)
            .max();
        {
            let mut environment_state = self.features.entry(key.clone()).or_default();
            environment_state.apply_delta(delta);
            // Persist the revision with the snapshot. Replay cursors are saved separately.
            if revision_id.is_some() {
                environment_state.meta = Some(unleash_types::client_features::Meta {
                    revision_id,
                    ..Default::default()
                });
            }
        }
        self.send_full_update(key);
        revision_id
    }

    pub fn is_empty(&self) -> bool {
        self.features.is_empty()
    }

    pub fn iter(&self) -> dashmap::iter::Iter<'_, String, ClientFeatures> {
        self.features.iter()
    }
}

impl Default for FeatureCache {
    fn default() -> Self {
        FeatureCache::new(DashMap::default())
    }
}

// Match ClientFeatures::apply_delta so full responses and restored snapshots
// produce the same client JSON regardless of upstream insertion order.
fn sort_for_serving(environment_state: &mut ClientFeatures) {
    environment_state.features.sort();
    if let Some(segments) = &mut environment_state.segments {
        segments.sort();
    }
}

fn update_client_features(
    token: &EdgeToken,
    old: &ClientFeatures,
    update: &ClientFeatures,
) -> ClientFeatures {
    let updated_features =
        update_projects_from_feature_update(token, &old.features, &update.features);
    // A wildcard refresh is authoritative, including segment removals.
    let segments = if token.projects.iter().any(|project| project == "*") {
        update.segments.clone()
    } else {
        merge_segments_update(old.segments.clone(), update.segments.clone())
    };
    ClientFeatures {
        version: old.version.max(update.version),
        features: updated_features,
        segments,
        query: old.query.clone().or(update.query.clone()),
        meta: update.meta.clone(),
    }
}

pub fn update_projects_from_feature_update(
    token: &EdgeToken,
    original: &[ClientFeature],
    updated: &[ClientFeature],
) -> Vec<ClientFeature> {
    let projects_to_update = &token.projects;
    if projects_to_update.contains(&"*".into()) {
        updated.into()
    } else {
        let mut to_keep: Vec<ClientFeature> = original
            .iter()
            .filter(|toggle| {
                let p = toggle.project.clone().unwrap_or_else(|| "default".into());
                !projects_to_update.contains(&p)
            })
            .cloned()
            .collect();
        to_keep.extend(updated.iter().cloned());
        to_keep
    }
}

fn merge_segments_update(
    segments: Option<Vec<Segment>>,
    updated_segments: Option<Vec<Segment>>,
) -> Option<Vec<Segment>> {
    match (segments, updated_segments) {
        (Some(s), Some(mut o)) => {
            o.extend(s);
            Some(o.deduplicate())
        }
        (Some(s), None) => Some(s),
        (None, Some(o)) => Some(o),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::FeatureCache;
    use std::collections::HashSet;
    use unleash_types::client_features::ClientFeatures;

    #[test]
    pub fn only_keeps_features_from_wanted_environments() {
        let feature_cache = FeatureCache::default();
        feature_cache.insert("development".to_string(), ClientFeatures::default());
        feature_cache.insert("production".to_string(), ClientFeatures::default());
        feature_cache.insert("test".to_string(), ClientFeatures::default());
        let mut wanted = HashSet::new();
        wanted.insert("test".to_string());
        feature_cache.keep_wanted_environments(&wanted);
        assert_eq!(feature_cache.len(), 1);
        assert!(feature_cache.get("test").is_some());
        assert!(feature_cache.get("development").is_none());
        assert!(feature_cache.get("production").is_none());
    }
}
