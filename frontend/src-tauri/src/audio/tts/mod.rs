//! Offline text-to-speech for recaps and playback of saved meeting readings.
//!
//! Speech comes from Qwen3-TTS (Apache-2.0) run through llama.cpp on the GPU;
//! see `qwen.rs` for why it is a separate process and `server.rs` for the
//! resident one that keeps the model loaded between sentences. Models live under
//! `<app data>/models/tts/qwen/<variant>/` and the runtime under
//! `<app data>/tts-runtime/`; `install.rs` downloads both.

pub mod commands;
pub(crate) mod install;
mod llama_ffi;
pub(crate) mod expression;
mod higgs;
mod qwen;
pub mod normalize;
pub mod pronunciation;
pub mod server;
pub mod stress;
pub mod summary_audio;
pub mod voices;
pub(crate) mod text;

pub use commands::{
    __cmd__tts_download_model, __cmd__tts_get_status, __cmd__tts_set_settings,
    __tauri_command_name_tts_download_model, __tauri_command_name_tts_get_status,
    __tauri_command_name_tts_set_settings, load_settings, preload, tts_download_model,
    tts_get_status, tts_set_settings,
};
