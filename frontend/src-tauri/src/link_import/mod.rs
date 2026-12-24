//! Speech of a web link as a source (ADR 0028): each provider gives the text
//! when the site has one (subtitles, a transcript), and downloads the audio
//! for local transcription only when it has none.

mod direct;
mod mts_link;

use crate::audio::import::MAX_FILE_SIZE_BYTES;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Runtime};
use tokio::io::AsyncWriteExt;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";
const INVALID_LINK: &str = "Enter a valid HTTP or HTTPS video link";
const DOWNLOAD_FAILED: &str = "Could not download the video";
const TOO_LARGE: &str = "The media file exceeds 20 GB";

/// What a link gave.
pub(crate) enum Fetched {
    /// Ready text: subtitles or the site's own transcript; no provider gives it yet.
    #[allow(dead_code)]
    Text { title: String, text: String, recorded_at: Option<String> },
    /// Audio or video saved in the media stash, still to be transcribed locally.
    Media { title: String, path: PathBuf, recorded_at: Option<String> },
}

/// The text or the media behind `link`; media goes to a new folder of the media stash.
pub(crate) async fn fetch<R: Runtime>(app: &AppHandle<R>, link: &str) -> Result<Fetched, String> {
    let url = parse_link(link)?;
    let stash = crate::recaps::media_stash(app)?;
    let folder = stash.join(uuid::Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&folder).await.map_err(|error| error.to_string())?;
    let result = match mts_link::record(&url) {
        Some(record) => mts_link::fetch(&url, record, &folder).await,
        None => direct::fetch(&url, &folder).await,
    };
    if !matches!(result, Ok(Fetched::Media { .. })) {
        let _ = tokio::fs::remove_dir_all(&folder).await;
    }
    result
}

fn parse_link(link: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(link.trim()).map_err(|_| INVALID_LINK)?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() || !url.username().is_empty() || url.password().is_some() {
        return Err(INVALID_LINK.into());
    }
    Ok(url)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60 * 60))
        .build()
        .map_err(|_| DOWNLOAD_FAILED.into())
}

async fn send(client: &reqwest::Client, url: reqwest::Url) -> Result<reqwest::Response, String> {
    tokio::time::timeout(Duration::from_secs(60), client.get(url).send())
        .await
        .map_err(|_| DOWNLOAD_FAILED)?
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| DOWNLOAD_FAILED.into())
}

/// Stream the body to `path`; `total` counts bytes over every file of one link.
async fn save(mut response: reqwest::Response, path: &Path, total: &mut u64) -> Result<(), String> {
    if response.content_length().is_some_and(|size| *total + size > MAX_FILE_SIZE_BYTES) {
        return Err(TOO_LARGE.into());
    }
    let mut file = tokio::fs::File::create(path).await.map_err(|error| error.to_string())?;
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(60), response.chunk())
        .await
        .map_err(|_| DOWNLOAD_FAILED)?
        .map_err(|_| DOWNLOAD_FAILED)?
    {
        *total += chunk.len() as u64;
        if *total > MAX_FILE_SIZE_BYTES {
            return Err(TOO_LARGE.into());
        }
        file.write_all(&chunk).await.map_err(|error| error.to_string())?;
    }
    file.flush().await.map_err(|error| error.to_string())
}

fn ffmpeg() -> Result<std::process::Command, String> {
    let path = crate::audio::ffmpeg::find_ffmpeg_path().ok_or("FFmpeg not found")?;
    let mut command = std::process::Command::new(path);
    command.args(["-hide_banner", "-nostdin"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
}
