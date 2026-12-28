use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SystemLoadDto {
    pub cpu_name: String,
    pub cpu_usage: f32,
    #[ts(type = "number")]
    pub memory_used: u64,
    #[ts(type = "number")]
    pub memory_total: u64,
    pub gpu: Option<GpuLoadDto>,
    pub app: Option<AppLoadDto>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GpuLoadDto {
    pub name: String,
    pub usage: f32,
    #[ts(type = "number")]
    pub memory_used: u64,
    #[ts(type = "number")]
    pub memory_total: u64,
    pub temperature: Option<u32>,
    pub power_watts: Option<f32>,
    pub power_limit_watts: Option<f32>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AppLoadDto {
    pub cpu_usage: f32,
    #[ts(type = "number")]
    pub memory_used: u64,
}

struct ProcessNode {
    parent: Option<u32>,
    started: u64,
}

fn process_tree(processes: &HashMap<u32, ProcessNode>, root: u32) -> HashSet<u32> {
    let mut tree = HashSet::from([root]);
    let mut queue = vec![root];
    while let Some(parent) = queue.pop() {
        let Some(parent_started) = processes.get(&parent).map(|node| node.started) else {
            continue;
        };
        for (pid, node) in processes {
            if node.parent == Some(parent) && node.started >= parent_started && tree.insert(*pid) {
                queue.push(*pid);
            }
        }
    }
    tree
}

fn app_load(system: &mut System) -> AppLoadDto {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::new().with_cpu().with_memory(),
    );
    let nodes = system
        .processes()
        .iter()
        .map(|(pid, process)| {
            let node = ProcessNode {
                parent: process.parent().map(Pid::as_u32),
                started: process.start_time(),
            };
            (pid.as_u32(), node)
        })
        .collect();
    let cores = system.cpus().len().max(1) as f32;
    let mut load = AppLoadDto {
        cpu_usage: 0.0,
        memory_used: 0,
    };
    for pid in process_tree(&nodes, std::process::id()) {
        if let Some(process) = system.process(Pid::from_u32(pid)) {
            load.cpu_usage += process.cpu_usage() / cores;
            load.memory_used += process.memory();
        }
    }
    load
}

#[cfg(any(windows, target_os = "linux"))]
fn gpu_load() -> Option<GpuLoadDto> {
    use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
    use nvml_wrapper::Nvml;

    static NVML: OnceLock<Option<Nvml>> = OnceLock::new();
    let nvml = NVML
        .get_or_init(|| {
            Nvml::init()
                .map_err(|error| log::info!("GPU load is unavailable: {error}"))
                .ok()
        })
        .as_ref()?;
    let (device, memory) = (0..nvml.device_count().ok()?)
        .filter_map(|index| {
            let device = nvml.device_by_index(index).ok()?;
            let memory = device.memory_info().ok()?;
            Some((device, memory))
        })
        .max_by_key(|(_, memory)| memory.total)?;
    Some(GpuLoadDto {
        name: device.name().ok()?,
        usage: device.utilization_rates().ok()?.gpu as f32,
        memory_used: memory.used,
        memory_total: memory.total,
        temperature: device.temperature(TemperatureSensor::Gpu).ok(),
        power_watts: device
            .power_usage()
            .ok()
            .map(|milliwatts| milliwatts as f32 / 1000.0),
        power_limit_watts: device
            .enforced_power_limit()
            .ok()
            .map(|milliwatts| milliwatts as f32 / 1000.0),
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
fn gpu_load() -> Option<GpuLoadDto> {
    None
}

fn read(with_app: bool) -> SystemLoadDto {
    static SYSTEM: OnceLock<Mutex<System>> = OnceLock::new();
    let mut system = SYSTEM
        .get_or_init(|| Mutex::new(System::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    system.refresh_cpu_usage();
    system.refresh_memory();
    let app = with_app.then(|| app_load(&mut system));
    SystemLoadDto {
        cpu_name: system
            .cpus()
            .first()
            .map(|cpu| cpu.brand().trim().to_owned())
            .unwrap_or_default(),
        cpu_usage: system.global_cpu_usage(),
        memory_used: system.used_memory(),
        memory_total: system.total_memory(),
        gpu: gpu_load(),
        app,
    }
}

#[tauri::command]
pub async fn get_system_load(with_app: bool) -> Result<SystemLoadDto, String> {
    tokio::task::spawn_blocking(move || read(with_app))
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(parent: u32, started: u64) -> ProcessNode {
        ProcessNode {
            parent: Some(parent),
            started,
        }
    }

    #[test]
    fn the_tree_has_descendants_but_not_children_of_a_reused_pid() {
        let processes = HashMap::from([
            (10, node(1, 100)),
            (11, node(10, 110)),
            (12, node(11, 120)),
            (13, node(10, 50)),
            (20, node(1, 100)),
        ]);
        assert_eq!(process_tree(&processes, 10), HashSet::from([10, 11, 12]));
    }

    #[test]
    fn a_reading_has_memory_and_this_process() {
        let load = read(true);
        assert!(load.memory_total > 0 && load.memory_used <= load.memory_total);
        assert!(load.app.is_some_and(|app| app.memory_used > 0));
        assert!(read(false).app.is_none());
    }

    #[test]
    #[ignore = "prints the load of this computer"]
    fn prints_the_load() {
        for _ in 0..3 {
            let started = std::time::Instant::now();
            println!("{:?} in {:?}", read(true), started.elapsed());
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
}
