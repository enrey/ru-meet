//! TypeScript types for the frontend, generated from the command DTOs (ADR 0015).
//!
//! The files live in `frontend/src/bindings/` and are committed, so the
//! frontend builds without Rust. A debug build rewrites them at startup, so
//! `tauri:dev` keeps them current after a DTO changes; `cargo test` fails while
//! they are stale and rewrites them at the same time.

use std::path::{Path, PathBuf};

use ts_rs::{Config, TS};

use crate::api::{
    CustomOpenAIConfigDto, FoundLineDto, FoundMeetingDto, FoundSummaryLineDto, LibrarySearchDto, MeetingDetails,
    MeetingTranscript, RecordingRecoveryCandidateDto, RecordingRecoveryMatchDto, TranscriptMatchDto, TranscriptSearchDto,
};
use crate::audio::interrupted_recordings::{
    InterruptedLineDto, InterruptedRecordingDto, RecoveredRecordingDto,
};
use crate::audio::voiceprint::{SpeakerProfileLinkDto, VoiceProfileDto, VoiceSampleDto};
use crate::phone::route::{PhoneConnectionDto, PhoneRouteDto, PhoneRoutesDto};
use crate::phone::{PhoneStatusDto, PhoneSyncDto, PhoneVoiceoverDto};
use crate::recap_folders::{RecapFolderAssignmentDto, RecapFolderDto, RecapLibraryDto};
use crate::recaps::{RecapCost, RecapSourceDto, RecapVoiceoverDto, SourceKindDto};
use crate::recording_folders::{
    AssignmentSourceDto, FolderAssignmentDto, FolderMoveDto, FolderSuggestionDto, RecordingFolderDto,
    RecordingLibraryDto,
};
use crate::summary::links::SummaryLinkDto;
use crate::summary::task_marks::SummaryTaskMarkDto;
use crate::system_load::{AppLoadDto, GpuLoadDto, SystemLoadDto};

/// Every exported type with its generated file; a new DTO goes here.
fn generated() -> Vec<(PathBuf, String)> {
    fn file<T: TS + 'static>(cfg: &Config) -> (PathBuf, String) {
        let name = T::output_path().expect("a DTO struct or enum has a file");
        let content = T::export_to_string(cfg).expect("a DTO converts to TypeScript");
        (name, content)
    }
    let cfg = Config::new();
    vec![
        file::<AppLoadDto>(&cfg),
        file::<AssignmentSourceDto>(&cfg),
        file::<CustomOpenAIConfigDto>(&cfg),
        file::<FolderAssignmentDto>(&cfg),
        file::<FolderMoveDto>(&cfg),
        file::<FolderSuggestionDto>(&cfg),
        file::<FoundLineDto>(&cfg),
        file::<FoundMeetingDto>(&cfg),
        file::<FoundSummaryLineDto>(&cfg),
        file::<GpuLoadDto>(&cfg),
        file::<InterruptedLineDto>(&cfg),
        file::<InterruptedRecordingDto>(&cfg),
        file::<LibrarySearchDto>(&cfg),
        file::<MeetingDetails>(&cfg),
        file::<MeetingTranscript>(&cfg),
        file::<PhoneConnectionDto>(&cfg),
        file::<PhoneRouteDto>(&cfg),
        file::<PhoneRoutesDto>(&cfg),
        file::<PhoneStatusDto>(&cfg),
        file::<PhoneSyncDto>(&cfg),
        file::<PhoneVoiceoverDto>(&cfg),
        file::<RecapFolderAssignmentDto>(&cfg),
        file::<RecapFolderDto>(&cfg),
        file::<RecapLibraryDto>(&cfg),
        file::<RecapSourceDto>(&cfg),
        file::<RecapVoiceoverDto>(&cfg),
        file::<RecapCost>(&cfg),
        file::<RecordingFolderDto>(&cfg),
        file::<RecordingLibraryDto>(&cfg),
        file::<RecordingRecoveryCandidateDto>(&cfg),
        file::<RecordingRecoveryMatchDto>(&cfg),
        file::<RecoveredRecordingDto>(&cfg),
        file::<SourceKindDto>(&cfg),
        file::<SpeakerProfileLinkDto>(&cfg),
        file::<SummaryLinkDto>(&cfg),
        file::<SummaryTaskMarkDto>(&cfg),
        file::<SystemLoadDto>(&cfg),
        file::<TranscriptMatchDto>(&cfg),
        file::<TranscriptSearchDto>(&cfg),
        file::<VoiceProfileDto>(&cfg),
        file::<VoiceSampleDto>(&cfg),
    ]
}

fn bindings_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings")
}

/// Writes the generated files that differ from the ones on disk and returns
/// their names. Unchanged files are left alone, so `next dev` does not reload.
pub fn write_changed() -> std::io::Result<Vec<PathBuf>> {
    let dir = bindings_dir();
    std::fs::create_dir_all(&dir)?;
    let mut changed = Vec::new();
    for (name, content) in generated() {
        let path = dir.join(&name);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(content.as_str()) {
            std::fs::write(&path, content)?;
            changed.push(name);
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn committed_bindings_match_the_dtos() {
        let changed = super::write_changed().expect("bindings are writable");
        assert!(
            changed.is_empty(),
            "frontend/src/bindings was stale and has been rewritten: {changed:?}; commit the files"
        );
    }
}
