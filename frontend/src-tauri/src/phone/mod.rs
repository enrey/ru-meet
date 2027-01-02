mod disk;
pub(crate) mod route;
mod words;

use crate::audio::tts::summary_audio::{blocks_digest, join_blocks, ready_blocks_digest, voiced_blocks, SpeechOptions};
use crate::database::repositories::phone::{PhoneLibraryItem, PhoneRepository, PhoneVoiceover};
use crate::database::repositories::recap_folder::{RecapFolder, RecapFoldersRepository};
use crate::state::AppState;
use chrono::{DateTime, Utc};
use disk::{Disk, LOGIN_EXPIRED};
use ru_meet_storage::SqlitePool;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use ts_rs::TS;

const LIBRARY: &str = "library.json";
const LIBRARY_VERSION: u64 = 1;
const FIRST_CHECK: Duration = Duration::from_secs(20);
const CHECK_EVERY: Duration = Duration::from_secs(60);
const NOT_CONNECTED: &str = "Connect Yandex Disk in Settings first";

static VERIFIER: Mutex<Option<String>> = Mutex::new(None);
static PUBLISHED: tokio::sync::Mutex<Option<String>> = tokio::sync::Mutex::const_new(None);

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    token: String,
    disk_id: String,
    expires_at: DateTime<Utc>,
}

impl Account {
    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new("io.github.enrey.rumeet", "yandex-disk").map_err(credential_error)
    }

    async fn load() -> Result<Option<Self>, String> {
        tokio::task::spawn_blocking(|| match Self::entry()?.get_password() {
            Ok(saved) => Ok(serde_json::from_str(&saved).ok()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(credential_error(error)),
        })
        .await
        .map_err(|error| error.to_string())?
    }

    async fn store(account: Option<Self>) -> Result<(), String> {
        tokio::task::spawn_blocking(move || {
            let entry = Self::entry()?;
            match account {
                Some(account) => {
                    let saved = serde_json::to_string(&account).map_err(|error| error.to_string())?;
                    entry.set_password(&saved).map_err(credential_error)
                }
                None => match entry.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                    Err(error) => Err(credential_error(error)),
                },
            }
        })
        .await
        .map_err(|error| error.to_string())?
    }

    async fn ready() -> Result<Self, String> {
        let account = Self::load().await?.ok_or(NOT_CONNECTED)?;
        if account.expires_at <= Utc::now() {
            return Err(LOGIN_EXPIRED.into());
        }
        Ok(account)
    }

    fn disk<R: Runtime>(&self, app: &AppHandle<R>) -> Result<Disk, String> {
        Disk::new(self.token.clone(), &route::saved(app)?)
    }

    async fn watch<T>(&self, result: Result<T, String>) -> Result<T, String> {
        if result.as_ref().is_err_and(|error| error == LOGIN_EXPIRED) {
            let expired = Self { expires_at: Utc::now(), ..self.clone() };
            if let Err(error) = Self::store(Some(expired)).await {
                log::warn!("Could not mark the Yandex login as expired: {error}");
            }
        }
        result
    }
}

fn credential_error(error: keyring::Error) -> String {
    log::warn!("The system credential store failed: {error}");
    "Could not use the system credential store".into()
}

fn pool<R: Runtime>(app: &AppHandle<R>) -> Result<SqlitePool, String> {
    let state = app.try_state::<AppState>().ok_or("The database is unavailable")?;
    Ok(state.db_manager.pool().clone())
}

fn digest(text: &str) -> String {
    format!("{:x}", md5::compute(text.as_bytes()))
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "PhoneStatusDto.ts")]
pub struct PhoneStatusDto {
    connected: bool,
    expired: bool,
    expires_at: Option<DateTime<Utc>>,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "PhoneVoiceoverDto.ts")]
pub struct PhoneVoiceoverDto {
    recap_id: String,
    id: String,
    title: String,
    text: String,
    sent: bool,
    outdated: bool,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "PhoneSyncDto.ts")]
pub struct PhoneSyncDto {
    status: PhoneStatusDto,
    recaps: Vec<String>,
    voiceovers: Vec<PhoneVoiceoverDto>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendRequest {
    pub(crate) recap_id: String,
    pub(crate) voiceover_id: String,
    pub(crate) title: String,
    texts: Vec<String>,
    shown: Vec<String>,
    options: SpeechOptions,
}

#[tauri::command]
pub async fn phone_status() -> Result<PhoneStatusDto, String> {
    Ok(status(Account::load().await?.as_ref()))
}

fn status(account: Option<&Account>) -> PhoneStatusDto {
    PhoneStatusDto {
        connected: account.is_some(),
        expired: account.is_some_and(|account| account.expires_at <= Utc::now()),
        expires_at: account.map(|account| account.expires_at),
    }
}

#[tauri::command]
pub fn phone_login_start() -> Result<String, String> {
    use base64::Engine;
    use sha2::Digest;
    let verifier = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()));
    *VERIFIER.lock().map_err(|error| error.to_string())? = Some(verifier);
    Ok(disk::login_url(&challenge))
}

#[tauri::command]
pub async fn phone_login_finish<R: Runtime>(app: AppHandle<R>, code: String) -> Result<PhoneStatusDto, String> {
    let verifier = VERIFIER
        .lock()
        .map_err(|error| error.to_string())?
        .clone()
        .ok_or("Open the Yandex page first")?;
    let connection = route::saved(&app)?;
    let login = Disk::new(String::new(), &connection)?.log_in(code.trim(), &verifier).await?;
    let disk = Disk::new(login.access_token.clone(), &connection)?;
    let account = Account {
        disk_id: disk.id().await?,
        token: login.access_token,
        expires_at: Utc::now() + chrono::Duration::seconds(login.expires_in),
    };
    Account::store(Some(account)).await?;
    *VERIFIER.lock().map_err(|error| error.to_string())? = None;
    *PUBLISHED.lock().await = None;
    tauri::async_runtime::spawn(async move {
        if let Err(error) = refresh(&app).await {
            log::warn!("Could not refresh the phone library: {error}");
        }
    });
    phone_status().await
}

#[tauri::command]
pub async fn phone_disconnect() -> Result<(), String> {
    Account::store(None).await
}

#[tauri::command]
pub async fn phone_sync_get<R: Runtime>(app: AppHandle<R>) -> Result<PhoneSyncDto, String> {
    let pool = pool(&app)?;
    let account = Account::load().await?;
    let sent: HashMap<String, String> = match &account {
        Some(account) => local(&pool, &account.disk_id)
            .await?
            .0
            .into_iter()
            .map(|item| (item.sent.voiceover_id, item.sent.text_digest))
            .collect(),
        None => HashMap::new(),
    };
    let wanted = PhoneRepository::wanted_voiceovers(&pool).await.map_err(|error| error.to_string())?;
    let mut counts: HashMap<String, usize> = HashMap::new();
    for voiceover in &wanted {
        *counts.entry(voiceover.recap_id.clone()).or_default() += 1;
    }
    let voiceovers = wanted
        .into_iter()
        .map(|voiceover| PhoneVoiceoverDto {
            title: match voiceover.recap_title {
                Some(recap) if counts[&voiceover.recap_id] == 1 || recap == voiceover.title => recap,
                Some(recap) => format!("{recap} — {}", voiceover.title),
                None => voiceover.title,
            },
            sent: sent.contains_key(&voiceover.id),
            outdated: sent.get(&voiceover.id).is_some_and(|sent| *sent != digest(&voiceover.text)),
            recap_id: voiceover.recap_id,
            id: voiceover.id,
            text: voiceover.text,
        })
        .collect();
    Ok(PhoneSyncDto {
        status: status(account.as_ref()),
        recaps: PhoneRepository::wanted(&pool).await.map_err(|error| error.to_string())?,
        voiceovers,
    })
}

#[tauri::command]
pub async fn phone_recap_set<R: Runtime>(app: AppHandle<R>, recap_id: String, on: bool) -> Result<(), String> {
    PhoneRepository::want(&pool(&app)?, &recap_id, on).await.map_err(|error| error.to_string())?;
    if !on {
        tauri::async_runtime::spawn(async move {
            if let Err(error) = refresh(&app).await {
                log::warn!("Could not remove a recap from the phone yet: {error}");
            }
        });
    }
    Ok(())
}

#[tauri::command]
pub async fn phone_audio_changed<R: Runtime>(
    app: AppHandle<R>,
    voiceover_id: String,
    texts: Vec<String>,
    options: SpeechOptions,
) -> Result<bool, String> {
    let account = Account::ready().await?;
    let sent = PhoneRepository::get(&pool(&app)?, &account.disk_id, &voiceover_id).await.map_err(|error| error.to_string())?;
    let Some(sent) = sent else {
        return Ok(false);
    };
    let texts = texts.into_iter().filter(|text| !text.trim().is_empty()).collect();
    Ok(ready_blocks_digest(app, texts, options).await?.is_some_and(|ready| ready != sent.audio_digest))
}

#[tauri::command]
pub async fn phone_voiceover_send<R: Runtime>(app: AppHandle<R>, request: SendRequest) -> Result<(), String> {
    Account::ready().await?;
    queue_send(app, request)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct VoiceoverSent {
    voiceover_id: String,
    title: String,
    error: Option<String>,
}

pub(crate) fn queue_send<R: Runtime>(app: AppHandle<R>, request: SendRequest) -> Result<(), String> {
    if request.texts.len() != request.shown.len() || request.texts.iter().all(|text| text.trim().is_empty()) {
        return Err("There is nothing to read in this recap".into());
    }
    let action = crate::tasks::Action::PhoneSend(request.clone());
    if crate::tasks::is_active(&action) {
        return Err("The voiceover is already being sent".into());
    }
    let task = crate::tasks::Task::register(action);
    tauri::async_runtime::spawn(async move {
        task.run(async move {
            let (voiceover_id, title) = (request.voiceover_id.clone(), request.title.clone());
            let result = send(&app, request).await;
            if let Err(error) = &result {
                crate::tasks::fail_current(error);
            }
            let _ = app.emit("phone-voiceover-sent", VoiceoverSent { voiceover_id, title, error: result.err() });
        })
        .await;
    });
    Ok(())
}

async fn send<R: Runtime>(app: &AppHandle<R>, request: SendRequest) -> Result<(), String> {
    let account = Account::ready().await?;
    let pool = pool(app)?;
    let Some(text) = PhoneRepository::voiceover_text(&pool, &request.voiceover_id).await.map_err(|error| error.to_string())?
    else {
        return Ok(());
    };
    if !wanted(&pool, &request.recap_id).await? {
        return Ok(());
    }
    let (texts, shown): (Vec<String>, Vec<String>) =
        request.texts.into_iter().zip(request.shown).filter(|(text, _)| !text.trim().is_empty()).unzip();
    let blocks = voiced_blocks(app, texts, request.options, crate::tasks::current()).await?;
    let audio_digest = blocks_digest(blocks.iter().map(|block| block.path.as_path()));
    let (audio, described, duration) = tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, Vec<u8>, f32), String> {
        let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
        let path = folder.path().join("audio.m4a");
        let codec = ["-c:a", "aac", "-b:a", "64k", "-movflags", "+faststart"];
        let starts = join_blocks(&blocks, &path, &codec).map_err(|error| error.to_string())?;
        let audio = std::fs::read(&path).map_err(|error| error.to_string())?;
        let described: Vec<Value> = blocks
            .iter()
            .zip(&starts)
            .zip(&shown)
            .map(|((block, start), shown)| {
                let text = readable(shown);
                json!({
                    "start": start,
                    "end": start + block.duration,
                    "words": words::timed(&text, &block.words, *start),
                    "text": text,
                })
            })
            .collect();
        let duration = blocks.last().zip(starts.last()).map_or(0.0, |(block, start)| start + block.duration);
        let described = serde_json::to_vec(&json!({ "version": LIBRARY_VERSION, "blocks": described }))
            .map_err(|error| error.to_string())?;
        Ok((audio, described, duration))
    })
    .await
    .map_err(|error| error.to_string())??;

    let mut content = md5::Context::new();
    content.consume(request.voiceover_id.as_bytes());
    content.consume(&audio);
    content.consume(&described);
    let version = format!("{:x}", content.compute())[..8].to_owned();
    let name = file_name(&request.title);
    let sent = PhoneVoiceover {
        text_digest: digest(&text),
        audio: format!("audio/{name} {version}.m4a"),
        words: format!("text/{}-{version}.json", request.voiceover_id),
        duration: f64::from(duration),
        bytes: audio.len() as i64,
        audio_digest,
        sent_at: Utc::now(),
        disk_id: account.disk_id.clone(),
        voiceover_id: request.voiceover_id,
    };
    let mut published = PUBLISHED.lock().await;
    if !wanted(&pool, &request.recap_id).await? {
        return Ok(());
    }
    let result = upload(&pool, &account.disk(app)?, sent, audio, described).await;
    *published = Some(account.watch(result).await?);
    Ok(())
}

async fn wanted(pool: &SqlitePool, recap_id: &str) -> Result<bool, String> {
    let recaps = PhoneRepository::wanted(pool).await.map_err(|error| error.to_string())?;
    Ok(recaps.iter().any(|wanted| wanted == recap_id))
}

async fn upload(pool: &SqlitePool, disk: &Disk, sent: PhoneVoiceover, audio: Vec<u8>, words: Vec<u8>) -> Result<String, String> {
    let before = PhoneRepository::get(pool, &sent.disk_id, &sent.voiceover_id).await.map_err(|error| error.to_string())?;
    disk.make_folder("audio").await?;
    disk.make_folder("text").await?;
    disk.put(&sent.audio, audio).await?;
    disk.put(&sent.words, words).await?;
    PhoneRepository::save(pool, &sent).await.map_err(|error| error.to_string())?;
    let published = match publish(pool, disk, &sent.disk_id).await {
        Ok(published) => published,
        Err(error) => {
            match &before {
                Some(before) => PhoneRepository::save(pool, before).await,
                None => PhoneRepository::forget(pool, &sent.disk_id, &sent.voiceover_id).await,
            }
            .map_err(|error| error.to_string())?;
            return Err(error);
        }
    };
    if let Some(before) = before {
        for (old, new) in [(&before.audio, &sent.audio), (&before.words, &sent.words)] {
            if old != new {
                disk.delete(old).await?;
            }
        }
    }
    Ok(published)
}

fn readable(shown: &str) -> String {
    let untagged = shown.lines().map(crate::audio::tts::expression::strip).collect::<Vec<_>>().join("\n");
    crate::audio::tts::stress::strip_stress_marks(&crate::recap_markup::strip_markup(&untagged)).trim().to_owned()
}

fn file_name(title: &str) -> String {
    let allowed: String = title
        .chars()
        .map(|letter| if letter.is_control() || r#"\/:*?"<>|"#.contains(letter) { ' ' } else { letter })
        .collect();
    let words = allowed.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(80).collect();
    match short.trim_matches(['.', ' ']) {
        "" => "Ru-Meet".into(),
        name => name.to_owned(),
    }
}

async fn refresh<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let account = match Account::load().await? {
        Some(account) if account.expires_at > Utc::now() => account,
        _ => return Ok(()),
    };
    let pool = pool(app)?;
    let mut published = PUBLISHED.lock().await;
    let (items, folders) = local(&pool, &account.disk_id).await?;
    if items.is_empty() || published.as_ref() == Some(&library_digest(&items, &folders)) {
        return Ok(());
    }
    let result = publish(&pool, &account.disk(app)?, &account.disk_id).await;
    *published = Some(account.watch(result).await?);
    Ok(())
}

pub(crate) fn initialize<R: Runtime>(app: AppHandle<R>) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            if let Err(error) = refresh(&app).await {
                log::warn!("Could not refresh the phone library: {error}");
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

async fn local(pool: &SqlitePool, disk_id: &str) -> Result<(Vec<PhoneLibraryItem>, Vec<RecapFolder>), String> {
    let items = PhoneRepository::library(pool, disk_id).await.map_err(|error| error.to_string())?;
    let folders = RecapFoldersRepository::list(pool).await.map_err(|error| error.to_string())?;
    Ok((items, folders))
}

fn described(items: &[PhoneLibraryItem], folders: &[RecapFolder]) -> (Vec<Value>, Vec<Value>) {
    let items: Vec<Value> = items
        .iter()
        .filter(|item| item.wanted)
        .map(|item| {
            json!({
                "id": item.sent.voiceover_id,
                "title": item.title,
                "recap": item.recap_title,
                "folderId": item.folder_id,
                "duration": item.sent.duration,
                "bytes": item.sent.bytes,
                "audio": item.sent.audio,
                "text": item.sent.words,
                "sentAt": item.sent.sent_at,
            })
        })
        .collect();
    let folders = folders
        .iter()
        .filter(|folder| items.iter().any(|item| item["folderId"] == folder.id.as_str()))
        .map(|folder| json!({ "id": folder.id, "name": folder.name }))
        .collect();
    (items, folders)
}

fn library_digest(items: &[PhoneLibraryItem], folders: &[RecapFolder]) -> String {
    let (items, folders) = described(items, folders);
    digest(&json!([items, folders]).to_string())
}

fn merged(remote: Option<Value>, known: &[PhoneLibraryItem], items: Vec<Value>, folders: Vec<Value>) -> Result<Value, String> {
    let (mut items, mut folders) = (items, folders);
    if let Some(remote) = remote {
        if remote["version"].as_u64().is_some_and(|version| version > LIBRARY_VERSION) {
            return Err("The list on Yandex Disk was written by a newer Ru-Meet, update this one".into());
        }
        let list = |name: &str| remote[name].as_array().cloned().unwrap_or_default();
        let others: Vec<Value> = list("items")
            .into_iter()
            .filter(|item| item["id"].is_string() && !known.iter().any(|known| item["id"] == known.sent.voiceover_id.as_str()))
            .collect();
        for folder in list("folders") {
            let used = others.iter().any(|item| item["folderId"] == folder["id"]);
            if used && !folders.iter().any(|own| own["id"] == folder["id"]) {
                folders.push(folder);
            }
        }
        items.extend(others);
    }
    Ok(json!({ "version": LIBRARY_VERSION, "updatedAt": Utc::now(), "folders": folders, "items": items }))
}

async fn publish(pool: &SqlitePool, disk: &Disk, disk_id: &str) -> Result<String, String> {
    let (known, all_folders) = local(pool, disk_id).await?;
    let remote = match disk.get(LIBRARY).await? {
        Some(raw) => match serde_json::from_slice(&raw) {
            Ok(remote) => Some(remote),
            Err(error) => {
                log::warn!("The list on Yandex Disk is unreadable and is written anew: {error}");
                None
            }
        },
        None => None,
    };
    let (items, folders) = described(&known, &all_folders);
    let library = merged(remote, &known, items, folders)?;
    disk.put(LIBRARY, serde_json::to_vec(&library).map_err(|error| error.to_string())?).await?;
    for gone in known.iter().filter(|item| !item.wanted) {
        disk.delete(&gone.sent.audio).await?;
        disk.delete(&gone.sent.words).await?;
        PhoneRepository::forget(pool, disk_id, &gone.sent.voiceover_id).await.map_err(|error| error.to_string())?;
    }
    Ok(library_digest(&known, &all_folders))
}

#[cfg(test)]
mod tests;
