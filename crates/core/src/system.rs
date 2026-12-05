//! System and agent process load, sampled with `sysinfo`.
//!
//! Cost is kept low: the whole process table (pid → parent only) is read every [`PARENTS_EVERY`] or when a new
//! session appears, and cpu time and memory are read each tick only for processes in the tracked session trees —
//! at most [`PROCESS_BUDGET`] of them, the rest in turns.
//! The disk list is rebuilt every [`DISKS_EVERY`]; space and I/O counters are refreshed each tick.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sysinfo::{CpuRefreshKind, DiskRefreshKind, Disks, MemoryRefreshKind, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate, System};

const PARENTS_EVERY: Duration = Duration::from_secs(10);
const DISKS_EVERY: Duration = Duration::from_secs(30);
/// Processes whose cpu time and memory are read per tick. A larger set is read in turns, so a tick stays cheap with
/// hundreds of child processes; a process that was not read this tick keeps its last values.
const PROCESS_BUDGET: usize = 32;
/// Processes listed per session, busiest first.
const MAX_LISTED: usize = 24;
/// Below this, a counter delta divided by the elapsed time is noise (or an absurd spike), so no rate is given.
const MIN_RATE_ELAPSED: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskSample {
    pub name: String,
    pub mount: String,
    pub total: u64,
    pub available: u64,
    pub read_per_sec: Option<f64>,
    pub write_per_sec: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentProcess {
    /// The session key: `<agent>:<session id>`.
    pub key: String,
    pub pid: u32,
    /// Percent of the whole machine, summed over the session's process tree.
    pub cpu: f32,
    /// RSS bytes, summed over the session's process tree.
    pub memory: u64,
    /// Number of live descendant processes (tools, MCP servers).
    pub children: u32,
    /// The tree's memory as a percentage of the machine's.
    pub memory_share: f32,
    /// The session's own process and its descendants, busiest first; at most [`MAX_LISTED`].
    pub processes: Vec<ProcessUse>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessUse {
    pub pid: u32,
    pub name: String,
    /// Percent of the whole machine.
    pub cpu: f32,
    /// RSS bytes.
    pub memory: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSample {
    pub at: u64,
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub memory_used: u64,
    pub memory_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub disks: Vec<DiskSample>,
    pub net_rx_per_sec: f64,
    pub net_tx_per_sec: f64,
    pub load_average: Option<[f64; 3]>,
    pub uptime_secs: u64,
    pub agents: Vec<AgentProcess>,
    pub agents_cpu: f32,
    pub agents_memory: u64,
    pub sample_ms: f32,
}

/// Bytes per second between two readings of a cumulative counter.
/// `None` when the counter went backwards (wrap or reset) or too little time passed to give a sane value.
pub fn rate(previous: u64, current: u64, elapsed: Duration) -> Option<f64> {
    if current < previous || elapsed < MIN_RATE_ELAPSED {
        return None;
    }
    Some((current - previous) as f64 / elapsed.as_secs_f64())
}

/// Percent of the whole machine a process used between two readings of its accumulated cpu time (milliseconds).
/// 0 when the counter went backwards (the pid was reused) or too little time passed to give a sane value.
pub fn cpu_share(previous_ms: u64, current_ms: u64, elapsed: Duration, logical: f32) -> f32 {
    if current_ms < previous_ms || elapsed < MIN_RATE_ELAPSED || logical <= 0.0 {
        return 0.0;
    }
    let busy = (current_ms - previous_ms) as f64 / (elapsed.as_secs_f64() * 1000.0);
    (busy / f64::from(logical) * 100.0).clamp(0.0, 100.0) as f32
}

/// The pids to read this tick: every root, then `others` in turns starting at `cursor`, `budget` pids in all
/// (always at least one of the others). Returns them with the cursor for the next tick.
pub fn take_turns(roots: &[u32], others: &[u32], cursor: usize, budget: usize) -> (Vec<u32>, usize) {
    let room = budget.saturating_sub(roots.len()).max(1);
    let mut turn = roots.to_vec();
    if others.len() <= room {
        turn.extend_from_slice(others);
        return (turn, 0);
    }
    let start = cursor % others.len();
    turn.extend((0..room).map(|step| others[(start + step) % others.len()]));
    (turn, (start + room) % others.len())
}

/// Sums `(cpu, memory)` over `root` and its descendants, and counts the descendants.
/// Only processes present in `usage` are counted or descended into, so a subtree that belongs to another session
/// can be cut off by leaving it out of `usage`. A missing root gives zeros; parent cycles terminate.
pub fn tree_usage(root: u32, parents: &HashMap<u32, u32>, usage: &HashMap<u32, (f32, u64)>) -> (f32, u64, u32) {
    let Some(&(mut cpu, mut memory)) = usage.get(&root) else {
        return (0.0, 0, 0);
    };
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&pid, &parent) in parents {
        if pid != parent {
            children.entry(parent).or_default().push(pid);
        }
    }
    let mut seen = HashSet::from([root]);
    let mut stack = vec![root];
    let mut count = 0;
    while let Some(pid) = stack.pop() {
        for &child in children.get(&pid).into_iter().flatten() {
            if !seen.insert(child) {
                continue;
            }
            let Some(&(c, m)) = usage.get(&child) else { continue };
            cpu += c;
            memory += m;
            count += 1;
            stack.push(child);
        }
    }
    (cpu, memory, count)
}

/// Assigns every process to at most one root: the nearest ancestor (or itself) that is a root.
/// A session started from inside another session therefore owns its own subtree, and nothing is counted twice.
/// Returns pid → owning root pid; roots own themselves. Parent cycles terminate.
pub fn owners(roots: &[u32], parents: &HashMap<u32, u32>) -> HashMap<u32, u32> {
    let roots: HashSet<u32> = roots.iter().copied().collect();
    let mut out = HashMap::new();
    for &pid in parents.keys().chain(roots.iter()) {
        let mut current = pid;
        for _ in 0..=parents.len() {
            if roots.contains(&current) {
                out.insert(pid, current);
                break;
            }
            match parents.get(&current) {
                Some(&parent) if parent != current => current = parent,
                _ => break,
            }
        }
    }
    out
}

/// The processes of one tree as `(pid, cpu, memory)`: by CPU, then memory, then pid; at most `limit`.
pub fn busiest(usage: &HashMap<u32, (f32, u64)>, limit: usize) -> Vec<(u32, f32, u64)> {
    let mut list: Vec<(u32, f32, u64)> = usage.iter().map(|(&pid, &(cpu, memory))| (pid, cpu, memory)).collect();
    list.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));
    list.truncate(limit);
    list
}

/// `part` as a percentage of `total`, at most 100; 0 when the total is unknown.
pub fn share(part: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (part as f64 / total as f64 * 100.0).min(100.0) as f32
}

fn is_loopback(name: &str, data: &sysinfo::NetworkData) -> bool {
    let lower = name.to_lowercase();
    lower == "lo"
        || lower.contains("loopback")
        || (!data.ip_networks().is_empty() && data.ip_networks().iter().all(|n| n.addr.is_loopback()))
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub struct Sampler {
    system: System,
    disks: Disks,
    networks: Networks,
    /// pid → parent pid, links only where the parent started no later than the child (pid reuse guard).
    parents: HashMap<u32, u32>,
    parents_at: Option<Instant>,
    /// Session roots seen at the last full process read; a new root forces a re-read.
    known_roots: HashSet<u32>,
    disks_at: Option<Instant>,
    previous: Option<Instant>,
    disk_counters: HashMap<String, (u64, u64)>,
    net_counters: HashMap<String, (u64, u64)>,
    /// The last reading of every tracked process.
    readings: HashMap<u32, Reading>,
    /// Where the turns through the tracked processes continue.
    cursor: usize,
}

#[derive(Clone, Copy)]
struct Reading {
    cpu_ms: u64,
    at: Instant,
    /// Percent of the whole machine; 0 until the process was read twice.
    cpu: f32,
    memory: u64,
}

impl Default for Sampler {
    fn default() -> Self {
        Sampler::new()
    }
}

impl Sampler {
    pub fn new() -> Self {
        Sampler {
            system: System::new(),
            disks: Disks::new(),
            networks: Networks::new(),
            parents: HashMap::new(),
            parents_at: None,
            known_roots: HashSet::new(),
            disks_at: None,
            previous: None,
            disk_counters: HashMap::new(),
            net_counters: HashMap::new(),
            readings: HashMap::new(),
            cursor: 0,
        }
    }

    pub fn sample(&mut self, sessions: &[(String, u32)]) -> SystemSample {
        let started = Instant::now();
        let elapsed = self.previous.map(|p| started.duration_since(p));
        self.previous = Some(started);
        let first = elapsed.is_none();
        let elapsed = elapsed.unwrap_or_default();

        self.system.refresh_cpu_specifics(CpuRefreshKind::nothing().with_cpu_usage());
        self.system.refresh_memory_specifics(MemoryRefreshKind::everything());
        let clamp = |v: f32| if first || !v.is_finite() { 0.0 } else { v.clamp(0.0, 100.0) };
        let cpu = clamp(self.system.global_cpu_usage());
        let cores: Vec<f32> = self.system.cpus().iter().map(|c| clamp(c.cpu_usage())).collect();
        let logical = self.system.cpus().len().max(1) as f32;

        let memory_total = self.system.total_memory();
        let (agents, agents_cpu, agents_memory) = self.sample_agents(sessions, started, logical, memory_total);
        let disks = self.sample_disks(started, elapsed);
        let (net_rx_per_sec, net_tx_per_sec) = self.sample_network(elapsed);

        SystemSample {
            at: unix_ms(),
            cpu,
            cores,
            memory_used: self.system.used_memory(),
            memory_total: self.system.total_memory(),
            swap_used: self.system.used_swap(),
            swap_total: self.system.total_swap(),
            disks,
            net_rx_per_sec,
            net_tx_per_sec,
            load_average: load_average(),
            uptime_secs: System::uptime(),
            agents,
            agents_cpu,
            agents_memory,
            sample_ms: started.elapsed().as_secs_f32() * 1000.0,
        }
    }

    fn sample_agents(
        &mut self,
        sessions: &[(String, u32)],
        now: Instant,
        logical: f32,
        memory_total: u64,
    ) -> (Vec<AgentProcess>, f32, u64) {
        let roots: Vec<u32> = sessions.iter().map(|(_, pid)| *pid).collect();
        let stale = self.parents_at.is_none_or(|at| now.duration_since(at) >= PARENTS_EVERY);
        if stale || roots.iter().any(|pid| !self.known_roots.contains(pid)) {
            self.system
                .refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
            let processes = self.system.processes();
            self.parents = processes
                .iter()
                .filter_map(|(pid, process)| {
                    let parent_pid = process.parent()?;
                    let parent = processes.get(&parent_pid)?;
                    (parent.start_time() <= process.start_time()).then_some((pid.as_u32(), parent_pid.as_u32()))
                })
                .collect();
            self.parents_at = Some(now);
            self.known_roots = roots.iter().copied().collect();
        }

        let owner = owners(&roots, &self.parents);
        self.readings.retain(|pid, _| owner.contains_key(pid));
        if owner.is_empty() {
            return (Vec::new(), 0.0, 0);
        }
        let mut others: Vec<u32> = owner.keys().copied().filter(|pid| owner[pid] != *pid).collect();
        others.sort_unstable();
        let own_roots: Vec<u32> = roots.iter().copied().filter(|pid| owner.get(pid) == Some(pid)).collect();
        let (turn, cursor) = take_turns(&own_roots, &others, self.cursor, PROCESS_BUDGET);
        self.cursor = cursor;
        let pids: Vec<Pid> = turn.iter().map(|&pid| Pid::from_u32(pid)).collect();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        for pid in turn {
            let Some(process) = self.system.process(Pid::from_u32(pid)) else {
                self.readings.remove(&pid);
                continue;
            };
            let cpu_ms = process.accumulated_cpu_time();
            let cpu = self.readings.get(&pid).map_or(0.0, |before| {
                cpu_share(before.cpu_ms, cpu_ms, now.duration_since(before.at), logical)
            });
            self.readings.insert(
                pid,
                Reading {
                    cpu_ms,
                    at: now,
                    cpu,
                    memory: process.memory(),
                },
            );
        }

        let mut by_root: HashMap<u32, HashMap<u32, (f32, u64)>> = HashMap::new();
        let (mut total_cpu, mut total_memory) = (0.0f32, 0u64);
        for (&pid, &root) in &owner {
            let Some(reading) = self.readings.get(&pid) else { continue };
            total_cpu += reading.cpu;
            total_memory += reading.memory;
            by_root.entry(root).or_default().insert(pid, (reading.cpu, reading.memory));
        }

        let agents = sessions
            .iter()
            .filter_map(|(key, pid)| {
                let usage = by_root.get(pid)?;
                let (cpu, memory, children) = tree_usage(*pid, &self.parents, usage);
                let processes = busiest(usage, MAX_LISTED)
                    .into_iter()
                    .map(|(pid, cpu, memory)| ProcessUse {
                        pid,
                        name: self
                            .system
                            .process(Pid::from_u32(pid))
                            .map_or_else(String::new, |process| process.name().to_string_lossy().into_owned()),
                        cpu,
                        memory,
                    })
                    .collect();
                Some(AgentProcess {
                    key: key.clone(),
                    pid: *pid,
                    cpu: cpu.min(100.0),
                    memory,
                    children,
                    memory_share: share(memory, memory_total),
                    processes,
                })
            })
            .collect();
        (agents, total_cpu.min(100.0), total_memory)
    }

    fn sample_disks(&mut self, now: Instant, elapsed: Duration) -> Vec<DiskSample> {
        if self.disks_at.is_none_or(|at| now.duration_since(at) >= DISKS_EVERY) {
            self.disks
                .refresh_specifics(true, DiskRefreshKind::nothing().with_storage().with_io_usage());
            self.disks_at = Some(now);
        } else {
            for disk in self.disks.list_mut() {
                disk.refresh_specifics(DiskRefreshKind::nothing().with_storage().with_io_usage());
            }
        }
        let mut mounts = HashSet::new();
        let mut counters = HashMap::new();
        let mut out = Vec::new();
        for disk in self.disks.list() {
            let mount = disk.mount_point().to_string_lossy().into_owned();
            if disk.total_space() == 0 || !mounts.insert(mount.clone()) {
                continue;
            }
            let usage = disk.usage();
            let current = (usage.total_read_bytes, usage.total_written_bytes);
            let has_io = current != (0, 0);
            let previous = self.disk_counters.get(&mount).copied();
            let per_sec = |pick: fn((u64, u64)) -> u64| previous.filter(|_| has_io).and_then(|p| rate(pick(p), pick(current), elapsed));
            out.push(DiskSample {
                name: disk.name().to_string_lossy().into_owned(),
                mount: mount.clone(),
                total: disk.total_space(),
                available: disk.available_space(),
                read_per_sec: per_sec(|c| c.0),
                write_per_sec: per_sec(|c| c.1),
            });
            counters.insert(mount, current);
        }
        self.disk_counters = counters;
        out
    }

    fn sample_network(&mut self, elapsed: Duration) -> (f64, f64) {
        self.networks.refresh(true);
        let mut counters = HashMap::new();
        let (mut rx, mut tx) = (0.0, 0.0);
        for (name, data) in self.networks.list() {
            if is_loopback(name, data) {
                continue;
            }
            let current = (data.total_received(), data.total_transmitted());
            if let Some(&previous) = self.net_counters.get(name) {
                rx += rate(previous.0, current.0, elapsed).unwrap_or(0.0);
                tx += rate(previous.1, current.1, elapsed).unwrap_or(0.0);
            }
            counters.insert(name.clone(), current);
        }
        self.net_counters = counters;
        (rx, tx)
    }
}

#[cfg(windows)]
fn load_average() -> Option<[f64; 3]> {
    None
}

#[cfg(not(windows))]
fn load_average() -> Option<[f64; 3]> {
    let load = System::load_average();
    Some([load.one, load.five, load.fifteen])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_from_counters() {
        assert_eq!(rate(1_000, 3_000, Duration::from_secs(2)), Some(1_000.0));
        assert_eq!(rate(5, 5, Duration::from_secs(1)), Some(0.0));
    }

    #[test]
    fn rate_rejects_reset_and_zero_elapsed() {
        assert_eq!(rate(3_000, 1_000, Duration::from_secs(2)), None);
        assert_eq!(rate(0, 1_000, Duration::ZERO), None);
        assert_eq!(rate(0, u64::MAX, Duration::from_micros(1)), None);
    }

    fn map(pairs: &[(u32, u32)]) -> HashMap<u32, u32> {
        pairs.iter().copied().collect()
    }

    #[test]
    fn cpu_share_of_the_whole_machine() {
        // 2 s of cpu time in 2 s on a 4-core machine is one core: 25 %.
        assert!((cpu_share(1_000, 3_000, Duration::from_secs(2), 4.0) - 25.0).abs() < 1e-4);
        // Read after three ticks, the share is the average over the three.
        assert!((cpu_share(0, 1_500, Duration::from_secs(6), 1.0) - 25.0).abs() < 1e-4);
        assert_eq!(cpu_share(5_000, 5_000, Duration::from_secs(2), 8.0), 0.0);
        assert_eq!(cpu_share(0, 80_000, Duration::from_secs(2), 4.0), 100.0, "never above the machine");
    }

    #[test]
    fn cpu_share_rejects_reused_pids_and_tiny_intervals() {
        assert_eq!(cpu_share(9_000, 40, Duration::from_secs(2), 4.0), 0.0, "a new process took the pid");
        assert_eq!(cpu_share(0, 50, Duration::from_millis(5), 4.0), 0.0);
        assert_eq!(cpu_share(0, 50, Duration::ZERO, 4.0), 0.0);
        assert_eq!(cpu_share(0, 50, Duration::from_secs(2), 0.0), 0.0);
    }

    #[test]
    fn turns_read_every_root_and_rotate_through_the_rest() {
        let others: Vec<u32> = (10..20).collect();
        assert_eq!(
            take_turns(&[1, 2], &others[..3], 7, 8),
            (vec![1, 2, 10, 11, 12], 0),
            "everything fits"
        );
        let (first, cursor) = take_turns(&[1, 2], &others, 0, 6);
        assert_eq!((first, cursor), (vec![1, 2, 10, 11, 12, 13], 4));
        let (second, cursor) = take_turns(&[1, 2], &others, cursor, 6);
        assert_eq!((second, cursor), (vec![1, 2, 14, 15, 16, 17], 8));
        let (third, cursor) = take_turns(&[1, 2], &others, cursor, 6);
        assert_eq!((third, cursor), (vec![1, 2, 18, 19, 10, 11], 2), "wraps around");
        // More roots than the budget still makes progress through the others.
        assert_eq!(take_turns(&[1, 2, 3], &others, 9, 2), (vec![1, 2, 3, 19], 0));
        assert_eq!(take_turns(&[], &[], 5, 4), (vec![], 0));
        // A cursor left over from a longer list is brought back into range.
        assert_eq!(take_turns(&[], &[7, 8, 9], 11, 2), (vec![9, 7], 1));
    }

    #[test]
    fn tree_sums_descendants() {
        // 10 → 11 → 12, 10 → 13; 20 is unrelated
        let parents = map(&[(11, 10), (12, 11), (13, 10), (20, 1)]);
        let usage = HashMap::from([(10, (1.0, 100)), (11, (2.0, 10)), (12, (3.0, 1)), (13, (0.5, 5)), (20, (9.0, 999))]);
        assert_eq!(tree_usage(10, &parents, &usage), (6.5, 116, 3));
        assert_eq!(tree_usage(11, &parents, &usage), (5.0, 11, 1));
    }

    #[test]
    fn tree_missing_root_is_zero() {
        let parents = map(&[(11, 10)]);
        let usage = HashMap::from([(11, (2.0, 10))]);
        assert_eq!(tree_usage(10, &parents, &usage), (0.0, 0, 0));
    }

    #[test]
    fn tree_terminates_on_cycles() {
        let parents = map(&[(10, 12), (11, 10), (12, 11), (13, 13)]);
        let usage = HashMap::from([(10, (1.0, 1)), (11, (1.0, 1)), (12, (1.0, 1)), (13, (1.0, 1))]);
        assert_eq!(tree_usage(10, &parents, &usage), (3.0, 3, 2));
        assert_eq!(tree_usage(13, &parents, &usage), (1.0, 1, 0));
    }

    #[test]
    fn tree_stops_at_processes_left_out() {
        // 11 is left out of usage (owned elsewhere), so 12 below it is not reached.
        let parents = map(&[(11, 10), (12, 11)]);
        let usage = HashMap::from([(10, (1.0, 1)), (12, (1.0, 1))]);
        assert_eq!(tree_usage(10, &parents, &usage), (1.0, 1, 0));
    }

    #[test]
    fn owners_give_nested_sessions_their_own_subtree() {
        // session 10 runs a shell 11 that started session 20; 20 runs tool 21; 10 also runs tool 12.
        let parents = map(&[(10, 1), (11, 10), (12, 10), (20, 11), (21, 20), (30, 1)]);
        let owner = owners(&[10, 20], &parents);
        assert_eq!(owner.get(&10), Some(&10));
        assert_eq!(owner.get(&11), Some(&10));
        assert_eq!(owner.get(&12), Some(&10));
        assert_eq!(owner.get(&20), Some(&20));
        assert_eq!(owner.get(&21), Some(&20));
        assert_eq!(owner.get(&30), None);
        assert_eq!(owner.get(&1), None);
    }

    #[test]
    fn owners_terminate_on_cycles_and_include_lone_roots() {
        let parents = map(&[(1, 2), (2, 3), (3, 1)]);
        let owner = owners(&[99], &parents);
        assert_eq!(owner, HashMap::from([(99, 99)]));
    }

    #[test]
    fn nested_sessions_are_not_double_counted() {
        let parents = map(&[(11, 10), (20, 11), (21, 20)]);
        let usage = HashMap::from([(10, (1.0, 1)), (11, (1.0, 1)), (20, (1.0, 1)), (21, (1.0, 1))]);
        let owner = owners(&[10, 20], &parents);
        let only = |root: u32| -> HashMap<u32, (f32, u64)> {
            usage
                .iter()
                .filter(|(pid, _)| owner.get(pid) == Some(&root))
                .map(|(k, v)| (*k, *v))
                .collect()
        };
        assert_eq!(tree_usage(10, &parents, &only(10)), (2.0, 2, 1));
        assert_eq!(tree_usage(20, &parents, &only(20)), (2.0, 2, 1));
    }

    #[test]
    fn lists_the_busiest_processes_first() {
        let usage = HashMap::from([(1, (0.5, 100)), (2, (3.0, 50)), (3, (0.5, 900)), (4, (0.0, 10))]);
        assert_eq!(busiest(&usage, 3), [(2, 3.0, 50), (3, 0.5, 900), (1, 0.5, 100)]);
        assert!(busiest(&HashMap::new(), 3).is_empty());
    }

    #[test]
    fn share_is_a_percentage_of_a_known_total() {
        assert_eq!(share(1, 4), 25.0);
        assert_eq!(share(9, 4), 100.0);
        assert_eq!(share(5, 0), 0.0);
    }

    #[test]
    fn sampler_first_sample_has_no_rates() {
        let mut sampler = Sampler::new();
        let first = sampler.sample(&[("self".into(), std::process::id())]);
        assert_eq!(first.cpu, 0.0);
        assert_eq!((first.net_rx_per_sec, first.net_tx_per_sec), (0.0, 0.0));
        assert!(first.disks.iter().all(|d| d.read_per_sec.is_none() && d.write_per_sec.is_none()));
        assert!(first.memory_total > 0);
        assert_eq!(first.agents.len(), 1);
        assert!(first.agents[0].memory > 0);
        assert_eq!(first.agents[0].cpu, 0.0);
        assert_eq!(first.agents_memory, first.agents[0].memory);
    }
}
