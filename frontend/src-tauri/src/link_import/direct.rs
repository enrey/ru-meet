//! A direct link to an audio or video file.

use super::{client, save, send, Fetched};
use std::path::Path;

pub(super) async fn fetch(url: &reqwest::Url, folder: &Path) -> Result<Fetched, String> {
    let response = send(&client()?, url.clone()).await?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let extension = Path::new(response.url().path())
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let known = crate::recaps::is_media_name(&format!("file.{extension}"));
    let media_type = content_type.starts_with("video/") || content_type.starts_with("audio/");
    if content_type.starts_with("text/") || (!media_type && !known) {
        return Err("Use a direct link to a video file".into());
    }
    let path = folder.join(if known { format!("video.{extension}") } else { "video.mp4".into() });
    save(response, &path, &mut 0).await?;
    Ok(Fetched::Media { title: url.to_string(), path, recorded_at: None })
}
