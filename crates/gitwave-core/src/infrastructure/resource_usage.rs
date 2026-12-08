//! Process-tree CPU and physical memory sampling for the debug resource monitor.
//!
//! Aggregates the current GitWave process together with all of its descendant
//! processes (such as `git` subprocesses). CPU usage is reported on a per-core
//! 100% scale (matching macOS Activity Monitor and Linux `top`).

use std::collections::{HashMap, HashSet, VecDeque};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// Point-in-time resource usage snapshot for GitWave and its child processes.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ResourceUsageSnapshot {
    /// Total CPU percentage across main + child processes (`None` on initial baseline sample).
    pub total_cpu_percent: Option<f32>,
    /// Main process CPU percentage (`None` on initial baseline sample).
    pub main_cpu_percent: Option<f32>,
    /// Aggregated child processes CPU percentage (`None` on initial baseline sample).
    pub children_cpu_percent: Option<f32>,
    /// Total physical memory (RSS / Working Set) in bytes across main + child processes.
    pub total_memory_bytes: u64,
    /// Main process physical memory in bytes.
    pub main_memory_bytes: u64,
    /// Aggregated child processes physical memory in bytes.
    pub children_memory_bytes: u64,
    /// Number of active descendant processes included in the snapshot.
    pub child_count: usize,
}

/// Reusable sampler that retains `sysinfo::System` state between ticks so CPU
/// deltas are computed accurately across consecutive samples.
pub struct ResourceUsageSampler {
    system: Option<System>,
    root_pid: Pid,
    has_baseline: bool,
}

impl Default for ResourceUsageSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourceUsageSampler {
    pub fn new() -> Self {
        let system = match System::new() {
            Ok(system) => Some(system),
            Err(error) => {
                tracing::warn!(%error, "failed to initialize sysinfo::System for resource monitor");
                None
            }
        };
        Self {
            system,
            root_pid: Pid::from_u32(std::process::id()),
            has_baseline: false,
        }
    }

    /// Returns `true` when the underlying OS process sampler initialized successfully.
    pub fn is_available(&self) -> bool {
        self.system.is_some()
    }

    /// Refreshes process metrics and returns the current process-tree snapshot.
    ///
    /// Uses a two-phase refresh so CPU and memory syscalls only run for the
    /// GitWave process tree rather than every process on the machine.
    /// The first call establishes the CPU baseline and returns `None` for CPU
    /// percentages while still reporting physical memory immediately.
    pub fn sample(&mut self) -> ResourceUsageSnapshot {
        let Some(system) = self.system.as_mut() else {
            return ResourceUsageSnapshot::default();
        };

        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );

        let tree_pids = collect_process_tree_pids(self.root_pid, system.processes());
        if !tree_pids.is_empty() {
            let refresh_kind = ProcessRefreshKind::nothing().with_cpu().with_memory();
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&tree_pids),
                false,
                refresh_kind,
            );
        }

        let metrics: Vec<(Pid, Option<Pid>, f32, u64)> = tree_pids
            .into_iter()
            .filter_map(|pid| {
                let process = system.process(pid)?;
                Some((
                    pid,
                    process.parent(),
                    sanitize_cpu(process.cpu_usage()),
                    process.memory(),
                ))
            })
            .collect();

        let include_cpu = self.has_baseline;
        self.has_baseline = true;
        aggregate_process_tree(self.root_pid, &metrics, include_cpu)
    }
}

fn collect_process_tree_pids(
    root_pid: Pid,
    processes: &HashMap<Pid, sysinfo::Process>,
) -> Vec<Pid> {
    let mut children_by_parent: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for (&pid, process) in processes {
        if let Some(parent_pid) = process.parent() {
            children_by_parent.entry(parent_pid).or_default().push(pid);
        }
    }

    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    let mut tree_pids = Vec::new();
    if processes.contains_key(&root_pid) {
        visited.insert(root_pid);
        queue.push_back(root_pid);
    }

    while let Some(pid) = queue.pop_front() {
        tree_pids.push(pid);
        if let Some(children) = children_by_parent.get(&pid) {
            for &child in children {
                if visited.insert(child) {
                    queue.push_back(child);
                }
            }
        }
    }

    tree_pids
}

fn sanitize_cpu(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn aggregate_process_tree(
    root_pid: Pid,
    processes: &[(Pid, Option<Pid>, f32, u64)],
    include_cpu: bool,
) -> ResourceUsageSnapshot {
    let mut by_pid: HashMap<Pid, (f32, u64)> = HashMap::with_capacity(processes.len());
    let mut children_by_parent: HashMap<Pid, Vec<Pid>> = HashMap::new();

    for &(pid, parent, cpu, memory) in processes {
        by_pid.insert(pid, (cpu, memory));
        if let Some(parent_pid) = parent {
            children_by_parent.entry(parent_pid).or_default().push(pid);
        }
    }

    let (main_cpu, main_memory_bytes) = by_pid.get(&root_pid).copied().unwrap_or((0.0, 0));

    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    visited.insert(root_pid);
    if let Some(children) = children_by_parent.get(&root_pid) {
        queue.extend(children.iter().copied());
    }

    let mut child_count = 0_usize;
    let mut children_cpu = 0.0_f32;
    let mut children_memory_bytes = 0_u64;

    while let Some(pid) = queue.pop_front() {
        if !visited.insert(pid) {
            continue;
        }
        if let Some(&(cpu, memory)) = by_pid.get(&pid) {
            child_count += 1;
            children_cpu += cpu;
            children_memory_bytes = children_memory_bytes.saturating_add(memory);
        }
        if let Some(grandchildren) = children_by_parent.get(&pid) {
            queue.extend(grandchildren.iter().copied());
        }
    }

    ResourceUsageSnapshot {
        total_cpu_percent: include_cpu.then_some(main_cpu + children_cpu),
        main_cpu_percent: include_cpu.then_some(main_cpu),
        children_cpu_percent: include_cpu.then_some(children_cpu),
        total_memory_bytes: main_memory_bytes.saturating_add(children_memory_bytes),
        main_memory_bytes,
        children_memory_bytes,
        child_count,
    }
}

/// Formats CPU percentage for compact display (`--` before baseline is ready).
pub fn format_cpu_percent(cpu: Option<f32>) -> String {
    match cpu {
        Some(value) if value.is_finite() => format!("{:.1}%", value.max(0.0)),
        _ => "--".to_owned(),
    }
}

/// Formats physical memory in bytes using compact binary MB/GB units.
pub fn format_memory_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let rounded_mib = (bytes as f64 / MIB).round() as u64;
    if rounded_mib >= 1024 {
        format!("{:.1} GB", bytes as f64 / GIB)
    } else {
        format!("{rounded_mib} MB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_main_and_descendant_processes_only() {
        let root = Pid::from_u32(100);
        let child_a = Pid::from_u32(101);
        let child_b = Pid::from_u32(102);
        let grandchild = Pid::from_u32(103);
        let unrelated = Pid::from_u32(999);

        let processes = vec![
            (root, Some(Pid::from_u32(1)), 12.5, 100 * 1024 * 1024),
            (child_a, Some(root), 30.0, 20 * 1024 * 1024),
            (child_b, Some(root), 5.5, 10 * 1024 * 1024),
            (grandchild, Some(child_a), 2.0, 5 * 1024 * 1024),
            (unrelated, Some(Pid::from_u32(1)), 88.0, 500 * 1024 * 1024),
        ];

        let snapshot = aggregate_process_tree(root, &processes, true);
        assert_eq!(snapshot.main_cpu_percent, Some(12.5));
        assert_eq!(snapshot.children_cpu_percent, Some(37.5));
        assert_eq!(snapshot.total_cpu_percent, Some(50.0));
        assert_eq!(snapshot.main_memory_bytes, 100 * 1024 * 1024);
        assert_eq!(snapshot.children_memory_bytes, 35 * 1024 * 1024);
        assert_eq!(snapshot.total_memory_bytes, 135 * 1024 * 1024);
        assert_eq!(snapshot.child_count, 3);
    }

    #[test]
    fn baseline_sample_omits_cpu_but_keeps_memory() {
        let root = Pid::from_u32(42);
        let processes = vec![(root, None, 15.0, 64 * 1024 * 1024)];

        let snapshot = aggregate_process_tree(root, &processes, false);
        assert_eq!(snapshot.total_cpu_percent, None);
        assert_eq!(snapshot.main_cpu_percent, None);
        assert_eq!(snapshot.children_cpu_percent, None);
        assert_eq!(snapshot.total_memory_bytes, 64 * 1024 * 1024);
        assert_eq!(snapshot.child_count, 0);
    }

    #[test]
    fn handles_parent_cycles_without_infinite_loop() {
        let root = Pid::from_u32(10);
        let child = Pid::from_u32(11);
        let processes = vec![
            (root, Some(child), 1.0, 1024),
            (child, Some(root), 2.0, 2048),
        ];

        let snapshot = aggregate_process_tree(root, &processes, true);
        assert_eq!(snapshot.child_count, 1);
        assert_eq!(snapshot.total_memory_bytes, 3072);
    }

    #[test]
    fn formats_cpu_and_memory_compactly() {
        assert_eq!(format_cpu_percent(None), "--");
        assert_eq!(format_cpu_percent(Some(0.0)), "0.0%");
        assert_eq!(format_cpu_percent(Some(142.36)), "142.4%");
        assert_eq!(format_cpu_percent(Some(-1.0)), "0.0%");
        assert_eq!(format_cpu_percent(Some(f32::NAN)), "--");

        assert_eq!(format_memory_bytes(0), "0 MB");
        assert_eq!(format_memory_bytes(148 * 1024 * 1024), "148 MB");
        assert_eq!(
            format_memory_bytes((1023.6 * 1024.0 * 1024.0) as u64),
            "1.0 GB"
        );
        assert_eq!(
            format_memory_bytes((1.5 * 1024.0 * 1024.0 * 1024.0) as u64),
            "1.5 GB"
        );
    }

    #[test]
    fn live_sampler_reports_current_process_memory() {
        let mut sampler = ResourceUsageSampler::new();
        assert!(sampler.is_available());
        let first = sampler.sample();
        assert_eq!(first.total_cpu_percent, None);
        assert!(first.main_memory_bytes > 0);

        let second = sampler.sample();
        assert!(second.total_cpu_percent.is_some());
        assert!(second.total_memory_bytes >= second.main_memory_bytes);
    }

    #[test]
    fn unavailable_sampler_degrades_gracefully_without_panicking() {
        let mut sampler = ResourceUsageSampler {
            system: None,
            root_pid: Pid::from_u32(std::process::id()),
            has_baseline: false,
        };
        assert!(!sampler.is_available());
        for _ in 0..2 {
            let snapshot = sampler.sample();
            assert_eq!(snapshot, ResourceUsageSnapshot::default());
        }
        assert!(!sampler.has_baseline);
    }
}
