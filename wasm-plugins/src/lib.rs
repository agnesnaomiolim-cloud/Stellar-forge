// Copyright 2024 Stellar-K8s Contributors
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//! Wasm-compatible bounded fail-open cache for Soroban RPC state reads.
//!
//! This library also provides a Wasm-based Quorum Set Validation Engine for
//! Stellar SCP configurations.

pub mod cache;
pub mod quorum_eval;

pub use cache::{
    CacheConfig, CacheError, CacheStats, StateCache, DEFAULT_MAX_BYTES, DEFAULT_MAX_ENTRIES,
    DEFAULT_TTL_SECS, MAX_CACHE_BYTES, MAX_CACHE_ENTRIES,
};
pub use quorum_eval::{
    QuorumSetConfig, QuorumValidator, ValidationError, ValidationMetadata, ValidationPolicy,
    ValidationResult,
};

#[cfg(target_arch = "wasm32")]
#[path = "wasm.rs"]
mod wasm;

#[cfg(target_arch = "wasm32")]
mod quorum_eval_wasm;

#[cfg(target_arch = "wasm32")]
pub use wasm::*;

#[cfg(target_arch = "wasm32")]
pub use quorum_eval_wasm::*;

/// Fail-open wrapper around [`StateCache`] for Soroban RPC state reads.
///
/// Every cache interaction is guarded so that a cache failure (panic, memory
/// limit, or internal error) transparently bypasses the cache and routes the
/// request to the underlying RPC via the supplied `fetch` closure. Requests are
/// never dropped: on any cache fault the value is fetched directly from the RPC.
pub struct FailOpenCache {
    cache: Option<StateCache>,
}

impl FailOpenCache {
    /// Create a new fail-open cache from the given configuration.
    pub fn new(config: CacheConfig) -> Self {
        Self {
            cache: StateCache::new(config).ok(),
        }
    }

    /// Read a state entry, falling back to `fetch` on a cache miss or fault.
    ///
    /// The cache is consulted first; on a hit the cached value is returned. On
    /// a miss, or if the cache panics / errors, `fetch` is invoked to read from
    /// the underlying Soroban RPC and the result is best-effort inserted back
    /// into the cache. Cache write failures are ignored so the request still
    /// succeeds.
    pub fn read<F>(&mut self, key: &[u8], fetch: F) -> Vec<u8>
    where
        F: FnOnce() -> Vec<u8>,
    {
        // Encode arbitrary binary keys losslessly before using the string-keyed cache.
        let key: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
        let cached = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.cache.as_mut().and_then(|cache| cache.get(&key))
        }));

        if let Ok(Some(value)) = cached {
            return value;
        }

        let value = fetch();

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if let Some(cache) = self.cache.as_mut() {
                let _ = cache.insert(key, value.clone());
            }
        }));

        value
    }

    /// Return a snapshot of cache statistics.
    pub fn stats(&self) -> CacheStats {
        self.cache
            .as_ref()
            .map(StateCache::stats)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod byte_cache_tests {
    use super::*;

    #[test]
    fn binary_keys_remain_distinct() {
        let mut cache = FailOpenCache::new(CacheConfig::default());
        let first = cache.read(&[0xff, 0x00], || vec![1]);
        let second = cache.read(&[0xfe, 0x00], || vec![2]);
        assert_eq!(first, vec![1]);
        assert_eq!(second, vec![2]);
        assert_eq!(
            cache.read(&[0xff, 0x00], || panic!("cache missed")),
            vec![1]
        );
    }

    #[test]
    fn invalid_cache_config_preserves_upstream_reads() {
        let mut cache = FailOpenCache::new(CacheConfig {
            ttl_secs: 0,
            ..CacheConfig::default()
        });
        assert_eq!(cache.read(b"k", || vec![1]), vec![1]);
        assert_eq!(cache.read(b"k", || vec![2]), vec![2]);
        assert_eq!(cache.stats(), CacheStats::default());
    }
}
