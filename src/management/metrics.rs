//! Prometheus text 0.0.4. All names and label values come from fixed sets.
use crate::resources::{Plan, under_pressure};
use beecache::engine::stats::{BUCKET_US, COMMANDS, Snapshot};
use std::fmt::Write;

pub(super) fn render(
    plan: Plan,
    workers: &[Option<Snapshot>],
    system: (Option<u64>, Option<u64>, u64),
    ready: bool,
) -> String {
    let mut text = String::new();
    let (rss, current, free) = system;
    for (name, value) in [
        ("ready", Some(ready as u64)),
        ("memory_pressure", Some(under_pressure() as u64)),
        ("process_resident_memory_bytes", rss),
        ("cgroup_memory_current_bytes", current),
        ("available_memory_bytes", Some(free)),
        ("memory_target_bytes", Some(plan.target)),
        ("storage_budget_bytes", Some(plan.storage as u64)),
        ("workers", Some(plan.workers as u64)),
        ("connection_limit", Some(plan.connections as u64)),
        ("queue_capacity", Some(plan.queue as u64)),
        ("read_buffer_limit_bytes", Some(plan.buffer as u64)),
        ("reply_buffer_limit_bytes", Some(plan.reply_buffer as u64)),
    ] {
        if let Some(v) = value {
            writeln!(text, "# TYPE beecache_{name} gauge\nbeecache_{name} {v}").unwrap();
        }
    }
    let samples = || {
        workers
            .iter()
            .enumerate()
            .filter_map(|(id, s)| s.as_ref().map(|w| (id, w)))
    };
    for (name, read) in SERIES {
        let kind = if name.ends_with("_total") {
            "counter"
        } else {
            "gauge"
        };
        writeln!(text, "# TYPE beecache_{name} {kind}").unwrap();
        for (id, w) in samples() {
            writeln!(text, "beecache_{name}{{worker=\"{id}\"}} {}", read(w)).unwrap();
        }
    }
    writeln!(text, "# TYPE beecache_commands_total counter").unwrap();
    for (id, w) in samples() {
        for (command, count) in COMMANDS.iter().zip(w.traffic.calls) {
            writeln!(
                text,
                "beecache_commands_total{{worker=\"{id}\",command=\"{command}\"}} {count}"
            )
            .unwrap();
        }
    }
    let name = "beecache_command_duration_seconds";
    writeln!(text, "# TYPE {name} histogram").unwrap();
    for (id, w) in samples() {
        let mut cumulative = 0;
        for (us, n) in BUCKET_US.iter().zip(w.traffic.buckets) {
            cumulative += n;
            writeln!(
                text,
                "{name}_bucket{{worker=\"{id}\",le=\"{}\"}} {cumulative}",
                *us as f64 / 1e6
            )
            .unwrap();
        }
        let count: u64 = w.traffic.calls.iter().sum();
        writeln!(text, "{name}_bucket{{worker=\"{id}\",le=\"+Inf\"}} {count}").unwrap();
        writeln!(
            text,
            "{name}_sum{{worker=\"{id}\"}} {}",
            w.traffic.latency_ns as f64 / 1e9
        )
        .unwrap();
        writeln!(text, "{name}_count{{worker=\"{id}\"}} {count}").unwrap();
    }
    text
}

type Series = (&'static str, fn(&Snapshot) -> u64);
const SERIES: &[Series] = &[
    ("errors_total", |w| w.traffic.errors),
    ("connections", |w| w.traffic.active as u64),
    ("connections_total", |w| w.traffic.accepted),
    ("received_bytes_total", |w| w.traffic.received),
    ("sent_bytes_total", |w| w.traffic.sent),
    ("hits_total", |w| w.storage.hits),
    ("misses_total", |w| w.storage.misses),
    ("expired_total", |w| w.storage.expired),
    ("evicted_total", |w| w.storage.evicted),
    ("accounted_bytes", |w| w.bytes as u64),
    ("payload_bytes", |w| w.payload as u64),
    ("objects", |w| w.objects as u64),
    ("shard_budget_bytes", |w| w.budget as u64),
    ("queue_free_slots", |w| w.free_slots as u64),
    ("snapshot_age_seconds", |w| w.at.elapsed().as_secs()),
];
