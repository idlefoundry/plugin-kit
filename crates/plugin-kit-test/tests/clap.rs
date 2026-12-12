//! Drive a real CLAP export, including failure cleanup, input, sample-accurate
//! automation, a parameter returned from process, and a second instance.
#![allow(unsafe_code)]

use nih_plug::prelude::*;
use plugin_kit_test::clap_host::{Event, Module, clap_sys::events::CLAP_EVENT_DONT_RECORD};
use plugin_kit_test::{CountingAlloc, assert_no_alloc};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[global_allocator]
static ALLOCATOR: CountingAlloc = CountingAlloc;
static DESTROYED: AtomicUsize = AtomicUsize::new(0);
static DEACTIVATED: AtomicUsize = AtomicUsize::new(0);

#[derive(Params)]
struct Controls {
    #[id = "gain"]
    gain: FloatParam,
}

struct Probe {
    controls: Arc<Controls>,
    held: bool,
}

impl Default for Probe {
    fn default() -> Self {
        Self {
            controls: Arc::new(Controls {
                gain: FloatParam::new("Gain", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
            }),
            held: false,
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        DESTROYED.fetch_add(1, Ordering::Relaxed);
    }
}

impl Plugin for Probe {
    const NAME: &'static str = "Probe";
    const VENDOR: &'static str = "Tests";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = "1";
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(1),
        main_output_channels: NonZeroU32::new(1),
        aux_input_ports: &[new_nonzero_u32(2)],
        ..AudioIOLayout::const_default()
    }];
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.controls.clone()
    }
    fn initialize(
        &mut self,
        _: &AudioIOLayout,
        config: &BufferConfig,
        _: &mut impl InitContext<Self>,
    ) -> bool {
        config.sample_rate >= 8_000.0
    }
    fn deactivate(&mut self) {
        DEACTIVATED.fetch_add(1, Ordering::Relaxed);
    }
    fn reset(&mut self) {
        self.held = false;
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        aux: &mut AuxiliaryBuffers,
        ctx: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        while let Some(event) = ctx.next_event() {
            match event {
                NoteEvent::NoteOn { .. } => self.held = true,
                NoteEvent::NoteOff { .. } => self.held = false,
                NoteEvent::MidiCC { timing, value, .. } => {
                    ctx.set_parameter_normalized(self.controls.gain.as_ptr(), value, timing);
                }
                _ => {}
            }
        }
        let gain = self.controls.gain.value();
        for (x, y) in buffer.as_slice()[0]
            .iter_mut()
            .zip(aux.inputs[0].as_slice()[1].iter())
        {
            *x = (*x + *y) * gain + if self.held { 1.0 } else { 0.0 };
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for Probe {
    const CLAP_ID: &'static str = "org.example.probe";
    const CLAP_DESCRIPTION: Option<&'static str> = None;
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect];
}

nih_export_clap!(Probe);

#[test]
fn factory_processing_and_teardown() {
    // SAFETY: the linked test export above is initialized once on this thread.
    let module = unsafe { Module::from_entry(&clap_entry, c"probe.clap") }.expect("module");
    let ids = module.ids().expect("enumerate");
    assert_eq!(ids.len(), 1);
    let id = &ids[0];
    assert_eq!(id.to_bytes(), Probe::CLAP_ID.as_bytes());
    assert!(module.instantiate(c"missing", 48_000.0, 16).is_err());
    assert!(module.instantiate(id, f64::NAN, 16).is_err());
    let initial = DESTROYED.load(Ordering::Relaxed);
    assert!(module.instantiate(id, 4000.0, 16).is_err());
    assert_eq!(DESTROYED.load(Ordering::Relaxed), initial + 1);
    assert_eq!(DEACTIVATED.load(Ordering::Relaxed), 0);

    let mut p = module.instantiate(id, 48_000.0, 16).expect("instance");
    let other = module.instantiate(id, 44_100.0, 32).expect("second");
    drop(module);
    assert_eq!(p.channels(true).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(p.channels(false).collect::<Vec<_>>(), [1]);
    assert!(p.input_mut(1, 2).is_none());
    p.input_mut(0, 0).expect("main").fill(1.0);
    p.input_mut(1, 1).expect("side").fill(1.0);
    let params = p.parameters().expect("parameters");
    let gain = params
        .iter()
        .find(|param| param.name == "Gain")
        .expect("gain");
    assert_eq!((gain.min, gain.max, gain.default), (0.0, 1.0, 0.5));
    let change = Event::param(4, gain.id, 0.25);
    assert!(p.process(17, &[]).is_err());
    assert!(p.process(0, &[]).is_err());
    assert!(p.process(4, &[change]).is_err());
    assert!(
        p.process(8, &[change, Event::param(1, gain.id, 0.0)])
            .is_err()
    );
    // Two automation points in one block. The host must pass both in order.
    p.process(8, &[Event::param(0, gain.id, 0.75), change])
        .expect("automation");
    assert_eq!(
        p.output(0, 0).expect("output"),
        [1.5, 1.5, 1.5, 1.5, 0.5, 0.5, 0.5, 0.5]
    );
    assert_eq!(p.value(gain.id), Some(0.25));
    assert_eq!(other.value(gain.id), Some(0.5));
    p.process(1, &[Event::note(0, 0, 0, 60, true, 1.0)])
        .expect("note");
    assert_eq!(p.output(0, 0).expect("held"), [1.5]);
    p.reset().expect("reset");
    assert_eq!(p.output(0, 0), Some([].as_slice()));
    assert_no_alloc(|| p.process(8, &[])).expect("after reset");
    assert_eq!(p.output(0, 0).expect("reset"), [0.5; 8]);
    p.process(8, &[Event::midi(2, 0, [0xb0, 1, 127])])
        .expect("MIDI");
    assert_eq!(p.changes().len(), 1);
    let out = p.changes()[0];
    assert_eq!((out.time, out.id, out.value), (2, gain.id, 1.0));
    assert_ne!(out.flags & CLAP_EVENT_DONT_RECORD, 0);
    drop((p, other));
    assert_eq!(DEACTIVATED.load(Ordering::Relaxed), 2);
    assert_eq!(DESTROYED.load(Ordering::Relaxed), initial + 3);
}
