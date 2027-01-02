//! Helpers for hardening parsers against malformed or untrusted input.

/// Creates a [`Vec`] preallocated for up to `count` elements, capped to at most 1 MiB of initial
/// capacity.
///
/// Useful when preallocating from an untrusted count read from a file header: typical tables fit
/// in a single allocation (and larger ones still grow normally via doubling), while corrupt counts
/// cannot trigger a multi-gigabyte allocation abort before the parser hits EOF.
pub fn cautious_vec<T>(count: usize) -> Vec<T> {
    const MAX_PREALLOC_BYTES: usize = 1024 * 1024;
    let max_elems = MAX_PREALLOC_BYTES / size_of::<T>().max(1);
    Vec::with_capacity(count.min(max_elems))
}

#[cfg(test)]
mod tests {
    use super::cautious_vec;

    #[test]
    fn cautious_vec_caps_huge_counts() {
        let small: Vec<u64> = cautious_vec(16);
        assert_eq!(small.capacity(), 16);

        let huge: Vec<u64> = cautious_vec(usize::MAX);
        assert_eq!(huge.capacity(), (1024 * 1024) / size_of::<u64>());

        let zst: Vec<()> = cautious_vec(usize::MAX);
        assert!(zst.is_empty());
    }
}
