//! Quitting saves the running recording first (ADR 0029).

use crate::audio::recording_session::{SessionPhase, RECORDING_SESSION};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, ExitRequestApi, Runtime, RESTART_EXIT_CODE};

static FINISHING: AtomicBool = AtomicBool::new(false);
static RECORDING_FINISHED: AtomicBool = AtomicBool::new(false);

/// Hold the exit until the recording is saved, then quit. Tauri does not let
/// a restart be held, so that one goes through.
pub(crate) fn on_exit_requested<R: Runtime>(
    app: &AppHandle<R>,
    code: Option<i32>,
    api: &ExitRequestApi,
) {
    let recording = RECORDING_SESSION.is_active();
    if !must_wait(code, recording, RECORDING_FINISHED.load(Ordering::SeqCst)) {
        return;
    }
    api.prevent_exit();
    if FINISHING.swap(true, Ordering::SeqCst) {
        return;
    }
    log::info!("Quit requested while recording: saving the recording first");
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        finish_recording(&app).await;
        RECORDING_FINISHED.store(true, Ordering::SeqCst);
        app.exit(0);
    });
}

fn must_wait(code: Option<i32>, recording: bool, finished: bool) -> bool {
    recording && !finished && code != Some(RESTART_EXIT_CODE)
}

/// A failed stop still ends the session; its audio stays in the checkpoints
/// and is offered for recovery at the next start.
async fn finish_recording<R: Runtime>(app: &AppHandle<R>) {
    loop {
        match RECORDING_SESSION.phase() {
            SessionPhase::Idle => return,
            SessionPhase::Starting | SessionPhase::Stopping => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            SessionPhase::Recording | SessionPhase::Paused => {
                match RECORDING_SESSION.stop(app.clone()).await {
                    Ok(_) => return,
                    Err(error) => log::error!("Could not save the recording on quit: {error}"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unsaved_recording_holds_the_exit() {
        assert!(must_wait(Some(0), true, false));
        assert!(must_wait(None, true, false));
        assert!(!must_wait(Some(0), false, false));
        assert!(!must_wait(Some(0), true, true));
        assert!(!must_wait(Some(RESTART_EXIT_CODE), true, false));
    }
}
