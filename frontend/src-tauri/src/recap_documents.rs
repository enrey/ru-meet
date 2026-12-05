//! Local documents as recap sources: Markdown and other plain text are read as is,
//! office documents, PDF, HTML, tables and feeds are converted to Markdown by `markitdown`.
//! Audio and video that Import takes are picked here too; a task transcribes them once added.

use serde::Serialize;
use std::path::Path;
use crate::audio::constants::AUDIO_EXTENSIONS;
use crate::recaps::{is_media_name, media_stash};
use tauri::{ipc::InvokeBody, AppHandle, Runtime};
use tauri_plugin_dialog::DialogExt;

/// Read as UTF-8 text (a BOM is dropped).
const TEXT_EXTENSIONS: &[&str] = &[
    "md", "markdown", "mdown", "mkd", "txt", "text", "rst", "adoc", "asciidoc", "org", "tex",
    "log", "json", "jsonl", "yaml", "yml", "toml", "ini", "srt", "vtt", "sub", "tsv",
];
/// Converted by `markitdown`; images are left out, they need an LLM.
const CONVERTED_EXTENSIONS: &[&str] = &[
    "pdf", "docx", "xlsx", "xls", "pptx", "html", "htm", "csv", "xml", "rss", "atom", "zip",
];
const MAX_DOCUMENT_BYTES: u64 = 200 * 1024 * 1024;
const FILE_NAME_HEADER: &str = "x-file-name";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecapDocument {
    name: String,
    text: String,
}

fn extension(name: &str) -> Option<String> {
    Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
}

fn supported_extensions() -> Vec<&'static str> {
    TEXT_EXTENSIONS
        .iter()
        .chain(CONVERTED_EXTENSIONS)
        .chain(AUDIO_EXTENSIONS)
        .copied()
        .collect()
}

/// The extensions of the audio and video read by transcription, for the page to say so.
#[tauri::command]
pub fn recap_media_extensions() -> Vec<&'static str> {
    AUDIO_EXTENSIONS.to_vec()
}

fn convert(name: &str, bytes: &[u8]) -> Result<String, String> {
    let extension = extension(name).ok_or("This file type is not supported")?;
    let text = if TEXT_EXTENSIONS.contains(&extension.as_str()) {
        let text = String::from_utf8_lossy(bytes);
        text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned()
    } else if CONVERTED_EXTENSIONS.contains(&extension.as_str()) {
        let options = markitdown::model::ConversionOptions {
            file_extension: Some(format!(".{extension}")),
            url: None,
            llm_client: None,
            llm_model: None,
        };
        // Parsers of damaged files may panic rather than fail.
        std::panic::catch_unwind(|| markitdown::MarkItDown::new().convert_bytes(bytes, Some(options)))
            .map_err(|_| "Could not read the file")?
            .map_err(|error| {
                log::warn!("Could not convert {name}: {error}");
                "Could not read the file".to_owned()
            })?
            .ok_or("Could not read the file")?
            .text_content
    } else {
        return Err("This file type is not supported".into());
    };
    let text = text.replace("\r\n", "\n");
    if text.trim().is_empty() {
        return Err("The file has no text".into());
    }
    Ok(text)
}

async fn convert_blocking(name: String, bytes: Vec<u8>) -> Result<RecapDocument, String> {
    tokio::task::spawn_blocking(move || {
        let text = convert(&name, &bytes)?;
        Ok(RecapDocument { name, text })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn pick_recap_documents<R: Runtime>(app: AppHandle<R>) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .add_filter("Documents, audio and video", &supported_extensions())
            .blocking_pick_files()
            .unwrap_or_default()
            .into_iter()
            .map(|path| path.to_string())
            .collect()
    })
    .await
    .map_err(|error| error.to_string())
}

/// A file picked or dropped onto the window, by its path.
#[tauri::command]
pub async fn read_recap_document(path: String) -> Result<RecapDocument, String> {
    let path = std::path::PathBuf::from(path);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or("This file type is not supported")?;
    if !extension(&name).is_some_and(|value| supported_extensions().contains(&value.as_str())) {
        return Err("This file type is not supported".into());
    }
    let metadata = tokio::fs::metadata(&path)
        .await
        .ok()
        .filter(|metadata| metadata.is_file())
        .ok_or("File unavailable")?;
    if metadata.len() > MAX_DOCUMENT_BYTES {
        return Err("The file exceeds 200 MB".into());
    }
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| "File unavailable")?;
    convert_blocking(name, bytes).await
}

/// A pasted file, whose path the webview does not know: raw bytes, the name in a header.
#[tauri::command]
pub async fn read_recap_document_bytes(request: tauri::ipc::Request<'_>) -> Result<RecapDocument, String> {
    let (name, bytes) = pasted(&request)?;
    convert_blocking(name, bytes.clone()).await
}

/// A pasted audio or video file kept on disk for its transcription; its path.
#[tauri::command]
pub async fn stash_recap_media<R: Runtime>(app: AppHandle<R>, request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let (name, bytes) = pasted(&request)?;
    if !is_media_name(&name) {
        return Err("This file type is not supported".into());
    }
    // The file keeps its name, which the source shows, in a folder of its own.
    let folder = media_stash(&app)?.join(uuid::Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&folder).await.map_err(|error| error.to_string())?;
    let path = folder.join(Path::new(&name).file_name().ok_or("This file type is not supported")?);
    tokio::fs::write(&path, bytes).await.map_err(|_| "Could not save the file")?;
    Ok(path.to_string_lossy().into_owned())
}

/// The name and the bytes of a pasted file.
fn pasted<'a>(request: &'a tauri::ipc::Request<'_>) -> Result<(String, &'a Vec<u8>), String> {
    let name = request
        .headers()
        .get(FILE_NAME_HEADER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| percent_encoding::percent_decode_str(value).decode_utf8().ok())
        .map(|value| value.into_owned())
        .filter(|value| !value.trim().is_empty())
        .ok_or("This file type is not supported")?;
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("Could not read the file".into());
    };
    if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err("The file exceeds 200 MB".into());
    }
    Ok((name, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_markdown_as_is() {
        let text = convert("notes.MD", "\u{feff}# Заголовок\r\n\r\nТекст".as_bytes()).unwrap();
        assert_eq!(text, "# Заголовок\n\nТекст");
    }

    #[test]
    fn converts_csv_and_html() {
        assert!(convert("table.csv", b"a,b\n1,2\n").unwrap().contains('1'));
        assert!(convert("page.html", b"<h1>Title</h1><p>Body</p>").unwrap().contains("Body"));
    }

    #[test]
    fn rejects_unsupported_and_empty_files() {
        assert!(convert("photo.png", b"x").is_err());
        assert!(convert("empty.txt", b"  \n").is_err());
        assert!(convert("noext", b"text").is_err());
    }
}
