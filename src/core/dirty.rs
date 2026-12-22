//! Bitmask dirty flags for minimal-work UI invalidation.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirtyFlags(u8);

impl DirtyFlags {
    pub const NONE: Self = Self(0);
    pub const DYNAMIC: Self = Self(1 << 0);
    pub const STATIC_CARD: Self = Self(1 << 1);
    pub const BACKDROP: Self = Self(1 << 2);
    pub const LAYOUT: Self = Self(1 << 3);
    pub const ALL: Self = Self(0x0F);

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub fn mark(&mut self, flags: Self) {
        self.0 |= flags.0;
    }

    #[inline]
    pub fn clear(&mut self) {
        self.0 = 0;
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_flags_operations() {
        let mut d = DirtyFlags::NONE;
        assert!(d.is_empty());
        d.mark(DirtyFlags::DYNAMIC);
        assert!(!d.is_empty());
        assert!(d.contains(DirtyFlags::DYNAMIC));
        assert!(!d.contains(DirtyFlags::STATIC_CARD));
        d.mark(DirtyFlags::STATIC_CARD);
        assert!(d.contains(DirtyFlags::DYNAMIC.union(DirtyFlags::STATIC_CARD)));
        d.clear();
        assert!(d.is_empty());
    }
}
