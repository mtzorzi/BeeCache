//! Linux exposes the task's effective affinity and inherited controller limits.
use super::{Limits, MIB};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

fn read(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok()
}

fn number(path: impl AsRef<Path>) -> Option<u64> {
    read(path)?.trim().parse().ok()
}

fn kib(info: &str, key: &str) -> Option<u64> {
    info.lines()
        .find_map(|line| line.strip_prefix(key))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}

fn cpu_count(list: &str) -> Option<usize> {
    list.trim()
        .split(',')
        .try_fold(0usize, |sum, part| {
            let (start, end) = part.split_once('-').unwrap_or((part, part));
            let width = end
                .parse::<usize>()
                .ok()?
                .checked_sub(start.parse().ok()?)?;
            sum.checked_add(width)?.checked_add(1)
        })
        .filter(|n| *n > 0)
}

fn quota(q: u64, period: u64) -> Option<usize> {
    usize::try_from(q.checked_div(period)?.max(1)).ok()
}

fn group(limits: &mut Limits, path: &Path, v2: bool) {
    let (max, current) = if v2 {
        ("memory.max", "memory.current")
    } else {
        ("memory.limit_in_bytes", "memory.usage_in_bytes")
    };
    let usage = number(path.join(current));
    if limits.current.is_none() {
        limits.current = usage;
    }
    if let Some(cap) = number(path.join(max)).filter(|n| *n < (1u64 << 60)) {
        limits.memory = limits.memory.min(cap);
        let used = usage.unwrap_or(cap);
        limits.free = limits.free.min(cap.saturating_sub(used));
        limits.memory_bound = true;
    }
    let cpu = if v2 {
        read(path.join("cpu.max")).and_then(|s| {
            let mut parts = s.split_whitespace();
            quota(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?)
        })
    } else {
        number(path.join("cpu.cfs_quota_us"))
            .zip(number(path.join("cpu.cfs_period_us")))
            .and_then(|(q, p)| quota(q, p))
    };
    if let Some(n) = cpu {
        limits.cpus = limits.cpus.min(n);
        limits.cpu_bound = true;
    }
    for name in [
        "cpuset.cpus.effective",
        "cpuset.effective_cpus",
        "cpuset.cpus",
    ] {
        if let Some(n) = read(path.join(name)).and_then(|s| cpu_count(&s)) {
            limits.cpus = limits.cpus.min(n);
            break;
        }
    }
}

// Match controllers by mount, including delegated roots and cgroup namespaces.
fn hierarchy(limits: &mut Limits, mounts: &str, membership: &str) {
    for line in mounts.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let mut fields = right.split_whitespace();
        let v2 = match fields.next() {
            Some("cgroup2") => true,
            Some("cgroup") => false,
            _ => continue,
        };
        let options = fields.nth(1).unwrap_or("");
        let mut fields = left.split_whitespace().skip(3);
        let (Some(root), Some(mount)) = (fields.next(), fields.next()) else {
            continue;
        };
        let mount = PathBuf::from(mount.replace("\\040", " "));
        let root = root.replace("\\040", " ");
        for entry in membership.lines() {
            let mut parts = entry.splitn(3, ':');
            let (Some(ctrl), Some(dir)) = (parts.nth(1), parts.next()) else {
                continue;
            };
            if v2 != ctrl.is_empty()
                || (!v2 && !ctrl.split(',').any(|c| options.split(',').any(|o| o == c)))
            {
                continue;
            }
            let path = Path::new(dir);
            let rel = path.strip_prefix(&root).or_else(|_| path.strip_prefix("/"));
            let Ok(rel) = rel else { continue };
            if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
                continue;
            }
            let mut cursor = mount.join(rel);
            loop {
                group(limits, &cursor, v2);
                if cursor == mount || !cursor.pop() {
                    break;
                }
            }
        }
    }
}

pub(super) fn rss() -> Option<u64> {
    kib(&read("/proc/self/status")?, "VmRSS:")
}

pub(super) fn detect() -> Limits {
    let info = read("/proc/meminfo").unwrap_or_default();
    let memory = kib(&info, "MemTotal:").unwrap_or(256 * MIB);
    let fd = read("/proc/self/limits")
        .and_then(|text| {
            text.lines()
                .find_map(|l| l.strip_prefix("Max open files"))?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .unwrap_or(256usize);
    let open = fs::read_dir("/proc/self/fd")
        .map(|d| d.count())
        .unwrap_or(8);
    let mut limits = Limits {
        memory,
        free: kib(&info, "MemAvailable:").unwrap_or(memory.min(256 * MIB)),
        cpus: std::thread::available_parallelism().map_or(1, usize::from),
        fds: fd.saturating_sub(open),
        container: Path::new("/.dockerenv").exists()
            || Path::new("/run/.containerenv").exists()
            || std::env::var_os("KUBERNETES_SERVICE_HOST").is_some()
            || std::env::var_os("container").is_some(),
        current: None,
        memory_bound: false,
        cpu_bound: false,
    };
    if let Some(affinity) = read("/proc/self/status").and_then(|s| {
        s.lines()
            .find_map(|l| l.strip_prefix("Cpus_allowed_list:"))
            .and_then(cpu_count)
    }) {
        limits.cpus = limits.cpus.min(affinity);
    }
    let groups = read("/proc/self/cgroup").unwrap_or_default();
    limits.container |= ["docker", "kubepods", "containerd", "libpod"]
        .iter()
        .any(|k| groups.contains(k));
    hierarchy(
        &mut limits,
        &read("/proc/self/mountinfo").unwrap_or_default(),
        &groups,
    );
    limits
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resource_hierarchies_and_affinity() {
        assert_eq!(cpu_count("0-2,5,7-8"), Some(6));
        assert_eq!(cpu_count("3-1"), None);
        assert_eq!(quota(25000, 100000), Some(1));
        assert_eq!(quota(25000, 0), None);
        let base = std::env::temp_dir().join(format!("beecache-cgroup-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let child = base.join("pod");
        fs::create_dir(&child).unwrap();
        let initial = Limits {
            memory: 2048,
            free: 2048,
            cpus: 16,
            fds: 512,
            container: true,
            cpu_bound: false,
            current: None,
            memory_bound: false,
        };
        for (v2, kind, member, limit, usage) in [
            (
                true,
                "cgroup2 cgroup rw",
                "0::/tenant/pod",
                "memory.max",
                "memory.current",
            ),
            (
                false,
                "cgroup cgroup rw,cpu,memory",
                "2:cpu,memory:/tenant/pod",
                "memory.limit_in_bytes",
                "memory.usage_in_bytes",
            ),
        ] {
            fs::write(base.join(limit), "1024").unwrap();
            fs::write(base.join(usage), "950").unwrap();
            fs::write(child.join(limit), "512").unwrap();
            fs::write(child.join(usage), "100").unwrap();
            if v2 {
                fs::write(base.join("cpu.max"), "250000 100000").unwrap();
                fs::write(child.join("cpu.max"), "max 100000").unwrap();
            } else {
                fs::write(base.join("cpu.cfs_quota_us"), "250000").unwrap();
                fs::write(base.join("cpu.cfs_period_us"), "100000").unwrap();
            }
            let mounts = format!("3 2 0:3 /tenant {} rw - {kind}", base.display());
            let mut l = initial;
            hierarchy(&mut l, &mounts, member);
            assert_eq!((l.memory, l.free, l.cpus), (512, 74, 2));
            fs::write(child.join("cpuset.cpus"), "3").unwrap();
            hierarchy(&mut l, &mounts, member);
            assert_eq!(l.cpus, 1);
            fs::remove_file(child.join("cpuset.cpus")).unwrap();
        }
        fs::remove_dir_all(base).unwrap();
    }
}
