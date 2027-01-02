use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Release {
    pub version: &'static str,
    pub repository: &'static str,
    pub archive: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// Sentences one pass of the model speaks together; 1 without native batching.
    pub lanes: usize,
}

impl Release {
    const MARK: &'static str = "release.txt";

    pub fn url(&self) -> String {
        format!("https://github.com/{}/releases/download/{}/{}", self.repository, self.version, self.archive)
    }

    pub fn is_in(&self, directory: &Path) -> bool {
        directory.join(super::SERVER).is_file()
            && std::fs::read_to_string(directory.join(Self::MARK)).is_ok_and(|text| text.trim() == self.version)
    }

    pub fn mark(&self, directory: &Path) -> std::io::Result<()> {
        std::fs::write(directory.join(Self::MARK), self.version)
    }
}

#[cfg(target_os = "windows")]
pub const RELEASE: Option<Release> = Some(Release {
    version: "v0.9.10-rumeet.1",
    repository: "enrey/audio.cpp",
    archive: "audio-v0.9.10-rumeet.1-bin-windows-x64-vulkan.zip",
    size: 26_900_548,
    sha256: "e5b4177bc936205a13f5ad6276c06f30f49c4e53e66f8326ed54ba236373f800",
    lanes: 8,
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const RELEASE: Option<Release> = Some(Release {
    version: "v0.9.6",
    repository: "0xShug0/audio.cpp",
    archive: "audio-v0.9.6-bin-macos-arm64-metal.tar.gz",
    size: 40_423_741,
    sha256: "11848bf10d1142f18ec852051ff8dcd90c12b65b95e6f902b487bae565e3dfe0",
    lanes: 1,
});
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
pub const RELEASE: Option<Release> = Some(Release {
    version: "v0.9.6",
    repository: "0xShug0/audio.cpp",
    archive: "audio-v0.9.6-bin-macos-x64-metal.tar.gz",
    size: 43_083_262,
    sha256: "a3e082a554a0e2752aabb610dcd30971a4bd1145d5db1e6e41b9f03e26f58c82",
    lanes: 1,
});
#[cfg(not(any(
    target_os = "windows",
    all(target_os = "macos", any(target_arch = "aarch64", target_arch = "x86_64"))
)))]
pub const RELEASE: Option<Release> = None;

/// Where an archive entry goes inside the runtime folder, when it is kept.
pub fn keep(path: &str, file: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    if let Some(index) = parts.iter().position(|part| *part == "model_specs") {
        return (file.ends_with(".json") && index + 2 == parts.len()).then(|| Path::new("model_specs").join(file));
    }
    if parts.len() > 2 || (parts.len() == 2 && parts[0] == "tools") {
        return None;
    }
    (file == super::SERVER
        || file == "LICENSE"
        || file.ends_with(".dll")
        || file.ends_with(".dylib")
        || file.ends_with(".metal"))
    .then(|| PathBuf::from(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_server_its_libraries_and_model_specs() {
        assert_eq!(keep(crate::SERVER, crate::SERVER), Some(PathBuf::from(crate::SERVER)));
        assert_eq!(keep("vcruntime140.dll", "vcruntime140.dll"), Some(PathBuf::from("vcruntime140.dll")));
        assert_eq!(
            keep("model_specs/higgs_audio_tts.json", "higgs_audio_tts.json"),
            Some(Path::new("model_specs").join("higgs_audio_tts.json"))
        );
        assert_eq!(keep("tools/model_manager_v2.py", "model_manager_v2.py"), None);
        assert_eq!(keep("tools/cmake/x.dll", "x.dll"), None);
        assert_eq!(keep("audiocpp_cli.exe", "audiocpp_cli.exe"), None);
    }

    #[test]
    fn a_runtime_without_the_mark_is_another_release() {
        let Some(release) = RELEASE else { return };
        let folder = std::env::temp_dir().join(format!("ru-meet-audiocpp-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(crate::SERVER), b"").unwrap();
        assert!(!release.is_in(&folder));
        release.mark(&folder).unwrap();
        assert!(release.is_in(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
