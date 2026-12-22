//! Dependency-inverted configuration persistence (`ConfigRepository<T>`).
//! Allows ViewModels and services to stay independent of filesystem I/O while keeping
//! 100% compatibility with existing JSON config files (`*_config.json`, profiles, etc.).

use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::de::DeserializeOwned;
use serde::Serialize;

pub trait ConfigRepository<T>: Send + Sync {
    fn load(&self) -> T;
    fn save(&self, value: &T);
}

/// Filesystem-backed JSON repository using pretty-printed JSON.
pub struct JsonFileStore<T> {
    path: PathBuf,
    _marker: PhantomData<fn() -> T>,
}

impl<T> JsonFileStore<T> {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            _marker: PhantomData,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl<T> ConfigRepository<T> for JsonFileStore<T>
where
    T: Serialize + DeserializeOwned + Default + Send + Sync,
{
    fn load(&self) -> T {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|raw| serde_json::from_str::<T>(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self, value: &T) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(value) {
            let _ = std::fs::write(&self.path, json);
        }
    }
}

/// Thread-safe in-memory repository for unit testing ViewModels without touching disk.
pub struct InMemoryStore<T> {
    state: Mutex<T>,
}

impl<T: Default> Default for InMemoryStore<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> InMemoryStore<T> {
    pub fn new(initial: T) -> Self {
        Self {
            state: Mutex::new(initial),
        }
    }
}

impl<T> ConfigRepository<T> for InMemoryStore<T>
where
    T: Clone + Default + Send + Sync,
{
    fn load(&self) -> T {
        self.state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn save(&self, value: &T) {
        if let Ok(mut g) = self.state.lock() {
            *g = value.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct SampleCfg {
        theme: String,
        opacity: u8,
    }

    impl Default for SampleCfg {
        fn default() -> Self {
            Self {
                theme: "liquid".to_string(),
                opacity: 210,
            }
        }
    }

    #[test]
    fn in_memory_store_roundtrips_value() {
        let store = InMemoryStore::<SampleCfg>::default();
        assert_eq!(store.load(), SampleCfg::default());

        let updated = SampleCfg {
            theme: "eclipse".to_string(),
            opacity: 180,
        };
        store.save(&updated);
        assert_eq!(store.load(), updated);
    }

    #[test]
    fn json_file_store_falls_back_to_default_and_persists() {
        let dir = std::env::temp_dir().join(format!(
            "aether_cfg_store_test_{}",
            std::process::id()
        ));
        let path = dir.join("sample.json");
        let _ = std::fs::remove_file(&path);

        let store = JsonFileStore::<SampleCfg>::new(&path);
        assert_eq!(store.load(), SampleCfg::default());

        let saved = SampleCfg {
            theme: "forest".to_string(),
            opacity: 240,
        };
        store.save(&saved);
        assert_eq!(store.load(), saved);

        // Corrupt file falls back cleanly to Default
        let _ = std::fs::write(&path, "{not-valid-json");
        assert_eq!(store.load(), SampleCfg::default());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
