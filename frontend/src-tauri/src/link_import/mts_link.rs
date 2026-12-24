//! An MTS Link (formerly Webinar.ru) recording. Its transcript is open only to
//! signed-in employees, so the audio of every participant is downloaded and
//! mixed into one track at the offsets of the recording.

use super::{client, ffmpeg, save, send, Fetched, DOWNLOAD_FAILED, INVALID_LINK};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// An MTS Link recording: its event session and, for a webinar, its record file.
#[derive(Debug, PartialEq)]
pub(super) struct MtsRecord {
    event_session: String,
    record_file: Option<String>,
}

/// The recording a link of MTS Link (formerly Webinar.ru) points at, e.g.
/// `https://my.mts-link.ru/j/520605/26983653802/record-new/26518139342`.
pub(super) fn record(url: &reqwest::Url) -> Option<MtsRecord> {
    let host = url.host_str()?.to_ascii_lowercase();
    let known = ["mts-link.ru", "webinar.ru"]
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")));
    if !known {
        return None;
    }
    let segments: Vec<&str> = url.path_segments()?.filter(|segment| !segment.is_empty()).collect();
    let numeric = |value: &&&str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
    let start = segments.iter().position(|segment| matches!(*segment, "record-new" | "record"))?;
    let event_session = segments.get(start + 1).filter(numeric)?.to_string();
    let record_file = match segments.get(start + 2) {
        Some(&"record-file") => Some(segments.get(start + 3).filter(numeric)?.to_string()),
        _ => None,
    };
    Some(MtsRecord { event_session, record_file })
}

/// A piece of the recording: one participant's camera, microphone or screen
/// from `start` seconds on.
#[derive(Debug, PartialEq)]
struct MtsChunk {
    url: String,
    start: f64,
}

pub(super) async fn fetch(link: &reqwest::Url, record: MtsRecord, folder: &Path) -> Result<Fetched, String> {
    let client = client()?;
    let host = link.host_str().ok_or(INVALID_LINK)?;
    let api = match &record.record_file {
        Some(file) => format!("https://{host}/api/event-sessions/{}/record-files/{file}/flow?withoutCuts=false", record.event_session),
        None => format!("https://{host}/api/eventsessions/{}/record?withoutCuts=false", record.event_session),
    };
    let api = reqwest::Url::parse(&api).map_err(|_| INVALID_LINK)?;
    let response = tokio::time::timeout(Duration::from_secs(60), client.get(api).send())
        .await
        .map_err(|_| DOWNLOAD_FAILED)?
        .map_err(|_| DOWNLOAD_FAILED)?;
    let status = response.status();
    let data: serde_json::Value = response.json().await.map_err(|_| DOWNLOAD_FAILED)?;
    let code = data.pointer("/error/code").map(|code| code.to_string().trim_matches('"').to_ascii_uppercase());
    let denied = matches!(code.as_deref(), Some("401" | "403" | "UNAUTHORIZED" | "FORBIDDEN"));
    if denied || matches!(status.as_u16(), 401 | 403) {
        return Err("This MTS Link recording is private: allow viewing by link".into());
    }
    if code.is_some() || !status.is_success() {
        return Err("MTS Link recording not found".into());
    }
    let chunks = mts_chunks(&data);
    if chunks.is_empty() {
        return Err("The MTS Link recording has no audio yet".into());
    }
    let mut total = 0;
    let mut audio = Vec::new();
    for (index, chunk) in chunks.iter().enumerate() {
        let url = reqwest::Url::parse(&chunk.url).map_err(|_| DOWNLOAD_FAILED)?;
        let path = folder.join(format!("part-{index}.mp4"));
        save(send(&client, url).await?, &path, &mut total).await?;
        let probed = path.clone();
        let has_audio = tokio::task::spawn_blocking(move || has_audio(&probed))
            .await
            .map_err(|error| error.to_string())??;
        if has_audio {
            audio.push((path, chunk.start));
        } else {
            let _ = tokio::fs::remove_file(&path).await;
        }
    }
    if audio.is_empty() {
        return Err("The MTS Link recording has no audio yet".into());
    }
    let output = folder.join("audio.m4a");
    let parts = audio.clone();
    let mixed = output.clone();
    tokio::task::spawn_blocking(move || mix(&parts, &mixed))
        .await
        .map_err(|error| error.to_string())??;
    for (path, _) in audio {
        let _ = tokio::fs::remove_file(path).await;
    }
    let title = data
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(|| link.to_string(), str::to_owned);
    let recorded_at = data
        .get("createAt")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| chrono::DateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%z").ok())
        .map(|value| value.with_timezone(&chrono::Utc).to_rfc3339());
    Ok(Fetched::Media { title, path: output, recorded_at })
}

/// Every piece of the recording that may have sound, in order, each once:
/// screen shares carry only video and are not downloaded.
fn mts_chunks(data: &serde_json::Value) -> Vec<MtsChunk> {
    let mut chunks: Vec<MtsChunk> = Vec::new();
    for event in data.get("eventLogs").and_then(serde_json::Value::as_array).into_iter().flatten() {
        let Some(url) = event.pointer("/data/url").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let screen = event.pointer("/data/stream/screensharing").is_some();
        if screen || !url.starts_with("https://") || chunks.iter().any(|chunk| chunk.url == url) {
            continue;
        }
        let start = event.get("relativeTime").and_then(serde_json::Value::as_f64).unwrap_or(0.0).max(0.0);
        chunks.push(MtsChunk { url: url.to_owned(), start });
    }
    chunks
}

/// Whether the file has an audio stream.
fn has_audio(path: &Path) -> Result<bool, String> {
    let output = ffmpeg()?.arg("-i").arg(path).output().map_err(|error| error.to_string())?;
    Ok(String::from_utf8_lossy(&output.stderr)
        .lines()
        .any(|line| line.trim_start().starts_with("Stream #") && line.contains("Audio:")))
}

/// Mix the pieces into one mono track, each at its offset in the recording.
fn mix(parts: &[(PathBuf, f64)], output: &Path) -> Result<(), String> {
    let mut command = ffmpeg()?;
    command.args(["-y", "-loglevel", "error"]);
    for (path, _) in parts {
        command.arg("-i").arg(path);
    }
    let mut filter = String::new();
    let mut inputs = String::new();
    for (index, (_, start)) in parts.iter().enumerate() {
        let delay = (start * 1000.0).round() as u64;
        filter.push_str(&format!(
            "[{index}:a]aresample=16000,aformat=sample_fmts=fltp:channel_layouts=mono,adelay=delays={delay}:all=1[a{index}];"
        ));
        inputs.push_str(&format!("[a{index}]"));
    }
    filter.push_str(&format!("{inputs}amix=inputs={}:normalize=0:dropout_transition=0[out]", parts.len()));
    let partial = output.with_extension("partial.m4a");
    let result = command
        .args(["-filter_complex", &filter, "-map", "[out]", "-c:a", "aac", "-b:a", "64k"])
        .arg(&partial)
        .output()
        .map_err(|error| error.to_string())?;
    if !result.status.success() {
        let _ = std::fs::remove_file(&partial);
        log::warn!("ffmpeg could not mix the MTS Link recording: {}", String::from_utf8_lossy(&result.stderr).trim());
        return Err("Could not assemble the MTS Link recording".into());
    }
    std::fs::rename(&partial, output).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(link: &str) -> Option<MtsRecord> {
        super::record(&reqwest::Url::parse(link).unwrap())
    }

    #[test]
    fn reads_mts_link_recordings() {
        assert_eq!(
            parse("https://my.mts-link.ru/j/520605/26983653802/record-new/26518139342"),
            Some(MtsRecord { event_session: "26518139342".into(), record_file: None })
        );
        assert_eq!(
            parse("https://my.mts-link.ru/12345678/987654321/record-new/123456789/record-file/1234567890"),
            Some(MtsRecord { event_session: "123456789".into(), record_file: Some("1234567890".into()) })
        );
        assert_eq!(
            parse("https://events.webinar.ru/520605/26983653802/record/26518139342/record-file/2181353037"),
            Some(MtsRecord { event_session: "26518139342".into(), record_file: Some("2181353037".into()) })
        );
        assert_eq!(parse("https://example.com/record-new/1"), None);
        assert_eq!(parse("https://my.mts-link.ru/j/520605/26983653802"), None);
    }

    #[test]
    fn takes_each_media_piece_once() {
        let data = serde_json::json!({ "eventLogs": [
            { "module": "message.add", "data": { "text": "hi" }, "relativeTime": 0.5 },
            { "module": "mediasession.add", "data": { "url": "https://a/1.mp4" }, "relativeTime": 1.2 },
            { "module": "mediasession.add", "data": { "url": "https://a/1.mp4" }, "relativeTime": 9.0 },
            { "module": "mediasession.add", "data": { "url": "https://a/2.mp4" }, "relativeTime": 303.8 },
            { "module": "mediasession.add", "data": { "url": "https://a/3.mp4", "stream": { "screensharing": { "id": 1 } } }, "relativeTime": 343.4 },
        ]});
        assert_eq!(mts_chunks(&data), vec![
            MtsChunk { url: "https://a/1.mp4".into(), start: 1.2 },
            MtsChunk { url: "https://a/2.mp4".into(), start: 303.8 },
        ]);
    }
}
