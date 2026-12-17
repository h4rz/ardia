#[cfg(windows)]
mod windows;

use std::cell::Cell;

#[cfg(any(windows, test))]
use std::collections::{HashMap, HashSet, VecDeque};

use crate::busy_tabs::CpuReading;

#[cfg(any(windows, test))]
pub(crate) fn bytes_from_memory_counters(
    returned_cb: usize,
    ex2_size: usize,
    private_working_set: u64,
    private_usage: u64,
) -> u64 {
    if returned_cb >= ex2_size {
        private_working_set
    } else {
        private_usage
    }
}

#[cfg(any(windows, test))]
pub(crate) fn collect_descendants(
    root: u32,
    edges: &[(u32, u32)],
    max_depth: u8,
    max_nodes: usize,
) -> Vec<(u32, u32)> {
    let mut by_parent: HashMap<u32, Vec<u32>> = HashMap::new();
    for &(pid, ppid) in edges {
        if pid != 0 && pid != ppid {
            by_parent.entry(ppid).or_default().push(pid);
        }
    }
    let mut seen = HashSet::new();
    seen.insert(root);
    let mut queue = VecDeque::new();
    queue.push_back((root, 0u8));
    let mut out = Vec::new();
    while let Some((parent, depth)) = queue.pop_front() {
        if depth >= max_depth || seen.len() >= max_nodes {
            continue;
        }
        let Some(children) = by_parent.get(&parent) else {
            continue;
        };
        for &pid in children {
            if seen.len() >= max_nodes || !seen.insert(pid) {
                continue;
            }
            out.push((pid, parent));
            queue.push_back((pid, depth + 1));
        }
    }
    out
}

thread_local! {
    static SHARED_FOOTPRINT: Cell<Option<u64>> = const { Cell::new(None) };
}

#[must_use]
pub struct SharedFootprint(());

impl SharedFootprint {
    fn hold(bytes: Option<u64>) -> Self {
        SHARED_FOOTPRINT.with(|shared| shared.set(bytes));
        Self(())
    }
}

impl Drop for SharedFootprint {
    fn drop(&mut self) {
        SHARED_FOOTPRINT.with(|shared| shared.set(None));
    }
}

fn take_shared_footprint() -> Option<u64> {
    SHARED_FOOTPRINT.with(Cell::take)
}

pub fn is_renderer_command(line: &str) -> bool {
    line.contains(" --type=renderer") && !line.contains(" --extension-process")
}

pub fn is_gpu_command(argv: &[String]) -> bool {
    argv.iter().skip(1).any(|arg| arg == "--type=gpu-process")
}

pub fn argv_of(procargs: &[u8]) -> Option<Vec<String>> {
    let argc_bytes: [u8; 4] = procargs.get(..4)?.try_into().ok()?;
    let argc = usize::try_from(i32::from_ne_bytes(argc_bytes)).ok()?;
    if argc == 0 {
        return None;
    }
    let after_count = &procargs[4..];
    let exec_path_end = after_count.iter().position(|byte| *byte == 0)?;
    let padded = &after_count[exec_path_end..];
    let first_arg = padded.iter().position(|byte| *byte != 0)?;
    let mut rest = &padded[first_arg..];
    let mut argv = Vec::with_capacity(argc.min(256));
    for _ in 0..argc {
        let end = rest.iter().position(|byte| *byte == 0)?;
        argv.push(String::from_utf8_lossy(&rest[..end]).into_owned());
        rest = &rest[end + 1..];
    }
    Some(argv)
}

#[cfg(target_os = "macos")]
mod mac {
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::sync::{Mutex, OnceLock};

    use super::{argv_of, is_gpu_command, is_renderer_command};
    use crate::busy_tabs::CpuReading;

    #[derive(Clone, Copy)]
    struct Branch {
        parent: i32,
        started: Option<(u64, u64)>,
        depth: u8,
    }

    const PROC_PPID_ONLY: u32 = 6;
    const MAX_CHILDREN: usize = 1024;

    #[derive(Clone, Copy)]
    struct Known {
        started: u64,
        bsd_started: (u64, u64),
        renderer: bool,
    }

    #[derive(Clone, Copy)]
    struct BsdInfo {
        ppid: i32,
        started: (u64, u64),
    }

    fn known() -> &'static Mutex<HashMap<i32, Known>> {
        static KNOWN: OnceLock<Mutex<HashMap<i32, Known>>> = OnceLock::new();
        KNOWN.get_or_init(|| Mutex::new(HashMap::new()))
    }

    #[derive(Clone)]
    struct KnownGpu {
        started: (u64, u64),
        argv: Option<Vec<String>>,
    }

    fn known_gpu() -> &'static Mutex<HashMap<i32, KnownGpu>> {
        static KNOWN_GPU: OnceLock<Mutex<HashMap<i32, KnownGpu>>> = OnceLock::new();
        KNOWN_GPU.get_or_init(|| Mutex::new(HashMap::new()))
    }

    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }

    unsafe extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> i32;
    }

    fn ticks_to_nanos() -> f64 {
        static RATIO: OnceLock<f64> = OnceLock::new();
        *RATIO.get_or_init(|| {
            let mut info = Timebase { numer: 0, denom: 0 };
            let read = unsafe { mach_timebase_info(&mut info) };
            if read != 0 || info.denom == 0 {
                1.0
            } else {
                f64::from(info.numer) / f64::from(info.denom)
            }
        })
    }

    fn rusage(pid: i32) -> Option<libc::rusage_info_v2> {
        let mut usage: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        let read = unsafe {
            libc::proc_pid_rusage(
                pid,
                libc::RUSAGE_INFO_V2,
                (&raw mut usage).cast::<libc::rusage_info_t>(),
            )
        };
        (read == 0).then_some(usage)
    }

    fn bsd_info(pid: i32) -> Option<BsdInfo> {
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size)
        };
        (read == size).then_some(BsdInfo {
            ppid: info.pbi_ppid as i32,
            started: (info.pbi_start_tvsec, info.pbi_start_tvusec),
        })
    }

    fn command_args(pid: i32) -> Option<Vec<String>> {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size: libc::size_t = 0;
        let probe = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if probe != 0 || size == 0 {
            return None;
        }
        let mut args = vec![0u8; size];
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                args.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if read != 0 {
            return None;
        }
        args.truncate(size);
        argv_of(&args)
    }

    fn command_line(pid: i32) -> Option<String> {
        command_args(pid).map(|argv| argv.join(" "))
    }

    fn children(me: i32) -> Vec<i32> {
        let mut pids = vec![0i32; MAX_CHILDREN];
        let bytes = unsafe {
            libc::proc_listpids(
                PROC_PPID_ONLY,
                me as u32,
                pids.as_mut_ptr().cast(),
                (pids.len() * std::mem::size_of::<i32>()) as i32,
            )
        };
        if bytes <= 0 {
            return Vec::new();
        }
        let count = (bytes as usize / std::mem::size_of::<i32>()).min(pids.len());
        pids.truncate(count);
        pids.retain(|pid| *pid > 0);
        pids
    }

    pub fn gpu_processes() -> Vec<(i32, Vec<String>)> {
        let me = std::process::id() as i32;
        let pids = children(me);
        let Ok(mut known) = known_gpu().lock() else {
            return Vec::new();
        };
        let mut alive = HashMap::new();
        let mut found = Vec::new();
        for pid in pids {
            let Some(bsd) = bsd_info(pid).filter(|bsd| bsd.ppid == me) else {
                continue;
            };
            let argv = match known.get(&pid).filter(|k| k.started == bsd.started) {
                Some(seen) => seen.argv.clone(),
                None => match command_args(pid) {
                    Some(argv) => is_gpu_command(&argv).then_some(argv),
                    None => continue,
                },
            };
            if bsd_info(pid).map(|again| again.started) != Some(bsd.started) {
                continue;
            }
            if let Some(argv) = &argv {
                found.push((pid, argv.clone()));
            }
            alive.insert(
                pid,
                KnownGpu {
                    started: bsd.started,
                    argv,
                },
            );
        }
        *known = alive;
        found
    }

    pub fn sample() -> Option<Vec<CpuReading>> {
        let me = std::process::id() as i32;
        let pids = children(me);
        if pids.is_empty() {
            return Some(Vec::new());
        }
        let mut known = known().lock().ok()?;
        let mut alive = HashMap::new();
        let mut rows = Vec::new();
        for pid in pids {
            let Some(bsd) = bsd_info(pid) else {
                continue;
            };
            if bsd.ppid != me {
                continue;
            }
            if let Some(&cached) = known.get(&pid).filter(|k| k.bsd_started == bsd.started) {
                if !cached.renderer {
                    alive.insert(pid, cached);
                    continue;
                }
                let Some(usage) = rusage(pid) else {
                    continue;
                };
                if usage.ri_proc_start_abstime != cached.started {
                    continue;
                }
                alive.insert(pid, cached);
                let ticks = usage.ri_user_time.wrapping_add(usage.ri_system_time);
                rows.push(CpuReading {
                    pid,
                    started: cached.started as f64,
                    cpu_ms: ticks as f64 * ticks_to_nanos() / 1_000_000.0,
                });
                continue;
            }
            let renderer = command_line(pid).is_some_and(|line| is_renderer_command(&line));
            let Some(usage) = rusage(pid) else {
                continue;
            };
            let Some(after) = bsd_info(pid) else {
                continue;
            };
            if after.ppid != me || after.started != bsd.started {
                continue;
            }
            let started = usage.ri_proc_start_abstime;
            alive.insert(
                pid,
                Known {
                    started,
                    bsd_started: bsd.started,
                    renderer,
                },
            );
            if !renderer {
                continue;
            }
            let ticks = usage.ri_user_time.wrapping_add(usage.ri_system_time);
            rows.push(CpuReading {
                pid,
                started: started as f64,
                cpu_ms: ticks as f64 * ticks_to_nanos() / 1_000_000.0,
            });
        }
        *known = alive;
        Some(rows)
    }

    pub fn sample_with_footprint() -> (Option<Vec<CpuReading>>, Option<u64>) {
        let me = std::process::id() as i32;
        let pids = children(me);
        let Ok(mut known) = known().lock() else {
            return (None, process_tree_footprint_bytes());
        };
        let own = rusage(me).map(|usage| usage.ri_phys_footprint);
        let mut total = own.unwrap_or(0);
        let mut seen = HashSet::new();
        seen.insert(me);
        let mut queue = VecDeque::new();
        let mut alive = HashMap::new();
        let mut rows = Vec::new();
        for pid in pids {
            let counted = seen.len() < MAX_CHILDREN && seen.insert(pid);
            let Some(bsd) = bsd_info(pid).filter(|bsd| bsd.ppid == me) else {
                continue;
            };
            let cached = known
                .get(&pid)
                .copied()
                .filter(|k| k.bsd_started == bsd.started);
            let renderer = match cached {
                Some(cached) => cached.renderer,
                None => command_line(pid).is_some_and(|line| is_renderer_command(&line)),
            };
            let Some(usage) = rusage(pid) else {
                continue;
            };
            let Some(after) = bsd_info(pid) else {
                continue;
            };
            if after.ppid != me || after.started != bsd.started {
                continue;
            }
            if counted {
                total = total.saturating_add(usage.ri_phys_footprint);
                queue.push_back(Branch {
                    parent: pid,
                    started: Some(bsd.started),
                    depth: 1,
                });
            }
            let started = match cached {
                Some(cached)
                    if cached.renderer && usage.ri_proc_start_abstime != cached.started =>
                {
                    continue;
                }
                Some(cached) => cached.started,
                None => usage.ri_proc_start_abstime,
            };
            alive.insert(
                pid,
                Known {
                    started,
                    bsd_started: bsd.started,
                    renderer,
                },
            );
            if renderer {
                let ticks = usage.ri_user_time.wrapping_add(usage.ri_system_time);
                rows.push(CpuReading {
                    pid,
                    started: started as f64,
                    cpu_ms: ticks as f64 * ticks_to_nanos() / 1_000_000.0,
                });
            }
        }
        *known = alive;
        drop(known);
        let footprint = own.map(|_| {
            add_descendants(&mut total, &mut seen, queue);
            total
        });
        (Some(rows), footprint)
    }

    pub fn process_tree_footprint_bytes() -> Option<u64> {
        let me = std::process::id() as i32;
        let mut total = rusage(me)?.ri_phys_footprint;
        let mut seen = HashSet::new();
        seen.insert(me);
        let mut queue = VecDeque::new();
        queue.push_back(Branch {
            parent: me,
            started: None,
            depth: 0,
        });
        add_descendants(&mut total, &mut seen, queue);
        Some(total)
    }

    fn add_descendants(total: &mut u64, seen: &mut HashSet<i32>, mut queue: VecDeque<Branch>) {
        while let Some(Branch {
            parent,
            started: expected_started,
            depth,
        }) = queue.pop_front()
        {
            if depth >= 3 || seen.len() >= MAX_CHILDREN {
                continue;
            }
            if let Some(started) = expected_started
                && bsd_info(parent).map(|info| info.started) != Some(started)
            {
                continue;
            }
            for pid in children(parent) {
                if seen.len() >= MAX_CHILDREN || !seen.insert(pid) {
                    continue;
                }
                let Some(before) = bsd_info(pid).filter(|info| info.ppid == parent) else {
                    continue;
                };
                let Some(usage) = rusage(pid) else {
                    continue;
                };
                let Some(after) = bsd_info(pid) else {
                    continue;
                };
                if after.ppid != parent || after.started != before.started {
                    continue;
                }
                *total = total.saturating_add(usage.ri_phys_footprint);
                queue.push_back(Branch {
                    parent: pid,
                    started: Some(before.started),
                    depth: depth + 1,
                });
            }
        }
    }
}

pub fn gpu_processes() -> Vec<(i32, Vec<String>)> {
    #[cfg(target_os = "macos")]
    {
        mac::gpu_processes()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

pub fn sample() -> Option<Vec<CpuReading>> {
    #[cfg(target_os = "macos")]
    {
        mac::sample()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn sample_and_share_footprint() -> (Option<Vec<CpuReading>>, SharedFootprint) {
    #[cfg(target_os = "macos")]
    {
        let (readings, footprint) = mac::sample_with_footprint();
        (readings, SharedFootprint::hold(footprint))
    }
    #[cfg(not(target_os = "macos"))]
    {
        (None, SharedFootprint::hold(None))
    }
}

pub fn process_tree_footprint_bytes() -> Option<u64> {
    if let Some(bytes) = take_shared_footprint() {
        return Some(bytes);
    }
    #[cfg(target_os = "macos")]
    {
        mac::process_tree_footprint_bytes()
    }
    #[cfg(windows)]
    {
        windows::process_tree_footprint_bytes()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_page_renderers_are_watched() {
        assert!(is_renderer_command("Helper --type=renderer --lang=en"));
        assert!(!is_renderer_command(
            "Helper --type=renderer --extension-process"
        ));
        assert!(!is_renderer_command("Helper --type=gpu-process"));
    }

    fn argv(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    fn procargs(argc: i32, exec_path: &str, padding: usize, rest: &[&str]) -> Vec<u8> {
        let mut bytes = argc.to_ne_bytes().to_vec();
        bytes.extend_from_slice(exec_path.as_bytes());
        bytes.extend(std::iter::repeat_n(0u8, padding));
        for part in rest {
            bytes.extend_from_slice(part.as_bytes());
            bytes.push(0);
        }
        bytes
    }

    const HELPER: &str = "/Applications/Ardia.app/Contents/Frameworks/Ardia Helper (GPU).app/Contents/MacOS/Ardia Helper (GPU)";

    #[test]
    fn only_the_gpu_helper_reads_as_the_gpu_process() {
        assert!(is_gpu_command(&argv(&[
            HELPER,
            "--type=gpu-process",
            "--use-gl=disabled",
            "--gpu-recent-crash-count=1"
        ])));
        assert!(!is_gpu_command(&argv(&[HELPER, "--type=renderer"])));
        assert!(!is_gpu_command(&argv(&[HELPER, "--type=gpu-processing"])));
        assert!(!is_gpu_command(&argv(&["--type=gpu-process"])));
    }

    #[test]
    fn procargs_keep_paths_with_spaces_and_drop_the_environment() {
        let bytes = procargs(
            2,
            HELPER,
            3,
            &[
                HELPER,
                "--type=gpu-process",
                "ARDIA_SWITCHES=--use-gl=disabled",
                "HOME=/Users/me",
            ],
        );
        assert_eq!(argv_of(&bytes), Some(argv(&[HELPER, "--type=gpu-process"])));
    }

    #[test]
    fn a_truncated_or_malformed_procargs_reads_as_nothing() {
        let whole = procargs(2, HELPER, 1, &[HELPER, "--type=gpu-process"]);
        assert!(argv_of(&whole).is_some());
        for cut in 0..whole.len() {
            assert_eq!(argv_of(&whole[..cut]), None, "cut at {cut}");
        }
        assert_eq!(argv_of(&procargs(0, HELPER, 1, &[HELPER])), None);
        assert_eq!(argv_of(&procargs(-1, HELPER, 1, &[HELPER])), None);
        assert_eq!(argv_of(&procargs(3, HELPER, 1, &[HELPER, "--a"])), None);
        assert_eq!(argv_of(&[]), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sampling_this_process_works_without_children() {
        assert!(sample().is_some());
        assert!(gpu_processes().is_empty());
        assert!(process_tree_footprint_bytes().is_some_and(|bytes| bytes > 0));
    }

    #[test]
    fn a_shared_footprint_answers_one_read_on_its_thread_until_dropped() {
        let shared = SharedFootprint::hold(Some(42));
        let elsewhere = std::thread::spawn(take_shared_footprint)
            .join()
            .expect("other thread");
        assert_eq!(elsewhere, None);
        assert_eq!(process_tree_footprint_bytes(), Some(42));
        assert_ne!(process_tree_footprint_bytes(), Some(42));
        drop(shared);
        let unread = SharedFootprint::hold(Some(7));
        drop(unread);
        assert_eq!(take_shared_footprint(), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn one_shared_pass_reads_the_same_tree_as_the_separate_probes() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("spawn child");
        let separate_rows = sample().expect("separate sample");
        let separate_bytes = process_tree_footprint_bytes().expect("separate footprint");
        let (rows, shared) = sample_and_share_footprint();
        let shared_bytes = process_tree_footprint_bytes().expect("shared footprint");
        drop(shared);
        let again = sample().expect("sample after the shared pass");
        let _ = child.kill();
        let _ = child.wait();
        let pid = child.id() as i32;
        let rows = rows.expect("shared sample");
        assert!(rows.iter().all(|row| row.pid != pid));
        assert!(again.iter().all(|row| row.pid != pid));
        assert_eq!(rows.len(), separate_rows.len());
        assert!(shared_bytes > 0);
        let drift = shared_bytes.abs_diff(separate_bytes);
        assert!(
            drift < separate_bytes / 2,
            "shared {shared_bytes} vs separate {separate_bytes}"
        );
        assert_eq!(take_shared_footprint(), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sampling_caches_child_classification_across_ticks() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("spawn child");
        let first = sample().expect("first sample");
        let second = sample().expect("second sample");
        let _ = child.kill();
        let _ = child.wait();
        let pid = child.id() as i32;
        assert!(first.iter().all(|row| row.pid != pid));
        assert!(second.iter().all(|row| row.pid != pid));
    }

    #[test]
    fn collect_descendants_respects_depth_cap_and_cycles() {
        let edges = [
            (2, 1),
            (3, 1),
            (4, 2),
            (5, 4),
            (6, 5),
            (1, 3),
            (7, 7),
            (0, 1),
            (99, 88),
        ];
        assert_eq!(
            collect_descendants(1, &edges, 3, 1024),
            vec![(2, 1), (3, 1), (4, 2), (5, 4)]
        );
        assert_eq!(collect_descendants(1, &edges, 3, 3), vec![(2, 1), (3, 1)]);
    }

    #[test]
    fn bytes_from_memory_counters_falls_back_to_private_usage_on_older_windows() {
        assert_eq!(bytes_from_memory_counters(112, 112, 4096, 8192), 4096);
        assert_eq!(bytes_from_memory_counters(112, 112, 0, 8192), 0);
        assert_eq!(bytes_from_memory_counters(80, 112, 0, 8192), 8192);
    }

    #[cfg(windows)]
    #[test]
    fn windows_process_tree_footprint_includes_this_process() {
        assert!(process_tree_footprint_bytes().is_some_and(|bytes| bytes > 0));
    }
}
