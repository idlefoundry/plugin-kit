use crate::settings::{self, Setting};
use plugin_kit_standalone::{AppHandle, ApplyReceipt, Config, Snapshot};

/// MIDI ports are checkboxes. Order changes alone do not require a restart.
fn same_settings(left: &Config, right: &Config) -> bool {
    if left == right {
        return true;
    }
    let (mut left, mut right) = (left.clone(), right.clone());
    left.midi_inputs.sort();
    right.midi_inputs.sort();
    left == right
}

/// UI-thread state for one settings dialog. Works independently of any window.
#[derive(Debug)]
pub struct Picker {
    snapshot: Snapshot,
    draft: Config,
    pending: Option<(Config, ApplyReceipt)>,
    error: Option<String>,
}

impl Picker {
    pub fn new(snapshot: Snapshot) -> Self {
        Self {
            draft: snapshot.config.clone(),
            snapshot,
            pending: None,
            error: None,
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    pub fn draft(&self) -> &Config {
        &self.draft
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn has_changes(&self) -> bool {
        self.pending() || !same_settings(&self.draft, &self.snapshot.config)
    }

    /// Replace the draft after a menu selection, including multi-select MIDI edits.
    pub fn edit(&mut self, draft: Config) {
        self.draft = draft;
        self.error = None;
    }

    /// Select a typed item from the current device or MIDI menu.
    pub fn choose(&mut self, item: settings::Choice) {
        item.choose(
            &mut self.draft,
            &self.snapshot.devices,
            &self.snapshot.config,
        );
        self.error = None;
    }

    pub fn step(&mut self, setting: Setting, by: i32) {
        self.edit(settings::step(
            setting,
            &self.draft,
            &self.snapshot.devices,
            by,
        ));
    }

    pub fn validate(&self) -> Result<(), String> {
        settings::validate(&self.draft, &self.snapshot.devices)
    }

    /// Return true if a new request was queued. Keep later edits while waiting.
    /// Use the same runtime for the lifetime of this picker.
    pub fn apply(&mut self, app: &AppHandle) -> Result<bool, String> {
        if self.pending() || !self.has_changes() {
            return Ok(false);
        }
        let receipt = self
            .validate()
            .and_then(|()| app.apply_tracked(self.draft.clone()))
            .inspect_err(|message| self.error = Some(message.clone()))?;
        self.pending = Some((self.draft.clone(), receipt));
        self.error = None;
        Ok(true)
    }

    /// Poll without waiting. The runtime publishes the snapshot before completing
    /// a receipt. Read it last to pick up any subsequent automatic MIDI selection.
    pub fn poll(&mut self, app: &AppHandle) {
        if let Some((_, receipt)) = &self.pending {
            let outcome = receipt.try_result().transpose();
            if let Some(result) = outcome {
                let (request, _) = self.pending.take().expect("polled a pending receipt");
                self.complete(request, result);
            }
        }
        self.update(app.snapshot());
    }

    fn complete(&mut self, request: Config, result: Result<Config, String>) {
        match result {
            Ok(accepted) => {
                if same_settings(&request, &self.draft) {
                    self.draft.clone_from(&accepted);
                }
                self.snapshot.config = accepted;
                self.error = None;
            }
            Err(message) => self.error = Some(message),
        }
    }

    fn update(&mut self, snapshot: Snapshot) {
        if !self.has_changes() {
            self.draft.clone_from(&snapshot.config);
        }
        self.snapshot = snapshot;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Alerts;
    use plugin_kit_standalone::{Devices, Phase};

    fn snapshot() -> Snapshot {
        Snapshot {
            config: Config::initial(),
            devices: Devices::default(),
            phase: Phase::Stopped,
            error: None,
            warning: None,
            actual_sample_rate: 0,
            actual_buffer_frames: 0,
            xruns: 0,
            midi_overflows: 0,
            input_overflows: 0,
            output_frames: 0,
        }
    }

    #[test]
    fn draft_follows_automatic_routing_until_edited() {
        let mut picker = Picker::new(snapshot());
        let mut next = snapshot();
        next.config.midi_inputs = vec!["Keys".into(), "Pads".into()];
        picker.update(next.clone());
        assert_eq!(picker.draft(), &next.config);
        picker.draft.midi_inputs.reverse();
        assert!(!picker.has_changes());
        picker.step(Setting::MidiChannel, -1);
        next.config.midi_inputs.clear();
        next.devices.midi_inputs.push("New".into());
        picker.update(next);
        assert_eq!(picker.draft.midi_channel, Some(16));
        assert_eq!(picker.draft.midi_inputs, ["Pads", "Keys"]);
        assert_eq!(picker.snapshot().devices.midi_inputs, ["New"]);
        assert!(picker.has_changes());
        assert!(picker.validate().is_err());
    }

    #[test]
    fn older_receipt_keeps_new_edits_and_reconciles_normalized_settings() {
        let mut picker = Picker::new(snapshot());
        picker.step(Setting::MidiChannel, 1);
        let request = picker.draft.clone();
        picker.step(Setting::MidiChannel, 1);
        let mut accepted = request.clone();
        accepted.sample_rate = 48_000;
        picker.complete(request, Ok(accepted.clone()));
        assert_eq!(picker.draft.midi_channel, Some(2));
        assert_eq!(picker.snapshot.config, accepted);
        assert!(picker.has_changes());
        picker.complete(picker.draft.clone(), Err("busy".into()));
        assert_eq!(picker.error(), Some("busy"));
        assert!(picker.has_changes());
        picker.complete(picker.draft.clone(), Ok(accepted.clone()));
        assert_eq!(picker.draft, accepted);
        assert!(!picker.has_changes());
        assert_eq!(picker.error(), None);
    }

    #[test]
    fn alerts_follow_error_precedence_and_rearm_after_recovery() {
        let mut alerts = Alerts::default();
        let mut s = snapshot();
        s.warning = Some("delayed".into());
        assert_eq!(alerts.update(&s), Some("delayed"));
        assert_eq!(alerts.update(&s), None);
        s.error = Some("stopped".into());
        assert_eq!(alerts.update(&s), Some("stopped"));
        s.error = None;
        assert_eq!(alerts.update(&s), Some("delayed"));
        assert_eq!(alerts.update(&snapshot()), None);
        assert_eq!(alerts.update(&s), Some("delayed"));
    }
}
