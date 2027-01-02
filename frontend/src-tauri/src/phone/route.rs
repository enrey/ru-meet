use reqwest::{Client, ClientBuilder, Proxy, Url};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;
use ts_rs::TS;

const FILE: &str = "phone.json";
const KEY: &str = "connection";
const PROBE: &str = "https://cloud-api.yandex.net/v1/disk/";
const PROBES: u32 = 5;
const PROBE_WITHIN: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "PhoneConnectionDto.ts")]
pub struct PhoneConnectionDto {
    pub(super) use_proxy: bool,
    pub(super) proxy: String,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "PhoneRouteDto.ts")]
pub struct PhoneRouteDto {
    pub(super) milliseconds: Option<u32>,
    pub(super) answered: u32,
    pub(super) asked: u32,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "PhoneRoutesDto.ts")]
pub struct PhoneRoutesDto {
    direct: PhoneRouteDto,
    proxy: Option<PhoneRouteDto>,
}

pub(super) fn saved<R: Runtime>(app: &AppHandle<R>) -> Result<PhoneConnectionDto, String> {
    let store = app.store(crate::paths::store_path(FILE)).map_err(|error| error.to_string())?;
    let connection = store.get(KEY).and_then(|value| serde_json::from_value(value).ok());
    Ok(connection.unwrap_or_else(|| PhoneConnectionDto { use_proxy: false, proxy: system_proxy().unwrap_or_default() }))
}

fn address(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let full = if typed.contains("://") { typed.to_owned() } else { format!("http://{typed}") };
    let fits = Url::parse(&full).is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host());
    if typed.is_empty() || !fits {
        return Err("Enter the proxy address as 127.0.0.1:8080".into());
    }
    Ok(full)
}

pub(super) fn client(builder: ClientBuilder, connection: &PhoneConnectionDto) -> Result<Client, String> {
    let builder = builder.no_proxy();
    let builder = if connection.use_proxy {
        builder.proxy(Proxy::all(address(&connection.proxy)?).map_err(|error| error.to_string())?)
    } else {
        builder
    };
    builder.build().map_err(|error| error.to_string())
}

fn system_proxy() -> Option<String> {
    ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "HTTP_PROXY", "http_proxy"]
        .iter()
        .find_map(|name| std::env::var(name).ok())
        .or_else(windows_proxy)
        .filter(|found| address(found).is_ok())
}

#[cfg(windows)]
fn windows_proxy() -> Option<String> {
    let settings = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    for_https(&settings.get_value::<String, _>("ProxyServer").ok()?)
}

#[cfg(not(windows))]
fn windows_proxy() -> Option<String> {
    None
}

#[cfg(any(windows, test))]
pub(super) fn for_https(server: &str) -> Option<String> {
    if !server.contains('=') {
        return Some(server.to_owned());
    }
    let named = |name: &str| server.split(';').find_map(|part| part.trim().strip_prefix(name).map(str::to_owned));
    named("https=").or_else(|| named("http="))
}

pub(super) async fn probe(client: &Client, url: &str) -> PhoneRouteDto {
    let mut times = Vec::new();
    for _ in 0..PROBES {
        let started = Instant::now();
        if client.get(url).send().await.is_ok() {
            times.push(started.elapsed().as_millis() as u32);
        }
    }
    times.sort_unstable();
    PhoneRouteDto { milliseconds: times.get(times.len() / 2).copied(), answered: times.len() as u32, asked: PROBES }
}

#[tauri::command]
pub fn phone_connection_get<R: Runtime>(app: AppHandle<R>) -> Result<PhoneConnectionDto, String> {
    saved(&app)
}

#[tauri::command]
pub fn phone_connection_set<R: Runtime>(app: AppHandle<R>, connection: PhoneConnectionDto) -> Result<(), String> {
    let proxy = connection.proxy.trim().to_owned();
    if connection.use_proxy || !proxy.is_empty() {
        address(&proxy)?;
    }
    let connection = PhoneConnectionDto { proxy, ..connection };
    let store = app.store(crate::paths::store_path(FILE)).map_err(|error| error.to_string())?;
    store.set(KEY, serde_json::to_value(connection).map_err(|error| error.to_string())?);
    store.save().map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn phone_connection_test<R: Runtime>(app: AppHandle<R>) -> Result<PhoneRoutesDto, String> {
    let proxy = saved(&app)?.proxy;
    let route = |use_proxy| {
        let builder = Client::builder().timeout(PROBE_WITHIN).pool_max_idle_per_host(0);
        client(builder, &PhoneConnectionDto { use_proxy, proxy: proxy.clone() })
    };
    let direct = route(false)?;
    if proxy.is_empty() {
        return Ok(PhoneRoutesDto { direct: probe(&direct, PROBE).await, proxy: None });
    }
    let proxied = route(true)?;
    let (direct, proxied) = tokio::join!(probe(&direct, PROBE), probe(&proxied, PROBE));
    Ok(PhoneRoutesDto { direct, proxy: Some(proxied) })
}
