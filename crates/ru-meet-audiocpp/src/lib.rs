pub mod batch;
mod release;

pub use release::{keep, Release, RELEASE};

pub const SERVER: &str = if cfg!(windows) { "audiocpp_server.exe" } else { "audiocpp_server" };
pub const BACKEND: &str = if cfg!(target_os = "macos") { "metal" } else { "vulkan" };
pub const FAMILY: &str = "higgs_audio_tts";
