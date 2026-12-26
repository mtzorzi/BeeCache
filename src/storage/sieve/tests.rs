use super::*;
use crate::storage::{DEFAULT_TICK, SetCondition, accounting::verify};
use WriteError::OutOfMemory;
use bytes::Bytes;
use std::time::Duration;

fn filled(keys: &[u8]) -> Shard {
    let mut s = Shard::with_policy(usize::MAX, EvictionPolicy::Sieve(Default::default())).unwrap();
    for &k in keys {
        s.set(&[k], b"v").unwrap();
    }
    s.budget = s.memory_usage().accounted_bytes;
    s
}

fn sieve(s: &Shard) -> &Sieve {
    let crate::storage::Index::Sieve(index) = &s.index else {
        panic!("expected SIEVE")
    };
    index
}

fn check(s: &Shard) {
    verify(s);
    assert!(s.memory_usage().accounted_bytes <= s.budget);
    let order = &sieve(s).order;
    assert_eq!(order.len(), s.len());
    for (key, row) in &s.entries {
        assert!(Arc::ptr_eq(key, &order[&row.sequence]));
    }
    assert_eq!(
        s.wheel.len(),
        s.entries.values().filter(|e| e.deadline.is_some()).count()
    );
}

#[test]
fn second_chance_and_hand_wrap() {
    let mut s = filled(b"abc");
    assert!(s.get(b"a").is_some());
    s.set(b"d", b"v").unwrap();
    assert!(!s.exists(b"b"));
    // The hand resumes at c, even though a's second chance was consumed.
    s.set(b"e", b"v").unwrap();
    assert!(!s.exists(b"c"));
    s.set(b"f", b"v").unwrap();
    assert!(!s.exists(b"d"));
    check(&s);

    let mut s = filled(b"abc");
    assert!(s.exists(b"a") && s.exists(b"b"));
    s.set(b"d", b"v").unwrap();
    assert!(!s.exists(b"c"));
    s.set(b"e", b"v").unwrap();
    assert!(!s.exists(b"a"));
    check(&s);
}

#[test]
fn full_table_pressure_without_payload_deficit() {
    let mut s = filled(b"abc");
    assert_eq!(s.len(), s.entries.capacity());
    // Enough for another key, but not a larger table.
    s.budget += s.entries[b"a".as_slice()].charge(1);
    s.set(b"d", b"v").unwrap();
    assert!(!s.exists(b"a"));
    assert_eq!(s.len(), 3);
    check(&s);
}

#[test]
fn hot_cycle_and_multi_victim_admission() {
    let mut s = filled(b"abcd");
    for k in b"abcd" {
        assert!(s.exists(&[*k]));
    }
    let cost = s.entries[b"a".as_slice()].charge(1);
    s.set(b"z", &vec![3; 1 + cost]).unwrap();
    assert!(!s.exists(b"a") && !s.exists(b"b"));
    assert_eq!(s.len(), 3);
    assert_eq!(s.memory_usage().accounted_bytes, s.budget);
    check(&s);
}

#[test]
fn scan_limit_ages_hot_rows_without_partial_eviction() {
    let mut s = filled(&(0..=BATCH as u8).collect::<Vec<_>>());
    for i in 0..=BATCH {
        assert!(s.exists(&[i as u8]));
    }
    assert_eq!(s.set(b"z!", b"v"), Err(OutOfMemory));
    assert_eq!(s.len(), BATCH + 1);
    assert_eq!(
        s.entries
            .values()
            .filter(|e| e.visited.load(Relaxed))
            .count(),
        1
    );
    s.set(&[255], b"v").unwrap();
    assert!(!s.exists(&[0]));
    let before = s.memory_usage();
    let cost = s.entries[&[1][..]].charge(1);
    assert_eq!(s.set(b"x!", &vec![7; cost * BATCH]), Err(OutOfMemory));
    assert_eq!(s.memory_usage(), before);
    check(&s);
}

#[test]
fn replacement_conditions_expire_and_oom_preserve_target() {
    let mut s = filled(b"abc");
    let big = Bytes::from(vec![1; s.budget + 1]);
    assert_eq!(
        s.set_with_options(b"a", big.clone(), SetCondition::IfAbsent, None),
        Ok(false)
    );
    assert_eq!(
        s.set_with_options(b"x", big.clone(), SetCondition::IfPresent, None),
        Ok(false)
    );
    assert_eq!(s.set(b"x", &big), Err(OutOfMemory));
    assert_eq!(s.len(), 3);
    assert_eq!(s.change_ttl(b"a", Some(Duration::from_secs(60))), Ok(true));
    assert!(!s.exists(b"b"));
    let before = s.memory_usage();
    let old = s.entries[b"a".as_slice()].deadline;
    assert_eq!(
        s.set_with_options(b"a", big, SetCondition::IfPresent, None),
        Err(OutOfMemory)
    );
    assert_eq!(s.entries[b"a".as_slice()].deadline, old);
    assert_eq!(s.memory_usage(), before);
    assert_eq!(s.get(b"a").unwrap().as_ref(), b"v");
    let cost = s.entries[b"c".as_slice()].charge(1);
    s.set(b"a", &vec![2; cost + 2]).unwrap();
    assert!(!s.exists(b"c"));
    assert_eq!(s.ttl(b"a", true), -1);
    check(&s);
}

#[test]
fn expiry_before_eviction_and_no_stale_events() {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
            let mut s = filled(b"a");
            s.budget = usize::MAX;
            s.set(b"b", b"v").unwrap();
            s.change_ttl(b"b", Some(DEFAULT_TICK)).unwrap();
            s.budget = s.memory_usage().accounted_bytes;
            tokio::time::advance(DEFAULT_TICK).await;
            s.set(b"c", b"v").unwrap();
            assert!(s.entries.contains_key(b"a".as_slice()));
            assert_eq!(s.wheel.len(), 0);
            s.change_ttl(b"a", Some(DEFAULT_TICK)).unwrap();
            s.set(b"d", b"v").unwrap();
            assert!(!s.exists(b"a"));
            assert_eq!(s.wheel.len(), 0);
            s.set(b"a", b"new").unwrap();
            tokio::time::advance(DEFAULT_TICK).await;
            assert_eq!(s.reclaim(), 0);
            assert_eq!(s.get(b"a").unwrap().as_ref(), b"new");
            check(&s);
            s.change_ttl(b"a", Some(DEFAULT_TICK)).unwrap();
            tokio::time::advance(DEFAULT_TICK).await;
            s.set(b"a", b"fresh").unwrap();
            assert!(!s.entries[b"a".as_slice()].visited.load(Relaxed));
            assert_eq!(sieve(&s).order.last_key_value().unwrap().1.as_ref(), b"a");
            s.change_ttl(b"a", Some(DEFAULT_TICK)).unwrap();
            tokio::time::advance(DEFAULT_TICK).await;
            assert_eq!(s.reclaim(), 1);
            check(&s);
        });
}

#[test]
fn binary_churn_preserves_order_links_and_accounting() {
    let mut s = filled(&(0..112).collect::<Vec<_>>());
    for i in 0..1500u32 {
        let key = i.to_be_bytes();
        s.set(&key, &[0, 255]).unwrap();
        if i % 5 == 0 {
            assert!(s.delete(&key));
        }
        check(&s);
    }
    s.set(b"", b"").unwrap();
    assert!(s.get(b"").unwrap().is_empty());
    check(&s);
}

#[test]
fn reserved_slots_absorb_tombstones_under_fixed_budget() {
    let mut s = filled(&(0..196).collect::<Vec<_>>());
    let usage = s.memory_usage();
    assert_eq!(usage.map_capacity, 224);
    s.budget += 28 * s.entries[&[0][..]].charge(1);
    for n in 0..600u32 {
        s.set(&n.to_le_bytes(), b"v").unwrap();
        assert!(s.len() <= 196);
        assert_eq!(s.memory_usage().map_bytes, usage.map_bytes);
    }
    check(&s);
}

#[test]
fn sequence_exhaustion_fails_closed_but_permits_live_updates() {
    let mut s = filled(b"ab");
    let crate::storage::Index::Sieve(index) = &mut s.index else {
        unreachable!()
    };
    index.last = u64::MAX;
    assert_eq!(s.set(b"c", b"v"), Err(OutOfMemory));
    assert_eq!(s.len(), 2);
    s.set(b"a", b"x").unwrap();
    assert_eq!(s.get(b"a").unwrap().as_ref(), b"x");
    check(&s);
}

#[test]
fn full_expiration_batch_defers_live_eviction() {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
            let mut s = filled(b"x");
            s.budget = usize::MAX;
            for i in 0..=BATCH {
                s.set_with_options(
                    &i.to_le_bytes(),
                    Bytes::new(),
                    SetCondition::Always,
                    Some(DEFAULT_TICK),
                )
                .unwrap();
            }
            s.budget = s.memory_usage().accounted_bytes;
            let cost = s.entries[&0usize.to_le_bytes()[..]].charge(size_of::<usize>());
            tokio::time::advance(DEFAULT_TICK).await;
            let value = vec![7; cost * BATCH];
            assert_eq!(s.set(b"z", &value), Err(OutOfMemory));
            assert_eq!(s.len(), 2);
            assert!(s.exists(b"x"));
            s.set(b"z", &value).unwrap();
            assert!(s.exists(b"x"));
            check(&s);
        });
}

#[test]
fn live_update_retains_order_and_marks_hit_while_condition_miss_does_neither() {
    let mut s = filled(b"abc");
    let id = s.entries[b"a".as_slice()].sequence;
    s.set(b"a", b"x").unwrap();
    assert_eq!(s.entries[b"a".as_slice()].sequence, id);
    assert_eq!(
        s.set_with_options(b"b", Bytes::new(), SetCondition::IfAbsent, None),
        Ok(false)
    );
    s.set(b"d", b"v").unwrap();
    assert!(!s.exists(b"b"));
    assert!(s.delete(b"c"));
    s.set(b"e", b"v").unwrap();
    s.set(b"f", b"v").unwrap();
    assert!(!s.exists(b"d"));
    assert_eq!(s.get(b"a").unwrap().as_ref(), b"x");
    check(&s);
}

#[test]
fn reserve_and_growth_agree_at_rounding_boundaries() {
    for text in ["0", "0.001", "3.125", "6.25", "12.5", "25", "50", "99.999"] {
        let mut index = Headroom::new(text.parse().unwrap());
        for rows in [1, 112, 127, 128, 129, 196, 197, 224, 225, 28672, 30001] {
            let requested = index.reservation(rows).unwrap();
            index.table_changed(requested);
            assert_eq!(index.row_limit, rows, "{text} at {rows}");
            index.table_changed(requested - 1);
            assert!(index.row_limit < rows);
        }
    }
    let index = Headroom::new("99.999".parse().unwrap());
    assert_eq!(index.reservation(usize::MAX), Err(OutOfMemory));
}

#[test]
fn configured_reserve_controls_eviction_at_the_same_byte_budget() {
    let mut probe = filled(&(0..196).collect::<Vec<_>>());
    probe.budget += 28 * probe.entries[&[0][..]].charge(1);
    for (text, expected) in [
        ("0", 224),
        ("3.125", 217),
        ("6,25", 210),
        ("12.5", 196),
        ("25", 168),
        ("99.999", 127),
    ] {
        let policy = EvictionPolicy::Sieve(text.parse().unwrap());
        let mut shard = Shard::with_policy(probe.budget, policy).unwrap();
        for k in 0..=224u8 {
            shard.set(&[k], b"v").unwrap();
        }
        assert_eq!(shard.len(), expected, "{text}");
        assert!(shard.exists(&[224]));
        assert!(!shard.exists(&[0]));
        check(&shard);
    }
}
