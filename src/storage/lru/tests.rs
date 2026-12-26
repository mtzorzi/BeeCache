use super::*;
use crate::storage::{
    DEFAULT_TICK, EvictionPolicy, Index, SetCondition, Shard, accounting::verify,
};
use WriteError::OutOfMemory;
use bytes::Bytes;

fn filled(keys: &[u8]) -> Shard {
    let mut s = Shard::with_policy(usize::MAX, EvictionPolicy::Lru).unwrap();
    for k in keys {
        s.set(&[*k], b"v").unwrap();
    }
    s.budget = s.memory_usage().accounted_bytes;
    s
}

// Inspect without promoting. Check forward and reverse links, row positions,
// shared key ownership and the independent storage accounting oracle.
fn check(s: &Shard, keys: &[u8]) {
    verify(s);
    assert!(s.memory_usage().accounted_bytes <= s.budget);
    let Index::Lru(list) = &s.index else {
        unreachable!()
    };
    let list = list.borrow();
    assert_eq!(list.nodes.len(), s.len());
    assert_eq!(keys.len(), s.len());
    let (mut prev, mut pos) = (END, list.oldest);
    for k in keys {
        let node = &list.nodes[pos];
        let (key, row) = s.entries.get_key_value(&[*k][..]).unwrap();
        assert_eq!(row.sequence as usize, pos);
        assert!(Arc::ptr_eq(key, &node.key));
        assert_eq!(node.prev, prev);
        (prev, pos) = (pos, node.next);
    }
    assert_eq!((prev, pos), (list.newest, END));
}

#[test]
fn hits_and_overwrites_change_the_exact_victim() {
    let mut s = filled(b"abc");
    assert!(s.get(b"b").is_some());
    assert!(s.exists(b"a"));
    check(&s, b"cba");
    s.set(b"c", b"x").unwrap();
    check(&s, b"bac");
    s.set(b"d", b"v").unwrap();
    check(&s, b"acd");
    assert!(!s.exists(b"b"));
    assert!(s.delete(b"c"));
    assert!(s.delete(b"d"));
    assert!(s.delete(b"a"));
    check(&s, b"");
    s.set(b"z", b"v").unwrap();
    check(&s, b"z");
}

#[test]
fn condition_misses_and_failed_overwrites_do_not_promote() {
    let mut s = filled(b"abc");
    assert_eq!(
        s.set_with_options(b"a", Bytes::new(), SetCondition::IfAbsent, None),
        Ok(false)
    );
    assert_eq!(
        s.set_with_options(b"z", Bytes::new(), SetCondition::IfPresent, None),
        Ok(false)
    );
    assert_eq!(s.set(b"a", &vec![1; s.budget]), Err(OutOfMemory));
    check(&s, b"abc");
    let cost = s.entries[b"a".as_slice()].removable_bytes(1);
    s.set(b"a", &vec![4; cost + 2]).unwrap();
    check(&s, b"a");
}

#[test]
fn capped_scan_never_commits_a_partial_plan() {
    let keys: Vec<u8> = (0..=BATCH as u8).collect();
    let mut s = filled(&keys);
    let cost = s.entries[&[0][..]].removable_bytes(1);
    assert_eq!(s.set(&[255], &vec![0; 1 + cost * BATCH]), Err(OutOfMemory));
    check(&s, &keys);
    s.set(&[255], &vec![1; 1 + cost * (BATCH - 1)]).unwrap();
    check(&s, &[BATCH as u8, 255]);
}

#[test]
fn expired_rows_are_reclaimed_before_live_rows_and_old_events_cannot_delete_reinsertions() {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
            let mut s = filled(b"abc");
            s.budget = usize::MAX;
            s.change_ttl(b"b", Some(DEFAULT_TICK)).unwrap();
            assert!(s.ttl(b"b", true) > 0);
            check(&s, b"abc");
            s.budget = s.memory_usage().accounted_bytes;
            tokio::time::advance(DEFAULT_TICK).await;
            assert!(s.get(b"b").is_none());
            s.set(b"d", b"v").unwrap();
            check(&s, b"acd");
            s.change_ttl(b"a", Some(DEFAULT_TICK)).unwrap();
            assert_eq!(s.set(b"a", &vec![1; s.budget]), Err(OutOfMemory));
            assert!(s.ttl(b"a", true) > 0);
            s.set(b"e", b"v").unwrap();
            assert_eq!(s.wheel.len(), 0);
            s.set(b"a", b"v").unwrap();
            tokio::time::advance(DEFAULT_TICK).await;
            assert_eq!(s.reclaim(), 0);
            check(&s, b"dea");
            s.change_ttl(b"d", Some(DEFAULT_TICK)).unwrap();
            tokio::time::advance(DEFAULT_TICK).await;
            s.set(b"d", b"v").unwrap();
            check(&s, b"ead");
            s.change_ttl(b"e", Some(DEFAULT_TICK)).unwrap();
            tokio::time::advance(DEFAULT_TICK).await;
            assert_eq!(s.reclaim(), 1);
            check(&s, b"ad");
        });
}

#[test]
fn deterministic_trace_matches_a_simple_recency_model() {
    let mut model: Vec<u8> = (0..150).collect();
    let mut s = filled(&model);
    let mut seed = 42u32;
    for _ in 0..4000 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let k = (seed >> 24) as u8;
        let hit = model.contains(&k);
        match seed % 8 {
            0 => {
                assert_eq!(s.delete(&[k]), hit);
                model.retain(|x| *x != k);
            }
            1..=3 => {
                assert_eq!(s.get(&[k]).is_some(), hit);
                if hit {
                    model.retain(|x| *x != k);
                    model.push(k);
                }
            }
            _ => {
                s.set(&[k], b"v").unwrap();
                model.retain(|x| *x != k);
                if model.len() == 150 {
                    model.remove(0);
                }
                model.push(k);
            }
        }
        check(&s, &model);
    }
}

#[test]
fn retained_slots_and_binary_identity() {
    let mut s = filled(b"");
    s.budget = usize::MAX;
    s.set(b"", b"").unwrap();
    s.set(&[0, 255], &[255, 0]).unwrap();
    let slots = s.memory_usage().eviction_index_bytes;
    assert!(slots >= 2 * size_of::<Node>());
    assert!(s.get(b"").unwrap().is_empty());
    assert_eq!(s.get(&[0, 255]).unwrap().as_ref(), &[255, 0]);
    s.delete(b"");
    s.delete(&[0, 255]);
    assert_eq!(s.memory_usage().eviction_index_bytes, slots);
    check(&s, b"");
}

#[test]
fn lru_caches_growth_rejected_by_slot_cost() {
    let mut s = filled(b"abc");
    s.budget = filled(b"abcd").budget - 1;
    s.set(b"d", b"v").unwrap();
    check(&s, b"bcd");
    assert!(s.rejected_layout.is_some());
    s.set(b"e", b"v").unwrap();
    check(&s, b"cde");
}
