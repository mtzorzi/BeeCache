//! Startup planning is independent of the worker hot path.
mod config;
mod linux;
use config::Config;
use std::sync::atomic::{AtomicBool, Ordering};

const MIB: u64 = 1 << 20;
const BASE: u64 = 8 * MIB;
const WORKER: u64 = 3 * MIB;
const CONNECTION: u64 = 4 * MIB;
const MAX_QUEUE: usize = 256;
static PRESSURE: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct Limits {
    memory: u64,
    free: u64,
    cpus: usize,
    fds: usize,
    container: bool,
    current: Option<u64>,
    memory_bound: bool,
    cpu_bound: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Plan {
    pub workers: usize,
    pub queue: usize,
    pub storage: usize,
    pub connections: usize,
    pub buffer: usize,
    pub reply_buffer: usize,
    pub target: u64,
    low: u64,
}

fn bounded(
    request: Option<usize>,
    ceiling: usize,
    error: &'static str,
) -> Result<usize, &'static str> {
    let n = request.unwrap_or(ceiling);
    if n == 0 || n > ceiling {
        Err(error)
    } else {
        Ok(n)
    }
}

impl Plan {
    pub fn load() -> Result<Self, &'static str> {
        let limits = linux::detect();
        let config = Config::load()?;
        let plan = Self::size(limits, &config)?;
        crate::event(
            "resources",
            serde_json::json!({
               "cpu":limits.cpus,"memory":limits.memory,"available":limits.free,"remaining_fds":limits.fds,
               "cgroup_cpu":limits.cpu_bound,"cgroup_memory":limits.memory_bound,"container":limits.container,
               "target":plan.target,"workers":plan.workers,"storage":plan.storage,"connections":plan.connections,
               "queue":plan.queue,"read_max":plan.buffer,
               "reply_buffer_limit_bytes":plan.reply_buffer
            }),
        );
        Ok(plan)
    }

    fn size(l: Limits, c: &Config) -> Result<Self, &'static str> {
        let percent = c.number("memory_target_percent")?.unwrap_or(75);
        if !(70..=80).contains(&percent) {
            return Err("memory target must be 70 through 80");
        }
        let mut memory = l.memory.min(l.free);
        let mut cpus = l.cpus.min(64);
        let hint = c.number("memory_request_bytes")?;
        let milli = c.number("cpu_request_millis")?;
        if !l.memory_bound {
            if let Some(n) = hint {
                memory = memory.min(n as u64)
            } else if l.container {
                memory = memory.min(256 * MIB)
            }
        }
        if !l.cpu_bound {
            if let Some(n) = milli {
                cpus = cpus.min((n / 1000).max(1))
            } else if l.container {
                cpus = cpus.min(2)
            }
        }
        let target = (memory / 100) * percent as u64 + (memory % 100) * percent as u64 / 100;
        let storage =
            c.0.get("storage_bytes")
                .map(|v| super::storage_bytes(v))
                .transpose()?;
        let minimum = beecache::storage::Shard::new()
            .memory_usage()
            .accounted_bytes;
        let fd = l.fds.saturating_sub(32);
        let requested = c.number("max_connections")?;
        let reserve = requested.unwrap_or(1);
        if reserve > 1024 {
            return Err("connection limit exceeds safety ceiling");
        }
        let mut ceiling = cpus.min(fd.saturating_sub(reserve) / 6);
        while ceiling > 0
            && (target.saturating_sub(BASE + CONNECTION * reserve as u64 + WORKER * ceiling as u64)
                < storage.unwrap_or(minimum * ceiling) as u64
                || storage.is_some_and(|s| s / ceiling < minimum))
        {
            ceiling -= 1;
        }
        // Leave room for useful storage on high-core, low-memory hosts.
        let auto_workers = ceiling.min((target / (12 * MIB)).max(1) as usize);
        let workers = bounded(
            c.number("workers")?.or(Some(auto_workers)),
            ceiling,
            "workers or storage exceed CPU, memory or descriptor capacity",
        )?;
        let pool = target - BASE - WORKER * workers as u64;
        let conn_max =
            ((pool - storage.unwrap_or(minimum * workers) as u64) / CONNECTION).min(1024) as usize;
        let cap = conn_max.min(fd - workers * 6);
        let auto = cap.min((pool / (4 * CONNECTION)).max(1) as usize);
        let connections = bounded(
            requested.or(Some(auto)),
            cap,
            "connection limit exceeds available resources",
        )?;
        let available = pool - CONNECTION * connections as u64;
        let storage = storage.unwrap_or(available.min(isize::MAX as u64) as usize);
        if storage / workers < minimum {
            return Err("storage below empty shard cost");
        }
        let auto_queue = MAX_QUEUE.min(connections.div_ceil(workers) * 2);
        let queue = bounded(
            c.number("queue_capacity")?.or(Some(auto_queue)),
            MAX_QUEUE,
            "queue exceeds reserved worker capacity",
        )?;
        let buffer = if target < 128 * MIB {
            2048
        } else if target < 512 * MIB {
            4096
        } else {
            8192
        };
        // A configured ceiling may only reduce the automatic allowance.
        let reply_buffer = match c.0.get("reply_buffer_limit_bytes").map(String::as_str) {
            None | Some("auto") => buffer,
            Some(value) => match super::storage_bytes(value) {
                Ok(n) if n > 0 => n.min(buffer),
                _ => return Err("reply_buffer_limit_bytes requires auto or a positive byte size"),
            },
        };
        Ok(Self {
            workers,
            queue,
            storage,
            connections,
            buffer,
            reply_buffer,
            target,
            low: (memory / 16).min(32 * MIB),
        })
    }

    pub async fn sample(&self) -> (Option<u64>, Option<u64>, u64) {
        let (rss, current, free) = tokio::task::spawn_blocking(|| {
            let l = linux::detect();
            (linux::rss(), l.current, l.free)
        })
        .await
        .unwrap_or((None, None, 0));
        let old = under_pressure();
        let new = pressure(free, self.low, old);
        PRESSURE.store(new, Ordering::Relaxed);
        if old != new {
            crate::event("memory_pressure", serde_json::json!({"active":new}));
        }
        (rss, current, free)
    }
}

fn pressure(free: u64, low: u64, previous: bool) -> bool {
    free < if previous { low * 2 } else { low }
}

pub fn under_pressure() -> bool {
    PRESSURE.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn host() -> Limits {
        Limits {
            memory: 1024 * MIB,
            free: 512 * MIB,
            cpus: 8,
            fds: 256,
            container: false,
            cpu_bound: false,
            current: None,
            memory_bound: false,
        }
    }
    fn options(pairs: &[(&str, &str)]) -> Config {
        Config(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    #[test]
    fn resource_budget_includes_non_storage_and_handles_pressure() {
        let p = Plan::size(host(), &Config::default()).unwrap();
        assert_eq!(p.target, 384 * MIB);
        assert_eq!(p.workers, 8);
        assert_eq!(
            p.storage as u64 + CONNECTION * p.connections as u64 + BASE + WORKER * p.workers as u64,
            p.target
        );
        assert!(pressure(p.low - 1, p.low, false));
        assert!(pressure(p.low, p.low, true));
        assert!(!pressure(p.low * 2, p.low, true));
    }

    #[test]
    fn resource_reply_ceiling_only_reduces_retention() {
        for (free, expected) in [(96, 2048), (512, 4096), (1024, 8192)] {
            let limits = Limits {
                free: free * MIB,
                ..host()
            };
            let default = Plan::size(limits, &Config::default()).unwrap();
            assert_eq!((default.buffer, default.reply_buffer), (expected, expected));
            for (value, cap) in [
                ("auto", expected),
                ("32KiB", expected),
                ("1K", 1024),
                ("777", 777),
            ] {
                let plan =
                    Plan::size(limits, &options(&[("reply_buffer_limit_bytes", value)])).unwrap();
                assert_eq!((plan.buffer, plan.reply_buffer), (expected, cap));
                assert_eq!(plan.storage, default.storage);
                assert_eq!(plan.connections, default.connections);
            }
        }
        for invalid in ["", "0", "-1", "1.5K", "18446744073709551616", "16KiB!"] {
            assert!(
                Plan::size(host(), &options(&[("reply_buffer_limit_bytes", invalid)])).is_err()
            );
        }
    }

    #[test]
    fn resource_caps_and_overrides() {
        for pair in [
            ("workers", "9"),
            ("storage_bytes", "512MiB"),
            ("workers", "0"),
            ("max_connections", "200"),
            ("queue_capacity", "257"),
            ("memory_target_percent", "81"),
            ("memory_target_percent", "69"),
            ("storage_bytes", "0"),
            ("storage_bytes", "18446744073709551615"),
        ] {
            assert!(Plan::size(host(), &options(&[pair])).is_err(), "{pair:?}");
        }
        let mut l = host();
        l.fds = 39;
        let plan = Plan::size(l, &Config::default()).unwrap();
        assert_eq!((plan.workers, plan.connections), (1, 1));
        l.fds = 38;
        assert!(Plan::size(l, &Config::default()).is_err());
        l = host();
        l.free = 10 * MIB;
        assert!(Plan::size(l, &Config::default()).is_err());
    }

    #[test]
    fn resource_container_hints_and_native_limits() {
        let mut l = host();
        l.container = true;
        let p = Plan::size(l, &Config::default()).unwrap();
        assert_eq!((p.workers, p.target), (2, 192 * MIB));
        let hints = options(&[
            ("cpu_request_millis", "500"),
            ("memory_request_bytes", "134217728"),
        ]);
        let p = Plan::size(l, &hints).unwrap();
        assert_eq!((p.workers, p.target), (1, 96 * MIB));
        l.memory_bound = true;
        l.cpu_bound = true;
        let p = Plan::size(l, &hints).unwrap();
        assert_eq!((p.workers, p.target), (8, 384 * MIB));
    }
}
