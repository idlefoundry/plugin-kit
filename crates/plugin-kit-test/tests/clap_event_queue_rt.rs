//! Real-time zero-allocation regression tests for `nih_plug`'s CLAP event I/O.
//!
//! Exercises `nih_plug`'s CLAP wrapper directly (via `nih_export_clap!`) with a thread-local
//! counting global allocator measuring `(allocs, reallocs, frees, bytes)` across:
//! - Negative control proving the counting allocator detects heap alloc/realloc/free/bytes.
//! - Fresh, never-warmed CLAP instances receiving `512`, `513`, `1,025`, `4,096`, and `10,000`
//!   simultaneous MIDI CC, NoteOn/NoteOff/Choke, polyphonic modulation, and note-tuning events
//!   during `process()` -> strict `0/0/0/0` heap activity and 100% event / NoteOff delivery.
//! - Fresh, never-warmed CLAP instances receiving `512`, `513`, `1,025`, `4,096`, and `10,000`
//!   simultaneous MIDI/note/tuning/parameter events during `clap_plugin_params::flush()` ->
//!   strict `0/0/0/0` heap activity.
//! - Fresh, never-warmed CLAP instances emitting `512`, `513`, `1,025`, `4,096`, and `10,000`
//!   output events via `ProcessContext::send_event()` (plus interleaved `set_parameter_normalized`)
//!   -> strict `0/0/0/0` heap activity and 100% ordered delivery to `clap_output_events`.
//! - Sample-accurate block splitting (`SAMPLE_ACCURATE_AUTOMATION = true`) over large bursts
//!   including same-sample `MidiCC -> PARAM_VALUE` ordering (`split_before`), `MonoAutomation`,
//!   and `NaN`/`±Inf` parameter rejection -> strict `0/0/0/0` heap activity.
#![allow(unsafe_code)]

use nih_plug::prelude::*;
use plugin_kit_test::clap_host::clap_sys::{
    audio_buffer::clap_audio_buffer,
    events::{
        CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_DONT_RECORD, CLAP_EVENT_MIDI, CLAP_EVENT_NOTE_CHOKE,
        CLAP_EVENT_NOTE_END, CLAP_EVENT_NOTE_EXPRESSION, CLAP_EVENT_NOTE_OFF, CLAP_EVENT_NOTE_ON,
        CLAP_EVENT_PARAM_MOD, CLAP_EVENT_PARAM_VALUE, CLAP_EVENT_TRANSPORT,
        CLAP_NOTE_EXPRESSION_TUNING, CLAP_TRANSPORT_HAS_SECONDS_TIMELINE, CLAP_TRANSPORT_HAS_TEMPO,
        CLAP_TRANSPORT_IS_PLAYING, clap_event_header, clap_event_midi, clap_event_note,
        clap_event_note_expression, clap_event_param_mod, clap_event_param_value,
        clap_event_transport, clap_input_events, clap_output_events,
    },
    ext::{
        params::{CLAP_EXT_PARAMS, clap_param_info, clap_plugin_params},
        thread_check::{CLAP_EXT_THREAD_CHECK, clap_host_thread_check},
    },
    factory::plugin_factory::{CLAP_PLUGIN_FACTORY_ID, clap_plugin_factory},
    fixedpoint::CLAP_SECTIME_FACTOR,
    host::clap_host,
    plugin::clap_plugin,
    process::{CLAP_PROCESS_ERROR, clap_process},
    version::CLAP_VERSION,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::{CStr, c_char, c_void};
use std::num::NonZeroU32;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Thread-local heap activity counters: `(allocs, reallocs, frees, bytes)`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct AllocStats {
    allocs: usize,
    reallocs: usize,
    frees: usize,
    bytes: usize,
}

thread_local! {
    static THREAD_STATS: Cell<AllocStats> = const {
        Cell::new(AllocStats {
            allocs: 0,
            reallocs: 0,
            frees: 0,
            bytes: 0,
        })
    };
}

fn record_stats(update: impl FnOnce(&mut AllocStats)) {
    let _ = THREAD_STATS.try_with(|slot| {
        let mut s = slot.get();
        update(&mut s);
        slot.set(s);
    });
}

struct ByteCountingAlloc;

// SAFETY: forwards every operation unchanged to `System`; thread-local accounting cannot allocate
// or panic.
unsafe impl GlobalAlloc for ByteCountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_stats(|s| {
            s.allocs = s.allocs.wrapping_add(1);
            s.bytes = s.bytes.wrapping_add(layout.size());
        });
        // SAFETY: caller upholds `GlobalAlloc::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_stats(|s| {
            s.allocs = s.allocs.wrapping_add(1);
            s.bytes = s.bytes.wrapping_add(layout.size());
        });
        // SAFETY: caller upholds `GlobalAlloc::alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record_stats(|s| {
            s.frees = s.frees.wrapping_add(1);
        });
        // SAFETY: caller upholds `GlobalAlloc::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_stats(|s| {
            s.reallocs = s.reallocs.wrapping_add(1);
            s.bytes = s.bytes.wrapping_add(new_size);
        });
        // SAFETY: caller upholds `GlobalAlloc::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: ByteCountingAlloc = ByteCountingAlloc;

fn measure_allocs<T>(f: impl FnOnce() -> T) -> (T, AllocStats) {
    // Ensure the global allocator is active on this thread before measuring.
    if THREAD_STATS.get() == AllocStats::default() {
        let layout = Layout::new::<u8>();
        let alloc_fn = std::hint::black_box(std::alloc::alloc as unsafe fn(Layout) -> *mut u8);
        // SAFETY: valid 1-byte layout allocated and freed once.
        unsafe {
            let ptr = alloc_fn(layout);
            if !ptr.is_null() {
                std::alloc::dealloc(ptr, layout);
            }
        }
        assert!(
            THREAD_STATS.get().allocs > 0,
            "ByteCountingAlloc must be installed as #[global_allocator]"
        );
    }

    let before = THREAD_STATS.get();
    let result = f();
    let after = THREAD_STATS.get();
    let delta = AllocStats {
        allocs: after.allocs.wrapping_sub(before.allocs),
        reallocs: after.reallocs.wrapping_sub(before.reallocs),
        frees: after.frees.wrapping_sub(before.frees),
        bytes: after.bytes.wrapping_sub(before.bytes),
    };
    (result, delta)
}

// Serialize CLAP tests that share static probe counters so parallel test threads cannot cross-talk.
static TEST_MUTEX: Mutex<()> = Mutex::new(());

const POLY_MOD_CUTOFF_ID: u32 = 1;

const EMIT_MODE_ORDERED: usize = 0;
const EMIT_MODE_MIXED_OUT_OF_ORDER_PAIR: usize = 1;
const EMIT_MODE_OUT_OF_ORDER_BURST: usize = 2;
const EMIT_MODE_SAME_PARAM_DECREASING_TIME: usize = 3;

struct ProbeMetrics {
    sub_blocks: AtomicUsize,
    total_frames_processed: AtomicUsize,
    max_sub_block_frames: AtomicUsize,
    transport_pos_samples: [AtomicI64; 8],
    total_events: AtomicUsize,
    note_on: AtomicUsize,
    note_off: AtomicUsize,
    choke: AtomicUsize,
    poly_tuning: AtomicUsize,
    poly_mod: AtomicUsize,
    mono_auto: AtomicUsize,
    midi_cc: AtomicUsize,
    out_of_order: AtomicUsize,
    last_cc_timing: AtomicU32,
    cc1_sub_block: AtomicUsize,
    cc1_rel_timing: AtomicU32,
    cc1_observed_gain_bits: AtomicU32,
    note_on_by_key: [AtomicU32; 128],
    note_off_by_key: [AtomicU32; 128],
    // Configured by tests before `process()` to emit output event bursts on the audio thread.
    emit_mode: AtomicUsize,
    emit_output_events: AtomicUsize,
    emit_own_param_every: AtomicUsize,
    own_param_accepted: AtomicUsize,
}

impl ProbeMetrics {
    const fn new() -> Self {
        Self {
            sub_blocks: AtomicUsize::new(0),
            total_frames_processed: AtomicUsize::new(0),
            max_sub_block_frames: AtomicUsize::new(0),
            transport_pos_samples: [const { AtomicI64::new(-1) }; 8],
            total_events: AtomicUsize::new(0),
            note_on: AtomicUsize::new(0),
            note_off: AtomicUsize::new(0),
            choke: AtomicUsize::new(0),
            poly_tuning: AtomicUsize::new(0),
            poly_mod: AtomicUsize::new(0),
            mono_auto: AtomicUsize::new(0),
            midi_cc: AtomicUsize::new(0),
            out_of_order: AtomicUsize::new(0),
            last_cc_timing: AtomicU32::new(0),
            cc1_sub_block: AtomicUsize::new(0),
            cc1_rel_timing: AtomicU32::new(u32::MAX),
            cc1_observed_gain_bits: AtomicU32::new(0),
            note_on_by_key: [const { AtomicU32::new(0) }; 128],
            note_off_by_key: [const { AtomicU32::new(0) }; 128],
            emit_mode: AtomicUsize::new(EMIT_MODE_ORDERED),
            emit_output_events: AtomicUsize::new(0),
            emit_own_param_every: AtomicUsize::new(0),
            own_param_accepted: AtomicUsize::new(0),
        }
    }

    fn reset(&self) {
        self.sub_blocks.store(0, Ordering::Relaxed);
        self.total_frames_processed.store(0, Ordering::Relaxed);
        self.max_sub_block_frames.store(0, Ordering::Relaxed);
        for slot in &self.transport_pos_samples {
            slot.store(-1, Ordering::Relaxed);
        }
        self.total_events.store(0, Ordering::Relaxed);
        self.note_on.store(0, Ordering::Relaxed);
        self.note_off.store(0, Ordering::Relaxed);
        self.choke.store(0, Ordering::Relaxed);
        self.poly_tuning.store(0, Ordering::Relaxed);
        self.poly_mod.store(0, Ordering::Relaxed);
        self.mono_auto.store(0, Ordering::Relaxed);
        self.midi_cc.store(0, Ordering::Relaxed);
        self.out_of_order.store(0, Ordering::Relaxed);
        self.last_cc_timing.store(0, Ordering::Relaxed);
        self.cc1_sub_block.store(0, Ordering::Relaxed);
        self.cc1_rel_timing.store(u32::MAX, Ordering::Relaxed);
        self.cc1_observed_gain_bits.store(0, Ordering::Relaxed);
        for slot in &self.note_on_by_key {
            slot.store(0, Ordering::Relaxed);
        }
        for slot in &self.note_off_by_key {
            slot.store(0, Ordering::Relaxed);
        }
        self.emit_mode.store(EMIT_MODE_ORDERED, Ordering::Relaxed);
        self.emit_output_events.store(0, Ordering::Relaxed);
        self.emit_own_param_every.store(0, Ordering::Relaxed);
        self.own_param_accepted.store(0, Ordering::Relaxed);
    }
}

static PROBE_METRICS: ProbeMetrics = ProbeMetrics::new();

#[derive(Params)]
struct EventRtParams {
    #[id = "gain"]
    gain: FloatParam,
    #[id = "cutoff"]
    cutoff: FloatParam,
}

struct EventRtPlugin {
    params: Arc<EventRtParams>,
}

impl Default for EventRtPlugin {
    fn default() -> Self {
        Self {
            params: Arc::new(EventRtParams {
                gain: FloatParam::new("Gain", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
                cutoff: FloatParam::new(
                    "Cutoff",
                    1000.0,
                    FloatRange::Linear {
                        min: 20.0,
                        max: 20_000.0,
                    },
                )
                .with_poly_modulation_id(POLY_MOD_CUTOFF_ID),
            }),
        }
    }
}

impl Plugin for EventRtPlugin {
    const NAME: &'static str = "EventQueueRtProbe";
    const VENDOR: &'static str = "Tests";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = "1.0.0";
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let sub_block_idx = PROBE_METRICS.sub_blocks.fetch_add(1, Ordering::Relaxed) + 1;
        if sub_block_idx <= PROBE_METRICS.transport_pos_samples.len() {
            PROBE_METRICS.transport_pos_samples[sub_block_idx - 1].store(
                context.transport().pos_samples().unwrap_or(-1),
                Ordering::Relaxed,
            );
        }
        let samples = buffer.samples();
        PROBE_METRICS
            .total_frames_processed
            .fetch_add(samples, Ordering::Relaxed);
        PROBE_METRICS
            .max_sub_block_frames
            .fetch_max(samples, Ordering::Relaxed);
        let mut prev_timing = 0u32;
        while let Some(event) = context.next_event() {
            let timing = event.timing();
            if timing < prev_timing {
                PROBE_METRICS.out_of_order.fetch_add(1, Ordering::Relaxed);
            }
            prev_timing = timing;
            PROBE_METRICS.total_events.fetch_add(1, Ordering::Relaxed);

            match event {
                NoteEvent::NoteOn { note, .. } => {
                    PROBE_METRICS.note_on.fetch_add(1, Ordering::Relaxed);
                    PROBE_METRICS.note_on_by_key[(note & 0x7f) as usize]
                        .fetch_add(1, Ordering::Relaxed);
                }
                NoteEvent::NoteOff { note, .. } => {
                    PROBE_METRICS.note_off.fetch_add(1, Ordering::Relaxed);
                    PROBE_METRICS.note_off_by_key[(note & 0x7f) as usize]
                        .fetch_add(1, Ordering::Relaxed);
                }
                NoteEvent::Choke { .. } => {
                    PROBE_METRICS.choke.fetch_add(1, Ordering::Relaxed);
                }
                NoteEvent::PolyTuning { .. } => {
                    PROBE_METRICS.poly_tuning.fetch_add(1, Ordering::Relaxed);
                }
                NoteEvent::PolyModulation { .. } => {
                    PROBE_METRICS.poly_mod.fetch_add(1, Ordering::Relaxed);
                }
                NoteEvent::MonoAutomation { .. } => {
                    PROBE_METRICS.mono_auto.fetch_add(1, Ordering::Relaxed);
                }
                NoteEvent::MidiCC { timing, cc, .. } => {
                    PROBE_METRICS.midi_cc.fetch_add(1, Ordering::Relaxed);
                    PROBE_METRICS
                        .last_cc_timing
                        .store(timing, Ordering::Relaxed);
                    if cc == 1 {
                        PROBE_METRICS
                            .cc1_sub_block
                            .store(sub_block_idx, Ordering::Relaxed);
                        PROBE_METRICS
                            .cc1_rel_timing
                            .store(timing, Ordering::Relaxed);
                        PROBE_METRICS
                            .cc1_observed_gain_bits
                            .store(self.params.gain.value().to_bits(), Ordering::Relaxed);
                    }
                }
                _ => {}
            }
        }

        let emit_mode = PROBE_METRICS.emit_mode.load(Ordering::Relaxed);
        let emit_count = PROBE_METRICS.emit_output_events.load(Ordering::Relaxed);
        let own_param_every = PROBE_METRICS.emit_own_param_every.load(Ordering::Relaxed);
        match emit_mode {
            EMIT_MODE_MIXED_OUT_OF_ORDER_PAIR => {
                // Emit MIDI at sample 12 FIRST, then an own-parameter change at sample 3 SECOND.
                context.send_event(NoteEvent::NoteOn {
                    timing: 12,
                    voice_id: Some(sub_block_idx as i32),
                    channel: 0,
                    note: 60,
                    velocity: 0.8,
                });
                if context.set_parameter_normalized(self.params.cutoff.as_ptr(), 0.4, 3) {
                    PROBE_METRICS
                        .own_param_accepted
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
            EMIT_MODE_SAME_PARAM_DECREASING_TIME => {
                // Write the same parameter twice with decreasing timestamps: 0.84 at t=12, then
                // 0.92 at t=3. The host must receive 0.92 last so it matches the plugin's final
                // stored value.
                if context.set_parameter_normalized(self.params.cutoff.as_ptr(), 0.84, 12) {
                    PROBE_METRICS
                        .own_param_accepted
                        .fetch_add(1, Ordering::Relaxed);
                }
                if context.set_parameter_normalized(self.params.cutoff.as_ptr(), 0.92, 3) {
                    PROBE_METRICS
                        .own_param_accepted
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
            EMIT_MODE_OUT_OF_ORDER_BURST if emit_count > 0 => {
                let frames = buffer.samples().max(1);
                for i in 0..emit_count {
                    // Deliberately non-monotonic / reverse-modulo timestamps across the block.
                    let timing = ((frames - 1) - (i % frames)) as u32;
                    if i % 8 == 0 {
                        let normalized = ((i % 100) as f32) / 100.0;
                        if context.set_parameter_normalized(
                            self.params.cutoff.as_ptr(),
                            normalized,
                            timing,
                        ) {
                            PROBE_METRICS
                                .own_param_accepted
                                .fetch_add(1, Ordering::Relaxed);
                        }
                    } else {
                        context.send_event(NoteEvent::MidiCC {
                            timing,
                            channel: 0,
                            cc: 74,
                            value: ((i % 128) as f32) / 127.0,
                        });
                    }
                }
            }
            _ if emit_count > 0 => {
                let frames = buffer.samples().max(1);
                for i in 0..emit_count {
                    let timing = ((i * frames) / emit_count).min(frames - 1) as u32;
                    if own_param_every > 0 && i % own_param_every == 0 {
                        let normalized = ((i % 100) as f32) / 100.0;
                        if context.set_parameter_normalized(
                            self.params.gain.as_ptr(),
                            normalized,
                            timing,
                        ) {
                            PROBE_METRICS
                                .own_param_accepted
                                .fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    let ev = match i % 5 {
                        0 => NoteEvent::NoteOn {
                            timing,
                            voice_id: Some(i as i32),
                            channel: 0,
                            note: (36 + (i % 64)) as u8,
                            velocity: 0.75,
                        },
                        1 => NoteEvent::PolyTuning {
                            timing,
                            voice_id: Some((i - 1) as i32),
                            channel: 0,
                            note: (36 + ((i - 1) % 64)) as u8,
                            tuning: 0.25,
                        },
                        2 => NoteEvent::NoteOff {
                            timing,
                            voice_id: Some((i - 2) as i32),
                            channel: 0,
                            note: (36 + ((i - 2) % 64)) as u8,
                            velocity: 0.5,
                        },
                        3 => NoteEvent::VoiceTerminated {
                            timing,
                            voice_id: Some((i - 3) as i32),
                            channel: 0,
                            note: (36 + ((i - 3) % 64)) as u8,
                        },
                        _ => NoteEvent::MidiCC {
                            timing,
                            channel: 0,
                            cc: 74,
                            value: ((i % 128) as f32) / 127.0,
                        },
                    };
                    context.send_event(ev);
                }
            }
            _ => {}
        }

        let gain = self.params.gain.value();
        for mut frame in buffer.iter_samples() {
            for sample in frame.iter_mut() {
                *sample *= gain;
            }
        }

        ProcessStatus::Normal
    }
}

impl ClapPlugin for EventRtPlugin {
    const CLAP_ID: &'static str = "org.example.event-queue-rt-probe";
    const CLAP_DESCRIPTION: Option<&'static str> = None;
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument];
    const CLAP_POLY_MODULATION_CONFIG: Option<PolyModulationConfig> = Some(PolyModulationConfig {
        max_voice_capacity: 64,
        supports_overlapping_voices: true,
    });
}

nih_export_clap!(EventRtPlugin);

struct HostCtx {
    on_audio: AtomicBool,
}

unsafe extern "C" fn tc_is_main(host: *const clap_host) -> bool {
    // SAFETY: `host` and `host_data` live for the lifetime of `RawClapInstance`.
    let ctx = unsafe { &*(*host).host_data.cast::<HostCtx>() };
    !ctx.on_audio.load(Ordering::Relaxed)
}

unsafe extern "C" fn tc_is_audio(host: *const clap_host) -> bool {
    // SAFETY: `host` and `host_data` live for the lifetime of `RawClapInstance`.
    let ctx = unsafe { &*(*host).host_data.cast::<HostCtx>() };
    ctx.on_audio.load(Ordering::Relaxed)
}

static HOST_THREAD_CHECK: clap_host_thread_check = clap_host_thread_check {
    is_main_thread: Some(tc_is_main),
    is_audio_thread: Some(tc_is_audio),
};

unsafe extern "C" fn host_get_extension(_: *const clap_host, id: *const c_char) -> *const c_void {
    // SAFETY: CLAP guarantees NUL-terminated extension identifiers.
    if !id.is_null() && unsafe { CStr::from_ptr(id) } == CLAP_EXT_THREAD_CHECK {
        (&raw const HOST_THREAD_CHECK).cast()
    } else {
        null()
    }
}

unsafe extern "C" fn host_noop(_: *const clap_host) {}

#[repr(C)]
#[derive(Clone, Copy)]
union RawEvent {
    header: clap_event_header,
    param_value: clap_event_param_value,
    param_mod: clap_event_param_mod,
    note: clap_event_note,
    note_expr: clap_event_note_expression,
    midi: clap_event_midi,
    transport: clap_event_transport,
}

impl RawEvent {
    fn time(&self) -> u32 {
        // SAFETY: every union variant begins with `clap_event_header`.
        unsafe { self.header.time }
    }
}

fn param_value_ev(time: u32, param_id: u32, value: f64) -> RawEvent {
    RawEvent {
        param_value: clap_event_param_value {
            header: clap_event_header {
                size: size_of::<clap_event_param_value>() as u32,
                time,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_PARAM_VALUE,
                flags: 0,
            },
            param_id,
            cookie: null_mut(),
            note_id: -1,
            port_index: -1,
            channel: -1,
            key: -1,
            value,
        },
    }
}

fn poly_mod_ev(time: u32, param_id: u32, note_id: i32, amount: f64) -> RawEvent {
    RawEvent {
        param_mod: clap_event_param_mod {
            header: clap_event_header {
                size: size_of::<clap_event_param_mod>() as u32,
                time,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_PARAM_MOD,
                flags: 0,
            },
            param_id,
            cookie: null_mut(),
            note_id,
            port_index: 0,
            channel: 0,
            key: 60,
            amount,
        },
    }
}

fn note_ev(time: u32, type_: u16, note_id: i32, key: i16, velocity: f64) -> RawEvent {
    RawEvent {
        note: clap_event_note {
            header: clap_event_header {
                size: size_of::<clap_event_note>() as u32,
                time,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_,
                flags: 0,
            },
            note_id,
            port_index: 0,
            channel: 0,
            key,
            velocity,
        },
    }
}

fn note_tuning_ev(time: u32, note_id: i32, key: i16, semitones: f64) -> RawEvent {
    RawEvent {
        note_expr: clap_event_note_expression {
            header: clap_event_header {
                size: size_of::<clap_event_note_expression>() as u32,
                time,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_NOTE_EXPRESSION,
                flags: 0,
            },
            expression_id: CLAP_NOTE_EXPRESSION_TUNING,
            note_id,
            port_index: 0,
            channel: 0,
            key,
            value: semitones,
        },
    }
}

fn midi_cc_ev(time: u32, cc: u8, value: u8) -> RawEvent {
    RawEvent {
        midi: clap_event_midi {
            header: clap_event_header {
                size: size_of::<clap_event_midi>() as u32,
                time,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_MIDI,
                flags: 0,
            },
            port_index: 0,
            data: [0xb0, cc & 0x7f, value & 0x7f],
        },
    }
}

fn make_transport(time: u32, seconds: f64, tempo: f64) -> clap_event_transport {
    clap_event_transport {
        header: clap_event_header {
            size: size_of::<clap_event_transport>() as u32,
            time,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            type_: CLAP_EVENT_TRANSPORT,
            flags: 0,
        },
        flags: CLAP_TRANSPORT_IS_PLAYING
            | CLAP_TRANSPORT_HAS_TEMPO
            | CLAP_TRANSPORT_HAS_SECONDS_TIMELINE,
        song_pos_beats: 0,
        song_pos_seconds: (seconds * CLAP_SECTIME_FACTOR as f64).round() as i64,
        tempo,
        tempo_inc: 0.0,
        loop_start_beats: 0,
        loop_end_beats: 0,
        loop_start_seconds: 0,
        loop_end_seconds: 0,
        bar_start: 0,
        bar_number: 0,
        tsig_num: 4,
        tsig_denom: 4,
    }
}

fn transport_ev(time: u32, seconds: f64, tempo: f64) -> RawEvent {
    RawEvent {
        transport: make_transport(time, seconds, tempo),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RecordedOutEvent {
    time: u32,
    type_: u16,
    flags: u32,
    param_id: u32,
    param_value: f64,
}

struct OutEventCollector {
    events: Vec<RecordedOutEvent>,
}

impl OutEventCollector {
    fn with_capacity(cap: usize) -> Self {
        Self {
            events: Vec::with_capacity(cap),
        }
    }

    fn clear(&mut self) {
        self.events.clear();
    }
}

unsafe extern "C" fn ev_list_size(list: *const clap_input_events) -> u32 {
    // SAFETY: `ctx` points to a live `&[RawEvent]` for the duration of the call.
    let slice = unsafe { &*(*list).ctx.cast::<&[RawEvent]>() };
    slice.len() as u32
}

unsafe extern "C" fn ev_list_get(
    list: *const clap_input_events,
    index: u32,
) -> *const clap_event_header {
    // SAFETY: `ctx` points to a live `&[RawEvent]` for the duration of the call.
    let slice = unsafe { &*(*list).ctx.cast::<&[RawEvent]>() };
    slice
        .get(index as usize)
        .map_or(null(), |ev| (&raw const *ev).cast())
}

unsafe extern "C" fn out_try_push(
    list: *const clap_output_events,
    event: *const clap_event_header,
) -> bool {
    if event.is_null() {
        return false;
    }
    // SAFETY: `ctx` points to a live preallocated `OutEventCollector`, and `event` is live.
    let (collector, header) = unsafe { (&mut *(*list).ctx.cast::<OutEventCollector>(), &*event) };
    if collector.events.len() == collector.events.capacity() {
        return false;
    }
    let (param_id, param_value) = if header.space_id == CLAP_CORE_EVENT_SPACE_ID
        && header.type_ == CLAP_EVENT_PARAM_VALUE
        && (header.size as usize) >= size_of::<clap_event_param_value>()
    {
        // SAFETY: verified event space, type, and size above.
        let pv = unsafe { &*event.cast::<clap_event_param_value>() };
        (pv.param_id, pv.value)
    } else {
        (0, f64::NAN)
    };
    collector.events.push(RecordedOutEvent {
        time: header.time,
        type_: header.type_,
        flags: header.flags,
        param_id,
        param_value,
    });
    true
}

struct RawClapInstance {
    plugin: *const clap_plugin,
    _host: Box<clap_host>,
    host_ctx: Box<HostCtx>,
    active: bool,
    started: bool,
}

impl RawClapInstance {
    fn create() -> Self {
        // SAFETY: `clap_entry` is exported in this test binary by `nih_export_clap!`.
        let ok = unsafe { (clap_entry.init.expect("entry.init"))(c"rt_probe.clap".as_ptr()) };
        assert!(ok, "clap_entry.init failed");

        // SAFETY: querying the standard plugin factory from the initialized entry.
        let factory = unsafe {
            (clap_entry.get_factory.expect("get_factory"))(CLAP_PLUGIN_FACTORY_ID.as_ptr())
                .cast::<clap_plugin_factory>()
        };
        assert!(!factory.is_null());

        let host_ctx = Box::new(HostCtx {
            on_audio: AtomicBool::new(false),
        });
        let host = Box::new(clap_host {
            clap_version: CLAP_VERSION,
            host_data: (&raw const *host_ctx).cast_mut().cast(),
            name: c"RTEventHost".as_ptr(),
            vendor: c"Tests".as_ptr(),
            url: c"".as_ptr(),
            version: c"1.0".as_ptr(),
            get_extension: Some(host_get_extension),
            request_restart: Some(host_noop),
            request_process: Some(host_noop),
            request_callback: Some(host_noop),
        });

        // SAFETY: `host` is heap-boxed and lives longer than `plugin`.
        let plugin = unsafe {
            ((*factory).create_plugin.expect("create_plugin"))(
                factory,
                &raw const *host,
                c"org.example.event-queue-rt-probe".as_ptr(),
            )
        };
        assert!(!plugin.is_null());

        // SAFETY: `plugin` was just created.
        assert!(unsafe { ((*plugin).init.expect("plugin.init"))(plugin) });

        Self {
            plugin,
            _host: host,
            host_ctx,
            active: false,
            started: false,
        }
    }

    fn params_ext(&self) -> &clap_plugin_params {
        // SAFETY: standard CLAP params extension queried from a live initialized plugin.
        let ptr = unsafe {
            ((*self.plugin).get_extension.expect("get_extension"))(
                self.plugin,
                CLAP_EXT_PARAMS.as_ptr(),
            )
            .cast::<clap_plugin_params>()
        };
        assert!(!ptr.is_null());
        // SAFETY: vtable lives inside `self.plugin` for at least `&self`.
        unsafe { &*ptr }
    }

    fn param_id(&self, name: &str) -> u32 {
        let ext = self.params_ext();
        // SAFETY: valid plugin pointer.
        let count = unsafe { (ext.count.expect("params.count"))(self.plugin) };
        for i in 0..count {
            // SAFETY: `clap_param_info` is a plain C POD struct where all-zeroes is valid.
            let mut info: clap_param_info = unsafe { std::mem::zeroed() };
            // SAFETY: valid writable `clap_param_info`.
            assert!(unsafe { (ext.get_info.expect("get_info"))(self.plugin, i, &mut info) });
            // SAFETY: NUL-terminated C string written by wrapper.
            let found = unsafe { CStr::from_ptr(info.name.as_ptr()) }
                .to_str()
                .expect("utf8 param name");
            if found == name {
                return info.id;
            }
        }
        panic!("parameter {name:?} not found");
    }

    fn get_value(&self, param_id: u32) -> f64 {
        let ext = self.params_ext();
        let mut value = f64::NAN;
        // SAFETY: valid plugin and writable `value`.
        assert!(unsafe { (ext.get_value.expect("get_value"))(self.plugin, param_id, &mut value) });
        value
    }

    fn activate_and_start(&mut self, max_frames: u32) {
        // SAFETY: calling CLAP lifecycle hooks on the main thread.
        assert!(unsafe {
            ((*self.plugin).activate.expect("activate"))(self.plugin, 48_000.0, 1, max_frames)
        });
        self.active = true;
        // SAFETY: plugin is active.
        assert!(unsafe { ((*self.plugin).start_processing.expect("start"))(self.plugin) });
        self.started = true;
    }

    fn process_block(
        &self,
        in_l: &mut [f32],
        in_r: &mut [f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
        events: &[RawEvent],
        collector: Option<&mut OutEventCollector>,
    ) {
        self.process_block_with_transport(in_l, in_r, out_l, out_r, events, collector, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn process_block_with_transport(
        &self,
        in_l: &mut [f32],
        in_r: &mut [f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
        events: &[RawEvent],
        collector: Option<&mut OutEventCollector>,
        transport: Option<&clap_event_transport>,
    ) {
        let frames = in_l.len() as u32;
        let mut in_ptrs = [in_l.as_mut_ptr(), in_r.as_mut_ptr()];
        let mut out_ptrs = [out_l.as_mut_ptr(), out_r.as_mut_ptr()];
        let audio_in = clap_audio_buffer {
            data32: in_ptrs.as_mut_ptr(),
            data64: null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        };
        let mut audio_out = clap_audio_buffer {
            data32: out_ptrs.as_mut_ptr(),
            data64: null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        };

        let slice_ref: &[RawEvent] = events;
        let in_list = clap_input_events {
            ctx: (&raw const slice_ref).cast_mut().cast(),
            size: Some(ev_list_size),
            get: Some(ev_list_get),
        };
        let mut out_list = clap_output_events {
            ctx: null_mut(),
            try_push: Some(out_try_push),
        };
        let out_events_ptr = match collector {
            Some(c) => {
                c.clear();
                out_list.ctx = (&raw mut *c).cast();
                &raw const out_list
            }
            None => null(),
        };

        let proc_data = clap_process {
            steady_time: 0,
            frames_count: frames,
            transport: transport.map_or(null(), |t| &raw const *t),
            audio_inputs: &raw const audio_in,
            audio_outputs: &raw mut audio_out,
            audio_inputs_count: 1,
            audio_outputs_count: 1,
            in_events: &raw const in_list,
            out_events: out_events_ptr,
        };

        self.host_ctx.on_audio.store(true, Ordering::Relaxed);
        // SAFETY: all pointers in `proc_data` are valid for the duration of `process()`.
        let status = unsafe { ((*self.plugin).process.expect("process"))(self.plugin, &proc_data) };
        self.host_ctx.on_audio.store(false, Ordering::Relaxed);
        assert_ne!(status, CLAP_PROCESS_ERROR);
    }

    fn flush(&self, events: &[RawEvent], collector: &mut OutEventCollector) {
        let ext = self.params_ext();
        collector.clear();
        let slice_ref: &[RawEvent] = events;
        let in_list = clap_input_events {
            ctx: (&raw const slice_ref).cast_mut().cast(),
            size: Some(ev_list_size),
            get: Some(ev_list_get),
        };
        let out_list = clap_output_events {
            ctx: (&raw mut *collector).cast(),
            try_push: Some(out_try_push),
        };
        // SAFETY: `in_list` and `out_list` remain valid for the duration of `flush()`.
        unsafe {
            (ext.flush.expect("flush"))(self.plugin, &raw const in_list, &raw const out_list)
        };
    }
}

impl Drop for RawClapInstance {
    fn drop(&mut self) {
        if self.started {
            // SAFETY: plugin was started.
            unsafe { ((*self.plugin).stop_processing.expect("stop"))(self.plugin) };
        }
        if self.active {
            // SAFETY: plugin was activated.
            unsafe { ((*self.plugin).deactivate.expect("deactivate"))(self.plugin) };
        }
        // SAFETY: destroying the plugin before dropping `_host` and `host_ctx`.
        unsafe { ((*self.plugin).destroy.expect("destroy"))(self.plugin) };
    }
}

/// Build a mixed burst of exactly `count` simultaneous MIDI CC, NoteOn, NoteOff, Choke,
/// poly-mod, and note-tuning events with non-decreasing timestamps in `0..frames`.
fn build_mixed_input_burst(
    count: usize,
    frames: u32,
    cutoff_id: u32,
    same_timestamp: Option<u32>,
) -> (Vec<RawEvent>, usize, usize, usize, usize, usize, usize) {
    let mut events = Vec::with_capacity(count);
    let mut expected_note_on = 0usize;
    let mut expected_note_off = 0usize;
    let mut expected_choke = 0usize;
    let mut expected_poly_tuning = 0usize;
    let mut expected_poly_mod = 0usize;
    let mut expected_midi_cc = 0usize;

    for i in 0..count {
        let time = same_timestamp.unwrap_or_else(|| ((i * frames as usize) / count.max(1)) as u32);
        let key = (36 + (i % 64)) as i16;
        let voice_id = (i % 64) as i32;
        let ev = match i % 6 {
            0 => {
                expected_note_on += 1;
                note_ev(time, CLAP_EVENT_NOTE_ON, voice_id, key, 0.8)
            }
            1 => {
                expected_poly_tuning += 1;
                note_tuning_ev(time, voice_id, key, 0.125)
            }
            2 => {
                expected_poly_mod += 1;
                poly_mod_ev(time, cutoff_id, voice_id, 50.0)
            }
            3 => {
                expected_midi_cc += 1;
                midi_cc_ev(time, 74, (i % 128) as u8)
            }
            4 => {
                expected_note_off += 1;
                note_ev(time, CLAP_EVENT_NOTE_OFF, voice_id, key, 0.5)
            }
            _ => {
                expected_choke += 1;
                note_ev(time, CLAP_EVENT_NOTE_CHOKE, voice_id, key, 0.0)
            }
        };
        events.push(ev);
    }

    (
        events,
        expected_note_on,
        expected_note_off,
        expected_choke,
        expected_poly_tuning,
        expected_poly_mod,
        expected_midi_cc,
    )
}

#[test]
fn negative_control_counting_allocator_detects_heap_activity() {
    let (_guard, stats) = measure_allocs(|| {
        let mut buf: Vec<u8> = Vec::with_capacity(64);
        buf.resize(512, 0xAB);
        std::hint::black_box(&buf);
        drop(buf);
    });
    assert!(stats.allocs > 0, "expected allocs > 0, got {stats:?}");
    assert!(stats.reallocs > 0, "expected reallocs > 0, got {stats:?}");
    assert!(stats.frees > 0, "expected frees > 0, got {stats:?}");
    assert!(stats.bytes >= 512, "expected bytes >= 512, got {stats:?}");
}

#[test]
fn fresh_instance_process_zero_alloc_for_input_event_bursts() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 128;
    let mut in_l = [0.25_f32; FRAMES];
    let mut in_r = [-0.25_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];
    let mut collector = OutEventCollector::with_capacity(64);

    for burst_size in [512usize, 513, 1_025, 4_096, 10_000] {
        // Test BOTH distributed timestamps and all-simultaneous timestamp > 0 (exercises
        // `split_before` lookahead on large same-timestamp bursts).
        for same_ts in [None, Some(16u32)] {
            PROBE_METRICS.reset();
            let mut inst = RawClapInstance::create();
            let cutoff_id = inst.param_id("Cutoff");
            inst.activate_and_start(FRAMES as u32);

            let (events, exp_on, exp_off, exp_choke, exp_tuning, exp_poly_mod, exp_cc) =
                build_mixed_input_burst(burst_size, FRAMES as u32, cutoff_id, same_ts);

            // First ever process() on a fresh, never-warmed CLAP instance.
            let ((), stats) = measure_allocs(|| {
                inst.process_block(
                    &mut in_l,
                    &mut in_r,
                    &mut out_l,
                    &mut out_r,
                    &events,
                    Some(&mut collector),
                );
            });

            assert_eq!(
                stats,
                AllocStats::default(),
                "fresh process() allocated for burst={burst_size}, same_ts={same_ts:?}: {stats:?}"
            );
            assert_eq!(
                PROBE_METRICS.total_events.load(Ordering::Relaxed),
                burst_size,
                "every input event must be delivered without dropping (burst={burst_size})"
            );
            assert_eq!(PROBE_METRICS.note_on.load(Ordering::Relaxed), exp_on);
            assert_eq!(PROBE_METRICS.note_off.load(Ordering::Relaxed), exp_off);
            assert_eq!(PROBE_METRICS.choke.load(Ordering::Relaxed), exp_choke);
            assert_eq!(
                PROBE_METRICS.poly_tuning.load(Ordering::Relaxed),
                exp_tuning
            );
            assert_eq!(PROBE_METRICS.poly_mod.load(Ordering::Relaxed), exp_poly_mod);
            assert_eq!(PROBE_METRICS.midi_cc.load(Ordering::Relaxed), exp_cc);
            assert_eq!(
                PROBE_METRICS.out_of_order.load(Ordering::Relaxed),
                0,
                "input events must remain in non-decreasing timing order"
            );
            assert!(out_l.iter().all(|s| s.is_finite()));
            assert!(out_r.iter().all(|s| s.is_finite()));
        }
    }
}

#[test]
fn fresh_instance_params_flush_zero_alloc_for_input_event_bursts() {
    let _lock = TEST_MUTEX.lock().expect("test lock");
    let mut collector = OutEventCollector::with_capacity(64);

    for burst_size in [512usize, 513, 1_025, 4_096, 10_000] {
        PROBE_METRICS.reset();
        let inst = RawClapInstance::create();
        let gain_id = inst.param_id("Gain");
        let cutoff_id = inst.param_id("Cutoff");

        let (mut events, ..) = build_mixed_input_burst(burst_size, 1, cutoff_id, Some(0));
        // Append valid finite update followed by non-finite injections to verify both paths.
        events.push(param_value_ev(0, gain_id, 0.75));
        events.push(param_value_ev(0, gain_id, f64::NAN));
        events.push(param_value_ev(0, gain_id, f64::INFINITY));

        let ((), stats) = measure_allocs(|| {
            inst.flush(&events, &mut collector);
        });

        assert_eq!(
            stats,
            AllocStats::default(),
            "fresh params.flush() allocated for burst={burst_size}: {stats:?}"
        );
        assert!(
            (inst.get_value(gain_id) - 0.75).abs() < 1e-6,
            "finite param update must land while non-finite updates are rejected"
        );
    }
}

#[test]
fn fresh_instance_process_zero_alloc_for_output_event_bursts() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 128;
    let mut in_l = [0.25_f32; FRAMES];
    let mut in_r = [-0.25_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];

    for burst_size in [512usize, 513, 1_025, 4_096, 10_000] {
        PROBE_METRICS.reset();
        // Also interleave plugin-authored parameter changes every 256 events.
        let own_every = 256usize;
        let expected_own_params = burst_size.div_ceil(own_every);
        PROBE_METRICS
            .emit_output_events
            .store(burst_size, Ordering::Relaxed);
        PROBE_METRICS
            .emit_own_param_every
            .store(own_every, Ordering::Relaxed);

        let mut collector = OutEventCollector::with_capacity(burst_size + expected_own_params + 16);
        let mut inst = RawClapInstance::create();
        inst.activate_and_start(FRAMES as u32);

        // First ever process() on a fresh, never-warmed CLAP instance.
        let ((), stats) = measure_allocs(|| {
            inst.process_block(
                &mut in_l,
                &mut in_r,
                &mut out_l,
                &mut out_r,
                &[],
                Some(&mut collector),
            );
        });

        assert_eq!(
            stats,
            AllocStats::default(),
            "fresh output burst process() allocated for burst={burst_size}: {stats:?}"
        );
        assert_eq!(
            PROBE_METRICS.own_param_accepted.load(Ordering::Relaxed),
            expected_own_params
        );
        assert_eq!(
            collector.events.len(),
            burst_size + expected_own_params,
            "every emitted note and own-param event must reach clap_output_events"
        );

        let mut note_on = 0usize;
        let mut note_off = 0usize;
        let mut note_end = 0usize;
        let mut note_expr = 0usize;
        let mut midi = 0usize;
        let mut param_val = 0usize;
        let mut prev_time = 0u32;
        for ev in &collector.events {
            assert!(
                ev.time >= prev_time,
                "output events must remain in non-decreasing timestamp order"
            );
            prev_time = ev.time;
            match ev.type_ {
                CLAP_EVENT_NOTE_ON => note_on += 1,
                CLAP_EVENT_NOTE_OFF => note_off += 1,
                CLAP_EVENT_NOTE_END => note_end += 1,
                CLAP_EVENT_NOTE_EXPRESSION => note_expr += 1,
                CLAP_EVENT_MIDI => midi += 1,
                CLAP_EVENT_PARAM_VALUE => {
                    assert_ne!(ev.flags & CLAP_EVENT_DONT_RECORD, 0);
                    param_val += 1;
                }
                other => panic!("unexpected output event type {other}"),
            }
        }
        assert_eq!(param_val, expected_own_params);
        assert_eq!(note_on + note_off + note_end + note_expr + midi, burst_size);

        // Also verify null `out_events` never accumulates or allocates.
        let ((), null_stats) = measure_allocs(|| {
            inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &[], None);
        });
        assert_eq!(
            null_stats,
            AllocStats::default(),
            "null out_events process() allocated for burst={burst_size}: {null_stats:?}"
        );
    }
}

#[test]
fn sample_accurate_split_large_burst_preserves_ordering_and_zero_allocs() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 64;
    let mut in_l = [1.0_f32; FRAMES];
    let mut in_r = [1.0_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];
    let mut collector = OutEventCollector::with_capacity(64);

    PROBE_METRICS.reset();
    let mut inst = RawClapInstance::create();
    let gain_id = inst.param_id("Gain");
    let cutoff_id = inst.param_id("Cutoff");
    inst.activate_and_start(FRAMES as u32);

    // Construct a 1,500+ event block split across 3 sub-blocks:
    // - [0..16): 600 notes/CCs/tunings + Gain=0.25 at t=0
    // - [16..40): MidiCC BEFORE Gain=0.50 at t=16 (exercises `split_before`), plus 500 events
    //   and a Cutoff MonoAutomation at t=16 + non-finite Gain=NaN at t=24 (must NOT split or corrupt)
    // - [40..64): Gain=0.75 at t=40 + 400 events ending with NoteOffs for every NoteOn
    let mut events = Vec::with_capacity(1_600);
    events.push(param_value_ev(0, gain_id, 0.25));
    for i in 0..300usize {
        let key = (36 + (i % 64)) as i16;
        events.push(note_ev(
            (i % 16) as u32,
            CLAP_EVENT_NOTE_ON,
            i as i32,
            key,
            0.8,
        ));
        events.push(note_tuning_ev((i % 16) as u32, i as i32, key, 0.1));
    }
    // Same-sample MidiCC preceding PARAM_VALUE at t=16 triggers `split_before`.
    events.push(midi_cc_ev(16, 1, 100));
    events.push(param_value_ev(16, gain_id, 0.50));
    // CLAP float parameters in nih-plug use `[0.0, 1.0]` normalized plain values.
    events.push(param_value_ev(16, cutoff_id, 0.625));
    // Non-finite parameter event at t=24 must be rejected without splitting or corrupting gain.
    events.push(param_value_ev(24, gain_id, f64::NAN));
    for i in 0..500usize {
        events.push(midi_cc_ev((16 + (i % 24)) as u32, 74, (i % 128) as u8));
    }
    events.push(param_value_ev(40, gain_id, 0.75));
    for i in 0..300usize {
        let key = (36 + (i % 64)) as i16;
        events.push(note_ev(
            (40 + (i % 24)) as u32,
            CLAP_EVENT_NOTE_OFF,
            i as i32,
            key,
            0.0,
        ));
    }
    for i in 0..100usize {
        events.push(poly_mod_ev(
            (40 + (i % 24)) as u32,
            cutoff_id,
            i as i32,
            0.125,
        ));
    }

    // Keep events in non-decreasing timestamp order while preserving relative order at equal times.
    events.sort_by_key(RawEvent::time);

    let ((), stats) = measure_allocs(|| {
        inst.process_block(
            &mut in_l,
            &mut in_r,
            &mut out_l,
            &mut out_r,
            &events,
            Some(&mut collector),
        );
    });

    assert_eq!(
        stats,
        AllocStats::default(),
        "sample-accurate split over large burst allocated: {stats:?}"
    );
    assert_eq!(PROBE_METRICS.sub_blocks.load(Ordering::Relaxed), 3);
    assert_eq!(PROBE_METRICS.note_on.load(Ordering::Relaxed), 300);
    assert_eq!(PROBE_METRICS.note_off.load(Ordering::Relaxed), 300);
    assert_eq!(PROBE_METRICS.poly_tuning.load(Ordering::Relaxed), 300);
    assert_eq!(PROBE_METRICS.midi_cc.load(Ordering::Relaxed), 501);
    assert_eq!(PROBE_METRICS.poly_mod.load(Ordering::Relaxed), 100);
    assert_eq!(PROBE_METRICS.mono_auto.load(Ordering::Relaxed), 1);
    assert_eq!(PROBE_METRICS.out_of_order.load(Ordering::Relaxed), 0);

    // Explicitly verify `split_before`: the sentinel CC1 at t=16 preceding Gain=0.50 at t=16
    // MUST arrive in sub-block 2 ([16..40)) at relative timing 0 AFTER Gain=0.50 took effect.
    // Disabling `split_before` would deliver it in sub-block 1 at timing 15 (after clamping to
    // sub-block 1's last sample) with Gain=0.25.
    assert_eq!(
        PROBE_METRICS.cc1_sub_block.load(Ordering::Relaxed),
        2,
        "split_before must defer same-sample CC1 into sub-block 2"
    );
    assert_eq!(
        PROBE_METRICS.cc1_rel_timing.load(Ordering::Relaxed),
        0,
        "deferred CC1 must carry relative timing 0 in sub-block 2"
    );
    let cc1_gain = f32::from_bits(PROBE_METRICS.cc1_observed_gain_bits.load(Ordering::Relaxed));
    assert!(
        (cc1_gain - 0.50).abs() < 1e-6,
        "deferred CC1 must observe updated Gain=0.50, got {cc1_gain}"
    );

    // Every NoteOn key received an exact matching number of NoteOffs.
    for key in 0..128usize {
        assert_eq!(
            PROBE_METRICS.note_on_by_key[key].load(Ordering::Relaxed),
            PROBE_METRICS.note_off_by_key[key].load(Ordering::Relaxed),
            "key {key} NoteOn/NoteOff mismatch"
        );
    }

    // Sample-accurate gain segments: [0..16) == 0.25, [16..40) == 0.50, [40..64) == 0.75.
    for (idx, &sample) in out_l.iter().enumerate() {
        let expected = if idx < 16 {
            0.25
        } else if idx < 40 {
            0.50
        } else {
            0.75
        };
        assert!(
            (sample - expected).abs() < 1e-6,
            "sample {idx}: expected {expected}, got {sample}"
        );
    }
    assert!((inst.get_value(gain_id) - 0.75).abs() < 1e-6);
    assert!((inst.get_value(cutoff_id) - 0.625).abs() < 1e-6);
}

#[test]
fn mixed_out_of_order_send_event_and_own_param_emit_monotonically_across_sub_blocks() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 64;
    let mut in_l = [1.0_f32; FRAMES];
    let mut in_r = [1.0_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];
    let mut collector = OutEventCollector::with_capacity(64);

    PROBE_METRICS.reset();
    PROBE_METRICS
        .emit_mode
        .store(EMIT_MODE_MIXED_OUT_OF_ORDER_PAIR, Ordering::Relaxed);

    let mut inst = RawClapInstance::create();
    let gain_id = inst.param_id("Gain");
    inst.activate_and_start(FRAMES as u32);

    // Split the 64-frame buffer into two 32-sample sub-blocks: [0..32) and [32..64).
    // In each sub-block, the plugin calls `send_event(t=12)` BEFORE
    // `set_parameter_normalized(t=3)`. CLAP output MUST be sorted monotonically: [3, 12, 35, 44].
    let events = [
        param_value_ev(0, gain_id, 0.25),
        param_value_ev(32, gain_id, 0.75),
    ];

    let ((), stats) = measure_allocs(|| {
        inst.process_block(
            &mut in_l,
            &mut in_r,
            &mut out_l,
            &mut out_r,
            &events,
            Some(&mut collector),
        );
    });

    assert_eq!(
        stats,
        AllocStats::default(),
        "mixed out-of-order output allocated: {stats:?}"
    );
    assert_eq!(PROBE_METRICS.sub_blocks.load(Ordering::Relaxed), 2);
    assert_eq!(PROBE_METRICS.own_param_accepted.load(Ordering::Relaxed), 2);

    let emitted_times: Vec<u32> = collector.events.iter().map(|e| e.time).collect();
    assert_eq!(
        emitted_times,
        vec![3, 12, 35, 44],
        "mixed output timestamps must be emitted monotonically"
    );
    let emitted_types: Vec<u16> = collector.events.iter().map(|e| e.type_).collect();
    assert_eq!(
        emitted_types,
        vec![
            CLAP_EVENT_PARAM_VALUE,
            CLAP_EVENT_NOTE_ON,
            CLAP_EVENT_PARAM_VALUE,
            CLAP_EVENT_NOTE_ON,
        ]
    );
}

#[test]
fn mixed_out_of_order_10000_event_burst_zero_alloc_and_monotonic() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 128;
    const BURST: usize = 10_000;
    let mut in_l = [0.25_f32; FRAMES];
    let mut in_r = [-0.25_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];
    let mut collector = OutEventCollector::with_capacity(BURST + 16);

    PROBE_METRICS.reset();
    PROBE_METRICS
        .emit_mode
        .store(EMIT_MODE_OUT_OF_ORDER_BURST, Ordering::Relaxed);
    PROBE_METRICS
        .emit_output_events
        .store(BURST, Ordering::Relaxed);

    let mut inst = RawClapInstance::create();
    let cutoff_id = inst.param_id("Cutoff");
    inst.activate_and_start(FRAMES as u32);

    let ((), stats) = measure_allocs(|| {
        inst.process_block(
            &mut in_l,
            &mut in_r,
            &mut out_l,
            &mut out_r,
            &[],
            Some(&mut collector),
        );
    });

    assert_eq!(
        stats,
        AllocStats::default(),
        "10,000-event out-of-order mixed burst allocated: {stats:?}"
    );
    assert_eq!(collector.events.len(), BURST);
    assert_eq!(
        PROBE_METRICS.own_param_accepted.load(Ordering::Relaxed),
        BURST.div_ceil(8)
    );

    let mut prev_time = 0u32;
    let mut last_host_cutoff = None;
    for (idx, ev) in collector.events.iter().enumerate() {
        assert!(
            ev.time >= prev_time,
            "event {idx} violated CLAP monotonic timestamp order: {} < {prev_time}",
            ev.time
        );
        prev_time = ev.time;
        if ev.type_ == CLAP_EVENT_PARAM_VALUE && ev.param_id == cutoff_id {
            last_host_cutoff = Some(ev.param_value);
        }
    }
    let host_final = last_host_cutoff.expect("at least one Cutoff param event emitted");
    let plugin_final = inst.get_value(cutoff_id);
    assert!(
        (host_final - plugin_final).abs() < 1e-6,
        "host final Cutoff ({host_final}) diverged from plugin value ({plugin_final})"
    );
}

#[test]
fn same_parameter_decreasing_timestamps_preserve_host_plugin_parity() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 64;
    let mut in_l = [0.5_f32; FRAMES];
    let mut in_r = [0.5_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];
    let mut collector = OutEventCollector::with_capacity(16);

    PROBE_METRICS.reset();
    PROBE_METRICS
        .emit_mode
        .store(EMIT_MODE_SAME_PARAM_DECREASING_TIME, Ordering::Relaxed);

    let mut inst = RawClapInstance::create();
    let cutoff_id = inst.param_id("Cutoff");
    inst.activate_and_start(FRAMES as u32);

    let ((), stats) = measure_allocs(|| {
        inst.process_block(
            &mut in_l,
            &mut in_r,
            &mut out_l,
            &mut out_r,
            &[],
            Some(&mut collector),
        );
    });

    assert_eq!(
        stats,
        AllocStats::default(),
        "same-param decreasing timestamp write allocated: {stats:?}"
    );
    assert_eq!(PROBE_METRICS.own_param_accepted.load(Ordering::Relaxed), 2);
    assert_eq!(collector.events.len(), 2);
    assert_eq!(collector.events[0].type_, CLAP_EVENT_PARAM_VALUE);
    assert_eq!(collector.events[1].type_, CLAP_EVENT_PARAM_VALUE);
    assert!(
        collector.events[1].time >= collector.events[0].time,
        "emitted timestamps must be non-decreasing"
    );

    let host_final = collector.events[1].param_value;
    let plugin_final = inst.get_value(cutoff_id);
    assert!(
        (plugin_final - 0.92).abs() < 1e-6,
        "expected plugin Cutoff 0.92, got {plugin_final}"
    );
    assert!(
        (host_final - plugin_final).abs() < 1e-6,
        "host final Cutoff ({host_final}) must match plugin value ({plugin_final})"
    );
}

#[test]
fn mid_block_transport_event_offsets_subsequent_sub_blocks_from_event_time() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 64;
    let mut in_l = [1.0_f32; FRAMES];
    let mut in_r = [1.0_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];
    let mut collector = OutEventCollector::with_capacity(16);

    PROBE_METRICS.reset();
    let mut inst = RawClapInstance::create();
    let gain_id = inst.param_id("Gain");
    inst.activate_and_start(FRAMES as u32);

    // 48 kHz, 64 frames:
    // - Sub-block 1 [0..16): process.transport at 0.0s -> pos_samples == 0
    // - Sub-block 2 [16..32): CLAP_EVENT_TRANSPORT at frame 16 reporting 1.0s -> pos_samples == 48_000
    // - Sub-block 3 [32..64): Gain split at frame 32 -> 16 samples past the frame-16 transport
    //   event -> pos_samples == 48_016 (not 48_032!)
    let initial_transport = make_transport(0, 0.0, 120.0);
    let events = [
        transport_ev(16, 1.0, 120.0),
        param_value_ev(32, gain_id, 0.75),
    ];

    let ((), stats) = measure_allocs(|| {
        inst.process_block_with_transport(
            &mut in_l,
            &mut in_r,
            &mut out_l,
            &mut out_r,
            &events,
            Some(&mut collector),
            Some(&initial_transport),
        );
    });

    assert_eq!(
        stats,
        AllocStats::default(),
        "mid-block transport split allocated: {stats:?}"
    );
    assert_eq!(PROBE_METRICS.sub_blocks.load(Ordering::Relaxed), 3);
    let observed = [
        PROBE_METRICS.transport_pos_samples[0].load(Ordering::Relaxed),
        PROBE_METRICS.transport_pos_samples[1].load(Ordering::Relaxed),
        PROBE_METRICS.transport_pos_samples[2].load(Ordering::Relaxed),
    ];
    assert_eq!(
        observed,
        [0, 48_000, 48_016],
        "transport pos_samples must advance from the latest transport event's sample offset"
    );
}

#[test]
fn lone_mid_block_automation_splits_at_first_event_timestamp() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 64;
    let mut in_l = [1.0_f32; FRAMES];
    let mut in_r = [1.0_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];
    let mut collector = OutEventCollector::with_capacity(16);

    PROBE_METRICS.reset();
    let mut inst = RawClapInstance::create();
    let gain_id = inst.param_id("Gain");
    inst.activate_and_start(FRAMES as u32);

    // Default Gain is 0.5. A lone automation event at t=16 MUST split into [0..16) at 0.5
    // and [16..64) at 0.25.
    let events = [param_value_ev(16, gain_id, 0.25)];
    let ((), stats) = measure_allocs(|| {
        inst.process_block(
            &mut in_l,
            &mut in_r,
            &mut out_l,
            &mut out_r,
            &events,
            Some(&mut collector),
        );
    });

    assert_eq!(
        stats,
        AllocStats::default(),
        "lone mid-block automation allocated: {stats:?}"
    );
    assert_eq!(PROBE_METRICS.sub_blocks.load(Ordering::Relaxed), 2);
    assert_eq!(
        PROBE_METRICS.total_frames_processed.load(Ordering::Relaxed),
        FRAMES
    );
    for (idx, &sample) in out_l.iter().enumerate() {
        let expected = if idx < 16 { 0.5 } else { 0.25 };
        assert!(
            (sample - expected).abs() < 1e-6,
            "sample {idx}: expected {expected}, got {sample}"
        );
    }
    assert!((inst.get_value(gain_id) - 0.25).abs() < 1e-6);
}

#[test]
fn out_of_range_split_timestamp_clamps_without_oversized_slice() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 64;
    let mut in_l = [1.0_f32; FRAMES];
    let mut in_r = [1.0_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];
    let mut collector = OutEventCollector::with_capacity(16);

    PROBE_METRICS.reset();
    let mut inst = RawClapInstance::create();
    let gain_id = inst.param_id("Gain");
    inst.activate_and_start(FRAMES as u32);

    // Out-of-range host timestamps (`t >= frames_count`) must clamp to the last valid sample (63)
    // without ever constructing an oversized audio slice or looping indefinitely.
    let events = [
        param_value_ev(FRAMES as u32, gain_id, 0.25),
        param_value_ev(999, gain_id, 0.75),
        midi_cc_ev(1_000, 74, 127),
    ];

    let ((), stats) = measure_allocs(|| {
        inst.process_block(
            &mut in_l,
            &mut in_r,
            &mut out_l,
            &mut out_r,
            &events,
            Some(&mut collector),
        );
    });

    assert_eq!(
        stats,
        AllocStats::default(),
        "out-of-range split timestamp allocated: {stats:?}"
    );
    assert_eq!(PROBE_METRICS.sub_blocks.load(Ordering::Relaxed), 2);
    assert_eq!(
        PROBE_METRICS.total_frames_processed.load(Ordering::Relaxed),
        FRAMES
    );
    assert!(
        PROBE_METRICS.max_sub_block_frames.load(Ordering::Relaxed) <= FRAMES,
        "sub-block length must never exceed frames_count"
    );
    assert_eq!(PROBE_METRICS.midi_cc.load(Ordering::Relaxed), 1);
    assert_eq!(PROBE_METRICS.last_cc_timing.load(Ordering::Relaxed), 0);
    for (idx, &sample) in out_l.iter().enumerate() {
        let expected = if idx < FRAMES - 1 { 0.5 } else { 0.75 };
        assert!(
            (sample - expected).abs() < 1e-6,
            "sample {idx}: expected {expected}, got {sample}"
        );
    }
    assert!((inst.get_value(gain_id) - 0.75).abs() < 1e-6);
}

#[test]
fn stopped_mid_block_transport_holds_position_across_automation_split() {
    let _lock = TEST_MUTEX.lock().expect("test lock");

    const FRAMES: usize = 64;
    let mut in_l = [1.0_f32; FRAMES];
    let mut in_r = [1.0_f32; FRAMES];
    let mut out_l = [0.0_f32; FRAMES];
    let mut out_r = [0.0_f32; FRAMES];
    let mut collector = OutEventCollector::with_capacity(16);

    PROBE_METRICS.reset();
    let mut inst = RawClapInstance::create();
    let gain_id = inst.param_id("Gain");
    inst.activate_and_start(FRAMES as u32);

    // 48 kHz, 64 frames:
    // - Sub-block 1 [0..16): playing at 0.0s -> pos_samples == 0
    // - Sub-block 2 [16..32): stopped seconds-only transport (no IS_PLAYING, no HAS_TEMPO)
    //   at frame 16 reporting 1.0s -> pos_samples == 48_000
    // - Sub-block 3 [32..64): Gain split at frame 32 while stopped -> MUST hold pos_samples ==
    //   48_000 (not advance to 48_016).
    let initial_transport = make_transport(0, 0.0, 120.0);
    let mut stopped_at_16 = make_transport(16, 1.0, 0.0);
    stopped_at_16.flags = CLAP_TRANSPORT_HAS_SECONDS_TIMELINE;
    let events = [
        RawEvent {
            transport: stopped_at_16,
        },
        param_value_ev(32, gain_id, 0.75),
    ];

    let ((), stats) = measure_allocs(|| {
        inst.process_block_with_transport(
            &mut in_l,
            &mut in_r,
            &mut out_l,
            &mut out_r,
            &events,
            Some(&mut collector),
            Some(&initial_transport),
        );
    });

    assert_eq!(
        stats,
        AllocStats::default(),
        "stopped mid-block transport split allocated: {stats:?}"
    );
    assert_eq!(PROBE_METRICS.sub_blocks.load(Ordering::Relaxed), 3);
    let observed = [
        PROBE_METRICS.transport_pos_samples[0].load(Ordering::Relaxed),
        PROBE_METRICS.transport_pos_samples[1].load(Ordering::Relaxed),
        PROBE_METRICS.transport_pos_samples[2].load(Ordering::Relaxed),
    ];
    assert_eq!(
        observed,
        [0, 48_000, 48_000],
        "stopped transport must hold position across subsequent automation splits"
    );
}
