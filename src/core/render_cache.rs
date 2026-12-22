//! Static Liquid Glass layer caching for high-FPS animations with minimal CPU load.
//! Caches expensive glass backdrops (multi-pass shadow, FrostedBackdrop blur, scrim,
//! chromatic aura, convex sheen, gloss strip, inner & outer refraction borders) in an
//! offscreen ARGB `Bitmap` and only rebuilds when the typed invalidation key `K` changes.

use crate::gdip::{Bitmap, Graphics};

pub struct StaticLayerCache<K: PartialEq> {
    key: Option<K>,
    bmp: Option<Bitmap>,
    hits: u64,
    misses: u64,
}

impl<K: PartialEq> Default for StaticLayerCache<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: PartialEq> StaticLayerCache<K> {
    pub const fn new() -> Self {
        Self {
            key: None,
            bmp: None,
            hits: 0,
            misses: 0,
        }
    }

    pub fn invalidate(&mut self) {
        self.key = None;
    }

    pub fn clear(&mut self) {
        self.key = None;
        self.bmp = None;
    }

    pub fn stats(&self) -> (u64, u64) {
        (self.hits, self.misses)
    }

    /// Returns a cached `Bitmap` matching `key` and `(width, height)`, rebuilding it
    /// via `draw_fn` only when the key or dimensions changed.
    pub fn get_or_rebuild<F>(
        &mut self,
        key: K,
        width: i32,
        height: i32,
        draw_fn: F,
    ) -> Option<&Bitmap>
    where
        F: FnOnce(&Graphics),
    {
        if width <= 0 || height <= 0 {
            return None;
        }
        let size_ok = self
            .bmp
            .as_ref()
            .map(|b| b.width() == width && b.height() == height)
            .unwrap_or(false);
        if size_ok && self.key.as_ref() == Some(&key) {
            self.hits += 1;
            return self.bmp.as_ref();
        }

        self.misses += 1;
        if !size_ok {
            self.bmp = Bitmap::new(width, height);
        }
        let bmp = self.bmp.as_ref()?;
        if let Some(g) = Graphics::from_bitmap(bmp) {
            g.clear_transparent_and_setup();
            draw_fn(&g);
        }
        self.key = Some(key);
        self.bmp.as_ref()
    }
}

/// Fast 64-bit FNV-1a hash helper for cache keys and thumbnail deduplication.
#[inline]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_layer_cache_hits_and_invalidates() {
        let mut cache: StaticLayerCache<(u32, i32)> = StaticLayerCache::new();
        let mut builds = 0;

        assert!(cache.get_or_rebuild((1, 100), 16, 16, |_| builds += 1).is_some());
        assert_eq!(builds, 1);

        // Same key & size -> cache hit
        assert!(cache.get_or_rebuild((1, 100), 16, 16, |_| builds += 1).is_some());
        assert_eq!(builds, 1);
        assert_eq!(cache.stats(), (1, 1));

        // Key changed -> rebuild
        assert!(cache.get_or_rebuild((2, 100), 16, 16, |_| builds += 1).is_some());
        assert_eq!(builds, 2);
        assert_eq!(cache.stats(), (1, 2));

        // Manual invalidate -> rebuild
        cache.invalidate();
        assert!(cache.get_or_rebuild((2, 100), 16, 16, |_| builds += 1).is_some());
        assert_eq!(builds, 3);
    }

    #[test]
    fn fnv1a_hash_distinguishes_payloads() {
        assert_ne!(fnv1a_64(b"cover_a"), fnv1a_64(b"cover_b"));
        assert_eq!(fnv1a_64(b"same"), fnv1a_64(b"same"));
    }
}
