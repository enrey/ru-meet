//! Enumerates active WASAPI audio sessions. Capture sessions say which
//! processes are recording from a microphone (the call signal, ADR 0004);
//! render sessions feed the in-person mode, where playback alone never starts
//! a recording without confirmed VAD speech.
use super::call_apps::{AudioClient, Identifier};
use std::collections::{HashMap, HashSet};
use windows::core::{Interface, PWSTR};
use windows::Win32::{
    Devices::Properties::DEVPKEY_Device_FriendlyName,
    Foundation::{CloseHandle, HANDLE},
    Media::Audio::{
        eCapture, eRender, AudioSessionStateActive, EDataFlow, IAudioSessionControl2,
        IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
        DEVICE_STATE_ACTIVE,
    },
    System::{
        Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
            STGM_READ,
        },
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
    UI::Shell::PropertiesSystem::PROPERTYKEY,
};

/// How far up the process tree a capture session is attributed: far enough
/// for `msedgewebview2.exe` → `msedgewebview2.exe` → `ms-teams.exe`.
const ANCESTOR_DEPTH: usize = 4;

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
struct ComApartment;
impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

struct ProcessEntry {
    parent: u32,
    /// Lower-cased executable file name from the snapshot.
    name: String,
}

fn process_table() -> windows::core::Result<HashMap<u32, ProcessEntry>> {
    unsafe {
        let snapshot = OwnedHandle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut table = HashMap::new();
        Process32FirstW(snapshot.0, &mut entry)?;
        loop {
            let length = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            table.insert(
                entry.th32ProcessID,
                ProcessEntry {
                    parent: entry.th32ParentProcessID,
                    name: String::from_utf16_lossy(&entry.szExeFile[..length]).to_lowercase(),
                },
            );
            if Process32NextW(snapshot.0, &mut entry).is_err() {
                break;
            }
        }
        Ok(table)
    }
}

/// Ru-Meet and every process it started.
fn own_processes(table: &HashMap<u32, ProcessEntry>) -> HashSet<u32> {
    let mut own = HashSet::from([std::process::id()]);
    loop {
        let before = own.len();
        for (&pid, entry) in table {
            if own.contains(&entry.parent) {
                own.insert(pid);
            }
        }
        if own.len() == before {
            break;
        }
    }
    own
}

fn own_executable_name() -> Option<String> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()))
}

fn executable_name(pid: u32) -> windows::core::Result<String> {
    unsafe {
        let process = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?);
        let mut buffer = vec![0u16; 32768];
        let mut length = buffer.len() as u32;
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )?;
        let path = String::from_utf16_lossy(&buffer[..length as usize]);
        Ok(path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&path)
            .to_lowercase())
    }
}

/// CPAL and other COM users can initialize Tokio's reusable blocking threads
/// with a different apartment type. Use a fresh MTA thread so detection keeps
/// working after device enumeration and recording start.
fn on_mta_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    std::thread::Builder::new()
        .name("meeting-stream-detection".into())
        .spawn(move || unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|e| e.to_string())?;
            let _apartment = ComApartment;
            work()
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "Audio stream detection thread panicked".to_string())?
}

/// An active audio session: its process and the endpoint it runs on.
struct Session {
    pid: u32,
    /// Endpoint friendly name, as cpal reports it ("Микрофон (2- fifine Microphone)").
    endpoint: Option<String>,
}

fn endpoint_name(device: &IMMDevice) -> Option<String> {
    let key = PROPERTYKEY {
        fmtid: DEVPKEY_Device_FriendlyName.fmtid,
        pid: DEVPKEY_Device_FriendlyName.pid,
    };
    let name = unsafe {
        device
            .OpenPropertyStore(STGM_READ)
            .and_then(|store| store.GetValue(&key))
            .ok()?
            .to_string()
    };
    (!name.is_empty()).then_some(name)
}

/// Active sessions on every active endpoint of `flow`. Must run on an MTA thread.
fn active_sessions(flow: EDataFlow) -> Result<Vec<Session>, String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let devices = enumerator
            .EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)
            .map_err(|e| e.to_string())?;
        let mut found = Vec::new();
        for index in 0..devices.GetCount().map_err(|e| e.to_string())? {
            let device = devices.Item(index).map_err(|e| e.to_string())?;
            let manager: IAudioSessionManager2 = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| e.to_string())?;
            let sessions = manager.GetSessionEnumerator().map_err(|e| e.to_string())?;
            let mut endpoint = None;
            for index in 0..sessions.GetCount().map_err(|e| e.to_string())? {
                let control = sessions.GetSession(index).map_err(|e| e.to_string())?;
                if control.GetState().map_err(|e| e.to_string())? != AudioSessionStateActive {
                    continue;
                }
                let control: IAudioSessionControl2 = control.cast().map_err(|e| e.to_string())?;
                let pid = control.GetProcessId().map_err(|e| e.to_string())?;
                if pid == 0 {
                    continue;
                }
                let endpoint = endpoint.get_or_insert_with(|| endpoint_name(&device)).clone();
                if !found
                    .iter()
                    .any(|session: &Session| session.pid == pid && session.endpoint == endpoint)
                {
                    found.push(Session { pid, endpoint });
                }
            }
        }
        Ok(found)
    }
}

/// Processes other than Ru-Meet with an active session of `flow`, one entry
/// per process and endpoint. Must run on an MTA thread.
fn clients(flow: EDataFlow) -> Result<Vec<AudioClient>, String> {
    let sessions = active_sessions(flow)?;
    let table = process_table().map_err(|e| e.to_string())?;
    let own = own_processes(&table);
    let own_name = own_executable_name();
    let mut clients = Vec::new();
    for Session { pid, endpoint } in sessions {
        if own.contains(&pid) {
            continue;
        }
        let Some(entry) = table.get(&pid) else {
            continue;
        };
        if own_name.as_deref() == Some(entry.name.as_str()) {
            continue;
        }
        let mut identifiers = vec![Identifier::Executable(entry.name.clone())];
        let mut parent = entry.parent;
        let mut seen = HashSet::from([pid]);
        while identifiers.len() <= ANCESTOR_DEPTH && seen.insert(parent) {
            let Some(ancestor) = table.get(&parent) else {
                break;
            };
            identifiers.push(Identifier::Executable(ancestor.name.clone()));
            parent = ancestor.parent;
        }
        clients.push(AudioClient {
            display: entry.name.clone(),
            identifiers,
            endpoint,
        });
    }
    Ok(clients)
}

/// Processes other than Ru-Meet capturing from any active input device.
pub fn mic_clients() -> Result<Vec<AudioClient>, String> {
    on_mta_thread(|| clients(eCapture))
}

/// Processes other than Ru-Meet playing to any active output device.
pub fn output_clients() -> Result<Vec<AudioClient>, String> {
    on_mta_thread(|| clients(eRender))
}

/// Whether an app other than Ru-Meet and the exclusions is playing audio.
pub fn has_active_playback(excluded_apps: &[String]) -> Result<bool, String> {
    let excluded_apps = excluded_apps.to_vec();
    on_mta_thread(move || {
        let sessions = active_sessions(eRender)?;
        let table = process_table().map_err(|e| e.to_string())?;
        let own = own_processes(&table);
        let own_name = own_executable_name();
        let mut checked = HashSet::new();
        for Session { pid, .. } in sessions {
            if !checked.insert(pid) {
                continue;
            }
            if own.contains(&pid) {
                continue;
            }
            let Ok(name) = executable_name(pid) else {
                continue;
            };
            if own_name.as_deref() != Some(name.as_str())
                && !excluded_apps
                    .iter()
                    .any(|excluded| excluded.eq_ignore_ascii_case(&name))
            {
                return Ok(true);
            }
        }
        Ok(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_can_enumerate_live_playback_sessions() {
        has_active_playback(&[]).expect("Windows playback session enumeration must work");
    }
    #[test]
    fn windows_can_enumerate_live_capture_sessions() {
        let clients = mic_clients().expect("Windows capture session enumeration must work");
        let own = own_executable_name();
        assert!(clients.iter().all(|client| Some(&client.display) != own.as_ref()));
    }
    #[test]
    fn session_endpoints_carry_the_names_cpal_opens_them_by() {
        use cpal::traits::{DeviceTrait, HostTrait};
        let host = cpal::host_from_id(cpal::HostId::Wasapi).unwrap();
        let names = |devices: Box<dyn Iterator<Item = cpal::Device>>| -> Vec<String> {
            devices.filter_map(|device| device.name().ok()).collect()
        };
        let inputs = names(Box::new(host.input_devices().unwrap()));
        let outputs = names(Box::new(host.output_devices().unwrap()));
        for (clients, known) in [(mic_clients().unwrap(), &inputs), (output_clients().unwrap(), &outputs)] {
            for client in clients {
                let endpoint = client.endpoint.expect("every active session has an endpoint name");
                assert!(known.contains(&endpoint), "{endpoint} is not among {known:?}");
            }
        }
    }
}
