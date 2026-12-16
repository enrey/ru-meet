//! The endpoints a call runs on (ADR 0025). An automatic recording opens the
//! call's microphone and output instead of the ones saved in recording
//! preferences, and follows them when the call moves; a manual recording on
//! other endpoints only gets a prompt to switch.
use super::call_apps::{AudioClient, MicHolders};
use crate::audio::recording_session::RECORDING_SESSION;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

/// Endpoint names as cpal reports them, without the `(input)`/`(output)` suffix.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CallDevices {
    pub microphone: Option<String>,
    pub system: Option<String>,
}

impl CallDevices {
    fn is_empty(&self) -> bool {
        self.microphone.is_none() && self.system.is_none()
    }

    pub(crate) fn microphone_request(&self) -> Option<String> {
        self.microphone.as_ref().map(|name| format!("{name} (input)"))
    }

    pub(crate) fn system_request(&self) -> Option<String> {
        self.system.as_ref().map(|name| format!("{name} (output)"))
    }
}

async fn output_clients() -> Vec<AudioClient> {
    #[cfg(target_os = "windows")]
    {
        match tokio::task::spawn_blocking(super::windows::output_clients).await {
            Ok(Ok(clients)) => clients,
            result => {
                log::debug!("Output session listing failed: {result:?}");
                Vec::new()
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    Vec::new()
}

fn saved_name(saved: Option<&str>) -> Option<String> {
    saved
        .and_then(|name| crate::audio::devices::parse_audio_device(name).ok())
        .map(|device| device.name)
}

/// The saved endpoint when the call uses it too, else the first the call uses.
fn choose(endpoints: &[String], saved: Option<&str>) -> Option<String> {
    let saved = saved_name(saved);
    endpoints
        .iter()
        .find(|endpoint| Some(*endpoint) == saved.as_ref())
        .or(endpoints.first())
        .cloned()
}

/// The endpoints of the active call; empty without a call or where the system
/// does not say which endpoint a session uses.
pub(crate) async fn of_call<R: Runtime>(app: &AppHandle<R>, holders: &MicHolders) -> CallDevices {
    if !holders.call_active() {
        return CallDevices::default();
    }
    let outputs = output_clients().await;
    let preferences = crate::audio::recording_preferences::load_recording_preferences(app)
        .await
        .ok();
    CallDevices {
        microphone: choose(
            &holders.call_microphones,
            preferences
                .as_ref()
                .and_then(|p| p.preferred_mic_device.as_deref()),
        ),
        system: choose(
            &holders.call_outputs(&outputs),
            preferences
                .as_ref()
                .and_then(|p| p.preferred_system_device.as_deref()),
        ),
    }
}

/// What differs between the call's endpoints and the recording's.
fn mismatch(call: &CallDevices, microphone: Option<&str>, system: Option<&str>) -> CallDevices {
    CallDevices {
        microphone: call
            .microphone
            .clone()
            .filter(|wanted| Some(wanted.as_str()) != microphone),
        system: call
            .system
            .clone()
            .filter(|wanted| Some(wanted.as_str()) != system),
    }
}

/// A difference must hold for this many ticks before it is acted on, so an
/// app reopening its devices does not bounce the recording between them.
const SETTLE_TICKS: u32 = 2;

#[derive(Default)]
pub(crate) struct Follower {
    pending: Option<(CallDevices, u32)>,
    /// Acted on already for this recording: switched, refused or prompted.
    handled: Option<(u64, CallDevices)>,
}

impl Follower {
    fn settle(&mut self, generation: u64, difference: CallDevices) -> Option<CallDevices> {
        if difference.is_empty()
            || self
                .handled
                .as_ref()
                .is_some_and(|(handled, devices)| *handled == generation && *devices == difference)
        {
            self.pending = None;
            return None;
        }
        let ticks = match &self.pending {
            Some((pending, ticks)) if *pending == difference => ticks + 1,
            _ => 1,
        };
        if ticks < SETTLE_TICKS {
            self.pending = Some((difference, ticks));
            return None;
        }
        self.pending = None;
        self.handled = Some((generation, difference.clone()));
        Some(difference)
    }

    pub(crate) fn reset(&mut self) {
        self.pending = None;
    }

    /// Bring the recording `generation` onto the call's endpoints: switch an
    /// automatic one, prompt for a manual one.
    pub(crate) async fn follow<R: Runtime>(
        &mut self,
        app: &AppHandle<R>,
        generation: u64,
        automatic: bool,
        call: &CallDevices,
    ) {
        let Ok((microphone, system)) = RECORDING_SESSION.with_manager(|manager| {
            let state = manager.get_state();
            (
                state.get_microphone_device().map(|device| device.name.clone()),
                state.get_system_device().map(|device| device.name.clone()),
            )
        }) else {
            self.reset();
            return;
        };
        let difference = mismatch(call, microphone.as_deref(), system.as_deref());
        let Some(difference) = self.settle(generation, difference) else {
            return;
        };
        if !automatic {
            log::info!(
                "Call runs on other devices than the recording: {difference:?} (recording: {microphone:?}, {system:?})"
            );
            let _ = app.emit("recording-device-mismatch", &difference);
            return;
        }
        log::info!("Following the call to {difference:?}");
        if let Some(name) = &difference.microphone {
            if let Err(error) =
                crate::audio::recording_commands::switch_recording_microphone(app.clone(), Some(name.clone()))
                    .await
            {
                log::warn!("Could not switch the recording to the call microphone '{name}': {error}");
            }
        }
        if let Some(name) = &difference.system {
            if let Err(error) = crate::audio::recording_commands::switch_recording_system_audio(
                app.clone(),
                Some(name.clone()),
            )
            .await
            {
                log::warn!("Could not switch the recording to the call output '{name}': {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn devices(microphone: Option<&str>, system: Option<&str>) -> CallDevices {
        CallDevices {
            microphone: microphone.map(Into::into),
            system: system.map(Into::into),
        }
    }

    #[test]
    fn the_saved_endpoint_wins_only_when_the_call_uses_it() {
        let endpoints = ["Headset".to_string(), "Desk".to_string()];
        assert_eq!(choose(&endpoints, Some("Desk (input)")).as_deref(), Some("Desk"));
        assert_eq!(choose(&endpoints, Some("Webcam (input)")).as_deref(), Some("Headset"));
        assert_eq!(choose(&endpoints, None).as_deref(), Some("Headset"));
        assert_eq!(choose(&[], Some("Desk (input)")), None);
    }

    #[test]
    fn only_the_differing_endpoints_are_switched() {
        let call = devices(Some("Headset"), Some("Headphones"));
        assert_eq!(
            mismatch(&call, Some("Desk"), Some("Headphones")),
            devices(Some("Headset"), None)
        );
        assert!(mismatch(&call, Some("Headset"), Some("Headphones")).is_empty());
        assert!(mismatch(&CallDevices::default(), Some("Desk"), None).is_empty());
    }

    #[test]
    fn a_difference_is_acted_on_once_after_it_settles() {
        let mut follower = Follower::default();
        let moved = devices(Some("Headset"), None);
        assert_eq!(follower.settle(1, moved.clone()), None);
        assert_eq!(follower.settle(1, moved.clone()), Some(moved.clone()));
        assert_eq!(follower.settle(1, moved.clone()), None);
        assert_eq!(follower.settle(1, moved.clone()), None);
        assert_eq!(follower.settle(2, moved.clone()), None);
        assert_eq!(follower.settle(2, moved.clone()), Some(moved));
    }

    #[test]
    fn a_brief_difference_is_ignored() {
        let mut follower = Follower::default();
        assert_eq!(follower.settle(1, devices(Some("Headset"), None)), None);
        assert_eq!(follower.settle(1, CallDevices::default()), None);
        assert_eq!(follower.settle(1, devices(Some("Headset"), None)), None);
    }
}
