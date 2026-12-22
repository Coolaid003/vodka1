//! `LARP_MESH_DRAIN`: a limit on how many mesh dispatches of chosen shaders
//! run together, for a driver that hangs in one mesh program. The geometry
//! stays, which `LARP_SKIP_PIPELINES` takes away. Off unless set, and in no
//! shader or pipeline key. The switch, its barrier and how indirect executions
//! count are BoogieWoogie23's (skuza-oss/vodka#3683).
//!
//! An indirect execution counts as the most dispatches it may run. No barrier
//! can go inside one, so its own run together whatever the count says.

use std::sync::OnceLock;

/// Mesh dispatches a list may still record before the next drain. A host list
/// starts with none, so lists that run together do not add up to more than
/// the count.
#[derive(Default)]
pub(crate) struct MeshRun(u32);

impl MeshRun {
    /// Whether the next `records` dispatches (at least one), of a pipeline
    /// that may have `count` at once, wait for the draws before them.
    pub(crate) fn drains(&mut self, count: u32, records: u32) -> bool {
        let records = records.max(1);
        let left = self.0.min(count).checked_sub(records);
        self.0 = left.unwrap_or(count.saturating_sub(records));
        left.is_none()
    }
}

fn chosen() -> &'static [(String, u32)] {
    static CHOSEN: OnceLock<Vec<(String, u32)>> = OnceLock::new();
    CHOSEN.get_or_init(|| {
        let chosen = parse(&std::env::var("LARP_MESH_DRAIN").unwrap_or_default());
        if !chosen.is_empty() {
            tracing::info!(?chosen, "mesh dispatches: drained by shader (LARP_MESH_DRAIN)");
        }
        chosen
    })
}

/// Whether any shader is chosen.
#[inline]
pub(crate) fn on() -> bool {
    !chosen().is_empty()
}

/// How many mesh dispatches of a pipeline with these shader `hashes` may run
/// together. `None`: any number.
pub(crate) fn count<'a>(hashes: impl Iterator<Item = &'a str>) -> Option<u32> {
    find(chosen(), hashes)
}

/// Shader hashes as printed in the pipeline diagnostics, each with its count
/// (`hash:8`; the hash alone: one).
fn parse(value: &str) -> Vec<(String, u32)> {
    value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| {
            let (hash, count) = entry.split_once(':').unwrap_or((entry, "1"));
            let hash = hash.trim();
            let count = count.trim().parse().ok().filter(|&n: &u32| n > 0);
            if let Some(count) = count
                && hash.len() == 16
                && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                Some((hash.to_ascii_lowercase(), count))
            } else {
                tracing::warn!(
                    entry,
                    "LARP_MESH_DRAIN: expects 16-digit shader hashes, each with a count from 1 (hash:8), this one is ignored"
                );
                None
            }
        })
        .collect()
}

/// The smallest count of any of the pipeline's shaders.
fn find<'a>(chosen: &[(String, u32)], hashes: impl Iterator<Item = &'a str>) -> Option<u32> {
    hashes
        .flat_map(|hash| chosen.iter().filter(move |(of, _)| of == hash))
        .map(|&(_, count)| count)
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipeline_takes_the_smallest_count_of_its_shaders() {
        let find = |value: &str| find(&parse(value), ["38ad582f523fd7cf", "d42a2d8a9d2c954a"].into_iter());
        assert_eq!(find(""), None);
        assert_eq!(find("38ad582f523fd7cf"), Some(1));
        assert_eq!(find(" 38AD582F523FD7CF : 8 "), Some(8));
        assert_eq!(find("abcdef0123456789:2"), None);
        assert_eq!(find("38ad582f523fd7cf:8,abcdef0123456789:2,d42a2d8a9d2c954a:3"), Some(3));
        // An entry that is not understood leaves the others.
        for bad in ["38ad582f523fd7cf:0", "38ad582f523fd7cf:x", "38ad582f523fd7cf:", "38ad:8", "mesh"] {
            assert_eq!(find(bad), None, "{bad}");
            assert_eq!(find(&format!("{bad},d42a2d8a9d2c954a:4")), Some(4), "{bad}");
        }
    }

    #[test]
    fn a_run_drains_first_and_then_after_each_count() {
        let mut run = MeshRun::default();
        let drained: Vec<bool> = (0..7).map(|_| run.drains(3, 1)).collect();
        assert_eq!(drained, [true, false, false, true, false, false, true]);
        // A pipeline with a smaller count shortens the run under way.
        let mut run = MeshRun::default();
        assert_eq!([8, 1, 1, 8].map(|n| run.drains(n, 1)), [true, false, true, true]);
    }

    #[test]
    fn an_indirect_execution_counts_as_the_most_it_may_run() {
        let mut run = MeshRun::default();
        // Three and four fit in eight, two more do not.
        assert_eq!([3, 4, 2, 6, 1].map(|n| run.drains(8, n)), [true, false, true, false, true]);
        // More than the count, all in one: drained before and after.
        let mut run = MeshRun::default();
        assert_eq!([64, 1, 7, 1].map(|n| run.drains(8, n)), [true, true, false, true]);
        // One that may run none is still one.
        let mut run = MeshRun::default();
        assert_eq!([0, 0].map(|n| run.drains(1, n)), [true, true]);
    }
}
