//! Last-writer-wins merge, shared by Wi-Fi sync and backup import.
//!
//! For each record id the copy with the larger `updated_at` wins. Ties are
//! broken by comparing the records' JSON, so both devices pick the same copy.
//! Deletions are tombstones (`deleted: true`) and merge like any other edit.

use crate::model::{Brew, Coffee, Journal};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MergeStats {
    pub added: usize,
    pub updated: usize,
}

impl MergeStats {
    pub fn changed(&self) -> bool {
        self.added + self.updated > 0
    }
}

trait Record: Clone + Serialize {
    fn id(&self) -> &str;
    fn updated_at(&self) -> i64;
}

impl Record for Coffee {
    fn id(&self) -> &str {
        &self.id
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
}

impl Record for Brew {
    fn id(&self) -> &str {
        &self.id
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
}

/// Merges `incoming` into `local` and reports what changed in `local`.
pub fn merge(local: &mut Journal, incoming: &Journal) -> MergeStats {
    let mut stats = MergeStats::default();
    merge_records(&mut local.coffees, &incoming.coffees, &mut stats);
    merge_records(&mut local.brews, &incoming.brews, &mut stats);
    stats
}

fn merge_records<T: Record>(local: &mut Vec<T>, incoming: &[T], stats: &mut MergeStats) {
    let mut index: HashMap<String, usize> =
        local.iter().enumerate().map(|(i, r)| (r.id().to_string(), i)).collect();
    for theirs in incoming {
        match index.get(theirs.id()) {
            Some(&i) => {
                if wins(theirs, &local[i]) {
                    local[i] = theirs.clone();
                    stats.updated += 1;
                }
            }
            None => {
                index.insert(theirs.id().to_string(), local.len());
                local.push(theirs.clone());
                stats.added += 1;
            }
        }
    }
}

fn wins<T: Record>(theirs: &T, ours: &T) -> bool {
    match theirs.updated_at().cmp(&ours.updated_at()) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => {
            let t = serde_json::to_string(theirs).unwrap_or_default();
            let o = serde_json::to_string(ours).unwrap_or_default();
            t > o
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Brew, Coffee, Journal};

    fn coffee(id: &str, roaster: &str, updated_at: i64) -> Coffee {
        Coffee { id: id.into(), roaster: roaster.into(), created_at: 1, updated_at, ..Coffee::default() }
    }

    fn sorted(mut j: Journal) -> Journal {
        j.coffees.sort_by(|a, b| a.id.cmp(&b.id));
        j.brews.sort_by(|a, b| a.id.cmp(&b.id));
        j
    }

    #[test]
    fn adds_new_remote_records() {
        let mut local = Journal::default();
        let remote = Journal { coffees: vec![coffee("a", "Onyx", 10)], brews: vec![Brew { id: "b".into(), coffee_id: "a".into(), updated_at: 10, ..Brew::default() }], ..Journal::default() };
        let s = merge(&mut local, &remote);
        assert_eq!(s, MergeStats { added: 2, updated: 0 });
        assert_eq!(local.coffees.len(), 1);
        assert_eq!(local.brews.len(), 1);
    }

    #[test]
    fn newer_remote_replaces_local() {
        let mut local = Journal { coffees: vec![coffee("a", "Old", 10)], ..Journal::default() };
        let remote = Journal { coffees: vec![coffee("a", "New", 20)], ..Journal::default() };
        assert_eq!(merge(&mut local, &remote), MergeStats { added: 0, updated: 1 });
        assert_eq!(local.coffees[0].roaster, "New");
    }

    #[test]
    fn older_remote_is_ignored() {
        let mut local = Journal { coffees: vec![coffee("a", "Mine", 20)], ..Journal::default() };
        let remote = Journal { coffees: vec![coffee("a", "Stale", 10)], ..Journal::default() };
        assert_eq!(merge(&mut local, &remote), MergeStats { added: 0, updated: 0 });
        assert_eq!(local.coffees[0].roaster, "Mine");
    }

    #[test]
    fn newer_remote_tombstone_deletes() {
        let mut local = Journal { coffees: vec![coffee("a", "Onyx", 10)], ..Journal::default() };
        let mut gone = coffee("a", "Onyx", 20);
        gone.deleted = true;
        let remote = Journal { coffees: vec![gone], ..Journal::default() };
        merge(&mut local, &remote);
        assert!(local.coffee("a").is_none());
    }

    #[test]
    fn merge_is_symmetric() {
        let a0 = Journal { coffees: vec![coffee("x", "A", 10), coffee("y", "A-newer", 30), coffee("t", "tie-a", 5)], ..Journal::default() };
        let b0 = Journal { coffees: vec![coffee("y", "B", 20), coffee("z", "B", 10), coffee("t", "tie-b", 5)], ..Journal::default() };
        let (mut a, mut b) = (a0.clone(), b0.clone());
        merge(&mut a, &b0);
        merge(&mut b, &a0);
        assert_eq!(sorted(a), sorted(b));
    }

    #[test]
    fn merge_is_idempotent() {
        let mut local = Journal { coffees: vec![coffee("a", "Onyx", 10)], ..Journal::default() };
        let remote = Journal { coffees: vec![coffee("b", "Sey", 10)], ..Journal::default() };
        merge(&mut local, &remote);
        assert_eq!(merge(&mut local, &remote), MergeStats { added: 0, updated: 0 });
    }
}
