//! Transfer the external assembly state between workers without moving the language evaluator.
use super::{AsmCache, Live, PartKey, PartLoad, SubEntries};
use crate::build::Cache;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Retained state of a single placed assembly. Inline stage references stay on
/// the evaluating thread. Any part identities kept by the solver are owned.
#[derive(Default)]
pub struct PortableAssembly {
    parts: BTreeMap<PartKey, Arc<PartLoad>>,
    subs: SubEntries,
    last: Option<Live>,
}

impl PortableAssembly {
    /// Consume a language cache, retaining only external loads from its last solve.
    pub fn from_cache(mut cache: Cache) -> Self {
        let Some(cache) = cache.asm.take() else {
            return Self::default();
        };
        let AsmCache {
            mut parts,
            mut subs,
            last,
            ..
        } = *cache;
        let Some(live) = last.as_ref() else {
            return Self::default();
        };
        // The live solve owns these references, so membership is exact even
        // when an unrelated evaluator subsequently allocates at an old address.
        let placed: BTreeSet<_> = live.key.iter().map(Arc::as_ptr).collect();
        parts.retain(|_, load| placed.contains(&Arc::as_ptr(load)));
        let placed_subs: BTreeSet<_> = live.subs.iter().map(Arc::as_ptr).collect();
        subs.retain(|_, load| placed_subs.contains(&Arc::as_ptr(load)));
        Self { parts, subs, last }
    }

    /// Independent observed input generations. The merged watch may have
    /// hidden an earlier read of a shared file that changed mid-run.
    pub fn observations(&self) -> impl Iterator<Item = &crate::deps::Deps> {
        self.last.iter().flat_map(|live| {
            live.sources
                .iter()
                .chain(live.key.iter().map(|load| &load.inputs.files))
                .chain(live.subs.iter().map(|load| &load.inputs.files))
        })
    }

    /// Rehydrate an otherwise fresh, thread-local evaluator cache.
    pub fn into_cache(self) -> Cache {
        let Self { parts, subs, last } = self;
        let mut cache = Cache::default();
        cache.asm = Some(Box::new(AsmCache {
            parts,
            subs,
            last,
            ..Default::default()
        }));
        cache
    }
}

#[cfg(test)]
mod tests {
    use super::PortableAssembly;

    #[test]
    fn transferred_assembly_is_send_without_the_evaluator() {
        fn assert_send<T: Send>() {}
        assert_send::<PortableAssembly>();
    }
}
