//! Regression tests for non-finite CLAP parameter events and state persistence.
//!
//! Exercises `nih_plug`'s CLAP wrapper directly (via `nih_export_clap!`) across:
//! - All `FloatRange` variants (`Linear`, `Skewed`, `SymmetricalSkewed`, `Reversed`) plus stepped
//!   integer, boolean, and enum parameters.
//! - `CLAP_EVENT_PARAM_VALUE` and `CLAP_EVENT_PARAM_MOD` carrying `NaN`, `+Inf`, `-Inf`, `±1e300`,
//!   and `f64::MAX` (which overflow `f32` to `±Inf`), in both audio `process()` and
//!   stopped/inactive `clap_plugin_params::flush()`.
//! - Saturated modulation (`VALUE 0.75 -> MOD +0.5 -> VALUE 0.875 -> MOD 0 == 0.875`) across
//!   active `process()`, inactive `params.flush()`, and fresh `state.load`.
//! - `ParamSetter::set_parameter()` rejecting non-finite plain floats before range normalization.
//! - `clap_plugin_state::save` (confirming zero `"null"` fields in JSON) -> fresh instance
//!   `clap_plugin_state::load == true` with exact restoration of the last valid finite values.
//! - Strict `0/0/0` real-time heap allocation checks (`CountingAlloc`) across 512, 513, and 1,025
//!   valid events with injected `NaN`/`±Inf` in both `process()` and inactive `params.flush()`.
#![allow(unsafe_code)]

use nih_plug::prelude::*;
use plugin_kit_test::clap_host::clap_sys::{
    audio_buffer::clap_audio_buffer,
    events::{
        CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_MOD, CLAP_EVENT_PARAM_VALUE, clap_event_header,
        clap_event_param_mod, clap_event_param_value, clap_input_events, clap_output_events,
    },
    ext::{
        params::{CLAP_EXT_PARAMS, clap_param_info, clap_plugin_params},
        state::{CLAP_EXT_STATE, clap_plugin_state},
        thread_check::{CLAP_EXT_THREAD_CHECK, clap_host_thread_check},
    },
    factory::plugin_factory::{CLAP_PLUGIN_FACTORY_ID, clap_plugin_factory},
    host::clap_host,
    plugin::clap_plugin,
    process::{CLAP_PROCESS_ERROR, clap_process},
    stream::{clap_istream, clap_ostream},
    version::CLAP_VERSION,
};
use plugin_kit_test::{CountingAlloc, Counts, track};
use std::ffi::{CStr, c_char, c_void};
use std::num::NonZeroU32;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[global_allocator]
static ALLOCATOR: CountingAlloc = CountingAlloc;

const REVERSED_INNER: FloatRange = FloatRange::Linear {
    min: 0.0,
    max: 100.0,
};

#[derive(Debug, PartialEq, Eq, Clone, Copy, Enum)]
enum Mode {
    Clean,
    Warm,
    Drive,
}

#[derive(Params)]
struct GuardParams {
    #[id = "lin"]
    linear: FloatParam,
    #[id = "skew"]
    skewed: FloatParam,
    #[id = "sym"]
    symmetrical: FloatParam,
    #[id = "rev"]
    reversed: FloatParam,
    #[id = "steps"]
    steps: IntParam,
    #[id = "bypass"]
    bypass: BoolParam,
    #[id = "mode"]
    mode: EnumParam<Mode>,
}

struct GuardPlugin {
    params: Arc<GuardParams>,
}

impl Default for GuardPlugin {
    fn default() -> Self {
        Self {
            params: Arc::new(GuardParams {
                linear: FloatParam::new("Linear", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 })
                    .with_smoother(SmoothingStyle::Linear(5.0)),
                skewed: FloatParam::new(
                    "Skewed",
                    1000.0,
                    FloatRange::Skewed {
                        min: 20.0,
                        max: 20_000.0,
                        factor: FloatRange::skew_factor(-2.0),
                    },
                )
                .with_smoother(SmoothingStyle::Logarithmic(5.0)),
                symmetrical: FloatParam::new(
                    "Symmetrical",
                    0.0,
                    FloatRange::SymmetricalSkewed {
                        min: -12.0,
                        max: 12.0,
                        factor: FloatRange::skew_factor(-1.0),
                        center: 0.0,
                    },
                ),
                reversed: FloatParam::new("Reversed", 25.0, FloatRange::Reversed(&REVERSED_INNER)),
                steps: IntParam::new("Steps", 3, IntRange::Linear { min: 0, max: 7 })
                    .with_smoother(SmoothingStyle::Linear(5.0)),
                bypass: BoolParam::new("Bypass", false).make_bypass(),
                mode: EnumParam::new("Mode", Mode::Warm),
            }),
        }
    }
}

impl Plugin for GuardPlugin {
    const NAME: &'static str = "NonFiniteGuardProbe";
    const VENDOR: &'static str = "Tests";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = "1.0.0";
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];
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
        _: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let rev = self.params.reversed.value();
        let sym = self.params.symmetrical.value();
        let finite_guard = (rev * 0.0) + (sym * 0.0);
        for mut frame in buffer.iter_samples() {
            let lin = self.params.linear.smoothed.next();
            let step = self.params.steps.smoothed.next() as f32;
            let skew = self.params.skewed.smoothed.next();
            let check = finite_guard + (skew * 0.0);
            let mut channels = frame.iter_mut();
            if let Some(left) = channels.next() {
                *left = *left * lin + check;
            }
            if let Some(right) = channels.next() {
                *right = *right * step + check;
            }
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for GuardPlugin {
    const CLAP_ID: &'static str = "org.example.nonfinite-guard-probe";
    const CLAP_DESCRIPTION: Option<&'static str> = None;
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect];
}

nih_export_clap!(GuardPlugin);

struct HostCtx {
    on_audio: AtomicBool,
}

unsafe extern "C" fn tc_is_main(host: *const clap_host) -> bool {
    // SAFETY: `host` and `host_data` live for the lifetime of the test harness.
    let ctx = unsafe { &*(*host).host_data.cast::<HostCtx>() };
    !ctx.on_audio.load(Ordering::Relaxed)
}

unsafe extern "C" fn tc_is_audio(host: *const clap_host) -> bool {
    // SAFETY: `host` and `host_data` live for the lifetime of the test harness.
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
union RawEvent {
    value: clap_event_param_value,
    mod_: clap_event_param_mod,
}

fn param_value_ev(time: u32, param_id: u32, value: f64) -> RawEvent {
    RawEvent {
        value: clap_event_param_value {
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

fn param_mod_ev(time: u32, param_id: u32, amount: f64) -> RawEvent {
    RawEvent {
        mod_: clap_event_param_mod {
            header: clap_event_header {
                size: size_of::<clap_event_param_mod>() as u32,
                time,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_PARAM_MOD,
                flags: 0,
            },
            param_id,
            cookie: null_mut(),
            note_id: -1,
            port_index: -1,
            channel: -1,
            key: -1,
            amount,
        },
    }
}

unsafe extern "C" fn ev_list_size(list: *const clap_input_events) -> u32 {
    // SAFETY: `ctx` points to a live `Vec<RawEvent>` for the duration of the CLAP call.
    let events = unsafe { &*(*list).ctx.cast::<Vec<RawEvent>>() };
    events.len() as u32
}

unsafe extern "C" fn ev_list_get(
    list: *const clap_input_events,
    index: u32,
) -> *const clap_event_header {
    // SAFETY: `ctx` points to a live `Vec<RawEvent>` and `index < len`.
    let events = unsafe { &*(*list).ctx.cast::<Vec<RawEvent>>() };
    (&raw const events[index as usize]).cast()
}

unsafe extern "C" fn out_try_push(
    _: *const clap_output_events,
    _: *const clap_event_header,
) -> bool {
    true
}

unsafe extern "C" fn vec_write(
    stream: *const clap_ostream,
    buffer: *const c_void,
    size: u64,
) -> i64 {
    // SAFETY: `ctx` points to a live `Vec<u8>` and `buffer` is valid for `size` bytes.
    let out = unsafe { &mut *(*stream).ctx.cast::<Vec<u8>>() };
    // SAFETY: CLAP guarantees `buffer` holds `size` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), size as usize) };
    out.extend_from_slice(bytes);
    size as i64
}

struct ReadCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

unsafe extern "C" fn slice_read(
    stream: *const clap_istream,
    buffer: *mut c_void,
    size: u64,
) -> i64 {
    // SAFETY: `ctx` points to a live `ReadCursor` for the duration of `state.load`.
    let cursor = unsafe { &mut *(*stream).ctx.cast::<ReadCursor<'_>>() };
    let remaining = cursor.data.len().saturating_sub(cursor.pos);
    let n = remaining.min(size as usize);
    if n > 0 {
        // SAFETY: `buffer` is writable for `size >= n` bytes and does not overlap `cursor.data`.
        unsafe {
            std::ptr::copy_nonoverlapping(
                cursor.data.as_ptr().add(cursor.pos),
                buffer.cast::<u8>(),
                n,
            );
        }
        cursor.pos += n;
    }
    n as i64
}

struct RawClapInstance {
    plugin: *const clap_plugin,
    host_ctx: Box<HostCtx>,
    _host: Box<clap_host>,
    active: bool,
    processing: bool,
}

impl RawClapInstance {
    fn create() -> Self {
        // SAFETY: `clap_entry` is our static CLAP entry exported above.
        assert!(unsafe { (clap_entry.init.expect("init"))(c"guard.clap".as_ptr()) });
        // SAFETY: querying the standard plugin factory from the initialized entry.
        let factory = unsafe {
            (clap_entry.get_factory.expect("factory"))(CLAP_PLUGIN_FACTORY_ID.as_ptr())
                .cast::<clap_plugin_factory>()
                .as_ref()
                .expect("factory ptr")
        };

        let host_ctx = Box::new(HostCtx {
            on_audio: AtomicBool::new(false),
        });
        let host = Box::new(clap_host {
            clap_version: CLAP_VERSION,
            host_data: (&raw const *host_ctx).cast_mut().cast(),
            name: c"guard-host".as_ptr(),
            vendor: c"tests".as_ptr(),
            url: c"".as_ptr(),
            version: c"1".as_ptr(),
            get_extension: Some(host_get_extension),
            request_restart: Some(host_noop),
            request_process: Some(host_noop),
            request_callback: Some(host_noop),
        });

        let id = c"org.example.nonfinite-guard-probe";
        // SAFETY: `host` is heap-pinned and outlives `plugin`.
        let plugin =
            unsafe { (factory.create_plugin.expect("create"))(factory, &*host, id.as_ptr()) };
        assert!(!plugin.is_null());
        // SAFETY: `plugin` was just created and initialized on the main thread.
        assert!(unsafe { ((*plugin).init.expect("init"))(plugin) });

        Self {
            plugin,
            host_ctx,
            _host: host,
            active: false,
            processing: false,
        }
    }

    fn params_ext(&self) -> &clap_plugin_params {
        // SAFETY: initialized plugin returns static params extension table.
        unsafe {
            ((*self.plugin).get_extension.expect("get_ext"))(self.plugin, CLAP_EXT_PARAMS.as_ptr())
                .cast::<clap_plugin_params>()
                .as_ref()
                .expect("params ext")
        }
    }

    fn state_ext(&self) -> &clap_plugin_state {
        // SAFETY: initialized plugin returns static state extension table.
        unsafe {
            ((*self.plugin).get_extension.expect("get_ext"))(self.plugin, CLAP_EXT_STATE.as_ptr())
                .cast::<clap_plugin_state>()
                .as_ref()
                .expect("state ext")
        }
    }

    fn param_ids(&self) -> Vec<(String, u32)> {
        let ext = self.params_ext();
        // SAFETY: calling params extension on the main thread.
        let count = unsafe { (ext.count.expect("count"))(self.plugin) };
        (0..count)
            .map(|i| {
                // SAFETY: `clap_param_info` is a plain C struct.
                let mut info: clap_param_info = unsafe { std::mem::zeroed() };
                // SAFETY: `i < count` and `info` is writable.
                assert!(unsafe { (ext.get_info.expect("get_info"))(self.plugin, i, &mut info) });
                let bytes: Vec<u8> = info
                    .name
                    .iter()
                    .take_while(|&&b| b != 0)
                    .map(|&b| b as u8)
                    .collect();
                (String::from_utf8_lossy(&bytes).into_owned(), info.id)
            })
            .collect()
    }

    fn get_value(&self, id: u32) -> f64 {
        let ext = self.params_ext();
        let mut out = f64::NAN;
        // SAFETY: querying parameter value into writable `out`.
        assert!(unsafe { (ext.get_value.expect("get_value"))(self.plugin, id, &mut out) });
        out
    }

    fn flush(&self, events: &Vec<RawEvent>) {
        let ext = self.params_ext();
        let in_list = clap_input_events {
            ctx: (events as *const Vec<RawEvent>).cast_mut().cast(),
            size: Some(ev_list_size),
            get: Some(ev_list_get),
        };
        let out_list = clap_output_events {
            ctx: null_mut(),
            try_push: Some(out_try_push),
        };
        // SAFETY: `in_list` and `out_list` remain valid for the synchronous `flush` call.
        unsafe { (ext.flush.expect("flush"))(self.plugin, &in_list, &out_list) };
    }

    fn activate_and_start(&mut self, max_frames: u32) {
        // SAFETY: activating an initialized, inactive plugin on the main thread.
        assert!(unsafe {
            ((*self.plugin).activate.expect("activate"))(self.plugin, 48_000.0, 1, max_frames)
        });
        self.active = true;
        self.host_ctx.on_audio.store(true, Ordering::Relaxed);
        // SAFETY: starting audio processing on an active plugin.
        let started = unsafe { ((*self.plugin).start_processing.expect("start"))(self.plugin) };
        self.host_ctx.on_audio.store(false, Ordering::Relaxed);
        assert!(started);
        self.processing = true;
    }

    fn stop_and_deactivate(&mut self) {
        if self.processing {
            self.host_ctx.on_audio.store(true, Ordering::Relaxed);
            // SAFETY: stopping an active processing plugin.
            unsafe { ((*self.plugin).stop_processing.expect("stop"))(self.plugin) };
            self.host_ctx.on_audio.store(false, Ordering::Relaxed);
            self.processing = false;
        }
        if self.active {
            // SAFETY: deactivating a stopped plugin on the main thread.
            unsafe { ((*self.plugin).deactivate.expect("deactivate"))(self.plugin) };
            self.active = false;
        }
    }

    fn process_block(
        &self,
        in_l: &mut [f32],
        in_r: &mut [f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
        events: &Vec<RawEvent>,
    ) {
        let frames = in_l.len() as u32;
        let mut in_ptrs = [in_l.as_mut_ptr(), in_r.as_mut_ptr()];
        let mut out_ptrs = [out_l.as_mut_ptr(), out_r.as_mut_ptr()];
        let in_buf = clap_audio_buffer {
            data32: in_ptrs.as_mut_ptr(),
            data64: null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        };
        let mut out_buf = clap_audio_buffer {
            data32: out_ptrs.as_mut_ptr(),
            data64: null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        };
        let in_list = clap_input_events {
            ctx: (events as *const Vec<RawEvent>).cast_mut().cast(),
            size: Some(ev_list_size),
            get: Some(ev_list_get),
        };
        let out_list = clap_output_events {
            ctx: null_mut(),
            try_push: Some(out_try_push),
        };
        let block = clap_process {
            steady_time: -1,
            frames_count: frames,
            transport: null(),
            audio_inputs: &in_buf,
            audio_outputs: &mut out_buf,
            audio_inputs_count: 1,
            audio_outputs_count: 1,
            in_events: &in_list,
            out_events: &out_list,
        };
        self.host_ctx.on_audio.store(true, Ordering::Relaxed);
        // SAFETY: audio buffers and event lists outlive this synchronous `process` call.
        let status = unsafe { ((*self.plugin).process.expect("process"))(self.plugin, &block) };
        self.host_ctx.on_audio.store(false, Ordering::Relaxed);
        assert_ne!(status, CLAP_PROCESS_ERROR);
    }

    fn save_state(&self) -> Vec<u8> {
        let ext = self.state_ext();
        let mut bytes = Vec::new();
        let stream = clap_ostream {
            ctx: (&raw mut bytes).cast(),
            write: Some(vec_write),
        };
        // SAFETY: `stream` writes into `bytes` synchronously.
        assert!(unsafe { (ext.save.expect("save"))(self.plugin, &stream) });
        bytes
    }

    fn load_state(&self, data: &[u8]) -> bool {
        let ext = self.state_ext();
        let mut cursor = ReadCursor { data, pos: 0 };
        let stream = clap_istream {
            ctx: (&raw mut cursor).cast(),
            read: Some(slice_read),
        };
        // SAFETY: `stream` reads from `data` synchronously.
        unsafe { (ext.load.expect("load"))(self.plugin, &stream) }
    }
}

impl Drop for RawClapInstance {
    fn drop(&mut self) {
        self.stop_and_deactivate();
        // SAFETY: destroying the live plugin once before dropping `_host`.
        unsafe { ((*self.plugin).destroy.expect("destroy"))(self.plugin) };
    }
}

#[test]
fn clap_nonfinite_events_rejected_in_process_and_inactive_flush_with_clean_state_roundtrip() {
    let mut inst = RawClapInstance::create();
    let params = inst.param_ids();
    let id_of = |name: &str| {
        params
            .iter()
            .find(|(n, _)| n == name)
            .expect("param exists")
            .1
    };

    let lin_id = id_of("Linear");
    let skew_id = id_of("Skewed");
    let sym_id = id_of("Symmetrical");
    let rev_id = id_of("Reversed");
    let steps_id = id_of("Steps");
    let bypass_id = id_of("Bypass");
    let mode_id = id_of("Mode");

    // 1) Inactive pre-activate flush: establish known valid values, then inject NaN / ±Inf / f64::MAX
    let seed = vec![
        param_value_ev(0, lin_id, 0.375),
        param_value_ev(0, skew_id, 0.625),
        param_value_ev(0, sym_id, 0.25),
        param_value_ev(0, rev_id, 0.8),
        param_value_ev(0, steps_id, 5.0),
        param_value_ev(0, bypass_id, 1.0),
        param_value_ev(0, mode_id, 2.0),
    ];
    inst.flush(&seed);

    let expected_before: Vec<(u32, f64)> = [
        lin_id, skew_id, sym_id, rev_id, steps_id, bypass_id, mode_id,
    ]
    .into_iter()
    .map(|id| (id, inst.get_value(id)))
    .collect();
    for &(_, val) in &expected_before {
        assert!(val.is_finite());
    }

    let mut bad_events = Vec::new();
    for &id in &[
        lin_id, skew_id, sym_id, rev_id, steps_id, bypass_id, mode_id,
    ] {
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            1e300,
            -1e300,
            f64::MAX,
        ] {
            bad_events.push(param_value_ev(0, id, bad));
            bad_events.push(param_mod_ev(0, id, bad));
        }
    }
    inst.flush(&bad_events);
    for &(id, expected) in &expected_before {
        assert_eq!(inst.get_value(id), expected);
    }

    // 2) Active audio process(): inject NaN / ±Inf / f64::MAX via both PARAM_VALUE and PARAM_MOD
    inst.activate_and_start(64);
    let mut in_l = [0.25_f32; 64];
    let mut in_r = [-0.25_f32; 64];
    let mut out_l = [0.0_f32; 64];
    let mut out_r = [0.0_f32; 64];

    let process_bad = vec![
        param_value_ev(0, lin_id, f64::NAN),
        param_mod_ev(4, lin_id, f64::INFINITY),
        param_value_ev(6, lin_id, 1e300),
        param_mod_ev(7, lin_id, -1e300),
        param_value_ev(8, skew_id, f64::NEG_INFINITY),
        param_mod_ev(12, skew_id, f64::NAN),
        param_value_ev(16, sym_id, f64::INFINITY),
        param_mod_ev(20, sym_id, f64::NEG_INFINITY),
        param_value_ev(24, rev_id, f64::NAN),
        param_mod_ev(28, rev_id, f64::MAX),
        param_value_ev(30, rev_id, -1e300),
        param_value_ev(32, steps_id, f64::NAN),
        param_mod_ev(36, bypass_id, f64::NAN),
        param_value_ev(40, mode_id, f64::INFINITY),
        param_mod_ev(44, mode_id, 1e300),
    ];
    inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &process_bad);
    assert!(out_l.iter().all(|s| s.is_finite()));
    assert!(out_r.iter().all(|s| s.is_finite()));

    for &(id, expected) in &expected_before {
        assert_eq!(inst.get_value(id), expected);
    }

    // Also verify value_to_text / text_to_value reject non-finite inputs
    let ext = inst.params_ext();
    let mut buf = [0 as c_char; 64];
    for bad in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1e300,
        -1e300,
        f64::MAX,
    ] {
        // SAFETY: `buf` is valid for 64 bytes.
        assert!(!unsafe {
            (ext.value_to_text.expect("v2t"))(inst.plugin, lin_id, bad, buf.as_mut_ptr(), 64)
        });
    }
    let mut parsed = 0.0_f64;
    for bad_txt in [c"NaN", c"inf", c"-inf"] {
        // SAFETY: NUL-terminated static C string and writable `parsed`.
        assert!(!unsafe {
            (ext.text_to_value.expect("t2v"))(inst.plugin, lin_id, bad_txt.as_ptr(), &mut parsed)
        });
    }

    // 3) Stopped/inactive flush after deactivate()
    inst.stop_and_deactivate();
    inst.flush(&bad_events);
    for &(id, expected) in &expected_before {
        assert_eq!(inst.get_value(id), expected);
    }

    // 4) state.save must emit 0 "null" fields, and fresh instance state.load must return true
    let saved = inst.save_state();
    assert!(saved.len() > 8);
    let json = std::str::from_utf8(&saved[8..]).expect("utf8 json state");
    assert!(
        !json.contains("null"),
        "serialized state must never contain null: {json}"
    );

    let fresh = RawClapInstance::create();
    assert!(fresh.load_state(&saved));
    for &(id, expected) in &expected_before {
        assert!(
            (fresh.get_value(id) - expected).abs() < 1e-6,
            "param {id} mismatch after state.load"
        );
    }
}

#[test]
fn zero_rt_allocations_across_512_513_and_1025_events_with_nonfinite_injection() {
    let mut inst = RawClapInstance::create();
    let params = inst.param_ids();
    let lin_id = params
        .iter()
        .find(|(n, _)| n == "Linear")
        .expect("linear")
        .1;

    inst.activate_and_start(64);
    let mut in_l = [0.1_f32; 64];
    let mut in_r = [0.1_f32; 64];
    let mut out_l = [0.0_f32; 64];
    let mut out_r = [0.0_f32; 64];

    // Warm up allocator tracking and plugin paths once outside measurement.
    let warm = vec![param_value_ev(0, lin_id, 0.5)];
    inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &warm);

    for valid_count in [512usize, 513, 1_025] {
        // Build mixed valid + non-finite/overflowing PARAM_VALUE & PARAM_MOD list before RT scope.
        let mut events = Vec::with_capacity(valid_count + 9);
        let half = valid_count / 2;
        for i in 0..half {
            let t = (i % 64) as u32;
            let v = (i as f64 / valid_count as f64).clamp(0.0, 1.0);
            events.push(param_value_ev(t, lin_id, v));
        }
        events.push(param_value_ev(32, lin_id, f64::NAN));
        events.push(param_mod_ev(32, lin_id, f64::INFINITY));
        events.push(param_value_ev(32, lin_id, 1e300));
        events.push(param_mod_ev(32, lin_id, -1e300));
        for i in half..valid_count {
            let t = (i % 64) as u32;
            let v = (i as f64 / valid_count as f64).clamp(0.0, 1.0);
            events.push(param_value_ev(t, lin_id, v));
        }
        events.push(param_value_ev(63, lin_id, f64::NEG_INFINITY));
        events.push(param_mod_ev(63, lin_id, f64::NAN));
        events.push(param_value_ev(63, lin_id, f64::MAX));
        events.push(param_value_ev(63, lin_id, -1e300));
        events.push(param_mod_ev(63, lin_id, 1e300));
        events.sort_by_key(|ev| {
            // SAFETY: both union variants start with `clap_event_header`.
            unsafe { ev.value.header.time }
        });

        let expected_last = ((valid_count - 1) as f64 / valid_count as f64) as f32;

        // Measure audio process()
        let ((), proc_counts) = track(|| {
            inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &events);
        });
        assert_eq!(
            proc_counts,
            Counts::default(),
            "process() allocated for {valid_count} valid + non-finite events: {proc_counts:?}"
        );
        assert!(out_l.iter().all(|s| s.is_finite()));
        assert!(out_r.iter().all(|s| s.is_finite()));
        assert!(inst.get_value(lin_id).is_finite());

        // Drain queued GUI tasks on main thread between tests so the bounded task queue stays fresh.
        // SAFETY: `on_main_thread` drains `Wrapper::tasks` on the main thread.
        unsafe { ((*inst.plugin).on_main_thread.expect("on_main_thread"))(inst.plugin) };

        // Measure stopped/inactive params.flush() (events carry time = 0 when inactive)
        let mut flush_events = Vec::with_capacity(valid_count + 9);
        for i in 0..half {
            let v = (i as f64 / valid_count as f64).clamp(0.0, 1.0);
            flush_events.push(param_value_ev(0, lin_id, v));
        }
        flush_events.push(param_value_ev(0, lin_id, f64::NAN));
        flush_events.push(param_mod_ev(0, lin_id, f64::INFINITY));
        flush_events.push(param_value_ev(0, lin_id, 1e300));
        flush_events.push(param_mod_ev(0, lin_id, -1e300));
        for i in half..valid_count {
            let v = (i as f64 / valid_count as f64).clamp(0.0, 1.0);
            flush_events.push(param_value_ev(0, lin_id, v));
        }
        flush_events.push(param_value_ev(0, lin_id, f64::NEG_INFINITY));
        flush_events.push(param_mod_ev(0, lin_id, f64::NAN));
        flush_events.push(param_value_ev(0, lin_id, f64::MAX));
        flush_events.push(param_value_ev(0, lin_id, -1e300));
        flush_events.push(param_mod_ev(0, lin_id, 1e300));

        inst.stop_and_deactivate();
        let ((), flush_counts) = track(|| {
            inst.flush(&flush_events);
        });
        assert_eq!(
            flush_counts,
            Counts::default(),
            "inactive flush() allocated for {valid_count} valid + non-finite events: {flush_counts:?}"
        );
        assert!(inst.get_value(lin_id).is_finite());
        let saved = inst.save_state();
        let json = std::str::from_utf8(&saved[8..]).expect("utf8 json");
        assert!(!json.contains("null"));
        let fresh = RawClapInstance::create();
        assert!(fresh.load_state(&saved));
        // Sanity check that valid events still took effect (last valid finite value landed).
        let final_val = fresh.get_value(lin_id) as f32;
        assert!(
            final_val.is_finite() && (final_val - expected_last).abs() < 0.05,
            "expected finite value near {expected_last}, got {final_val}"
        );

        inst.activate_and_start(64);
    }
}

#[test]
fn saturated_modulation_preserves_valid_automation_in_process_flush_and_state() {
    let mut inst = RawClapInstance::create();
    let params = inst.param_ids();
    let id_of = |name: &str| {
        params
            .iter()
            .find(|(n, _)| n == name)
            .expect("param exists")
            .1
    };

    let lin_id = id_of("Linear");
    let steps_id = id_of("Steps");
    let bypass_id = id_of("Bypass");
    let mode_id = id_of("Mode");

    // 1) Active audio process(): VALUE 0.75 -> MOD +0.5 -> VALUE 0.875 -> MOD 0 == 0.875
    inst.activate_and_start(64);
    let mut in_l = [0.25_f32; 64];
    let mut in_r = [0.25_f32; 64];
    let mut out_l = [0.0_f32; 64];
    let mut out_r = [0.0_f32; 64];

    let mut saturate_and_update = vec![
        param_value_ev(0, lin_id, 0.75),
        param_mod_ev(4, lin_id, 0.5),
        param_value_ev(8, lin_id, 0.875),
        // Same saturation scenario for IntParam (0..=7), BoolParam (0..=1), and EnumParam (0..=2)
        param_value_ev(0, steps_id, 5.0),
        param_mod_ev(4, steps_id, 5.0),
        param_value_ev(8, steps_id, 6.0),
        param_value_ev(0, bypass_id, 0.0),
        param_mod_ev(4, bypass_id, 1.0),
        param_value_ev(8, bypass_id, 1.0),
        param_value_ev(0, mode_id, 1.0),
        param_mod_ev(4, mode_id, 2.0),
        param_value_ev(8, mode_id, 2.0),
    ];
    saturate_and_update.sort_by_key(|ev| {
        // SAFETY: both union variants start with `clap_event_header`.
        unsafe { ev.value.header.time }
    });
    inst.process_block(
        &mut in_l,
        &mut in_r,
        &mut out_l,
        &mut out_r,
        &saturate_and_update,
    );

    // While modulation is still saturated, `get_value` reports the saturated modulated value
    // (1.0, 7.0, 1.0, 2.0), while `state.save` MUST persist the updated unmodulated base values
    // (0.875, 6.0, 1.0, 2.0), not the stale pre-update values!
    assert!((inst.get_value(lin_id) - 1.0).abs() < 1e-6);
    assert!((inst.get_value(steps_id) - 7.0).abs() < 1e-6);
    assert!((inst.get_value(bypass_id) - 1.0).abs() < 1e-6);
    assert!((inst.get_value(mode_id) - 2.0).abs() < 1e-6);

    let saved_while_mod = inst.save_state();
    let fresh_while_mod = RawClapInstance::create();
    assert!(fresh_while_mod.load_state(&saved_while_mod));
    assert!((fresh_while_mod.get_value(lin_id) - 0.875).abs() < 1e-6);
    assert!((fresh_while_mod.get_value(steps_id) - 6.0).abs() < 1e-6);
    assert!((fresh_while_mod.get_value(bypass_id) - 1.0).abs() < 1e-6);
    assert!((fresh_while_mod.get_value(mode_id) - 2.0).abs() < 1e-6);

    // Clear modulation back to 0.0 during active process()
    let clear_mod = vec![
        param_mod_ev(0, lin_id, 0.0),
        param_mod_ev(0, steps_id, 0.0),
        param_mod_ev(0, bypass_id, 0.0),
        param_mod_ev(0, mode_id, 0.0),
    ];
    inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &clear_mod);
    assert!((inst.get_value(lin_id) - 0.875).abs() < 1e-6);
    assert!((inst.get_value(steps_id) - 6.0).abs() < 1e-6);
    assert!((inst.get_value(bypass_id) - 1.0).abs() < 1e-6);
    assert!((inst.get_value(mode_id) - 2.0).abs() < 1e-6);

    // 2) Stopped/inactive params.flush(): VALUE 0.75 -> MOD +0.5 -> VALUE 0.875 -> MOD 0 == 0.875
    inst.stop_and_deactivate();
    let flush_seq = vec![
        param_value_ev(0, lin_id, 0.75),
        param_mod_ev(0, lin_id, 0.5),
        param_value_ev(0, lin_id, 0.875),
        param_mod_ev(0, lin_id, 0.0),
        param_value_ev(0, steps_id, 4.0),
        param_mod_ev(0, steps_id, 6.0),
        param_value_ev(0, steps_id, 5.0),
        param_mod_ev(0, steps_id, 0.0),
        param_value_ev(0, bypass_id, 0.0),
        param_mod_ev(0, bypass_id, 1.0),
        param_value_ev(0, bypass_id, 1.0),
        param_mod_ev(0, bypass_id, 0.0),
        param_value_ev(0, mode_id, 0.0),
        param_mod_ev(0, mode_id, 2.0),
        param_value_ev(0, mode_id, 1.0),
        param_mod_ev(0, mode_id, 0.0),
    ];
    inst.flush(&flush_seq);
    assert!((inst.get_value(lin_id) - 0.875).abs() < 1e-6);
    assert!((inst.get_value(steps_id) - 5.0).abs() < 1e-6);
    assert!((inst.get_value(bypass_id) - 1.0).abs() < 1e-6);
    assert!((inst.get_value(mode_id) - 1.0).abs() < 1e-6);

    let saved_after_flush = inst.save_state();
    let fresh_after_flush = RawClapInstance::create();
    assert!(fresh_after_flush.load_state(&saved_after_flush));
    assert!((fresh_after_flush.get_value(lin_id) - 0.875).abs() < 1e-6);
    assert!((fresh_after_flush.get_value(steps_id) - 5.0).abs() < 1e-6);
    assert!((fresh_after_flush.get_value(bypass_id) - 1.0).abs() < 1e-6);
    assert!((fresh_after_flush.get_value(mode_id) - 1.0).abs() < 1e-6);
}

#[test]
fn param_setter_rejects_nonfinite_plain_values_preserving_prior_value() {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU32, AtomicUsize};

    struct RecordingGuiContext {
        calls: AtomicUsize,
        last_normalized: AtomicU32,
    }

    impl GuiContext for RecordingGuiContext {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Clap
        }

        fn request_resize(&self) -> bool {
            false
        }

        unsafe fn raw_begin_set_parameter(&self, _param: ParamPtr) {}

        unsafe fn raw_set_parameter_normalized(&self, _param: ParamPtr, normalized: f32) {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.last_normalized
                .store(normalized.to_bits(), Ordering::Relaxed);
        }

        unsafe fn raw_end_set_parameter(&self, _param: ParamPtr) {}

        fn get_state(&self) -> PluginState {
            PluginState {
                version: String::new(),
                params: BTreeMap::new(),
                fields: BTreeMap::new(),
            }
        }

        fn set_state(&self, _state: PluginState) {}
    }

    let cases: [(&str, FloatParam, f32, f32); 4] = [
        (
            "linear",
            FloatParam::new("Linear", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
            0.375,
            0.625,
        ),
        (
            "skewed",
            FloatParam::new(
                "Skewed",
                1000.0,
                FloatRange::Skewed {
                    min: 20.0,
                    max: 20_000.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            ),
            440.0,
            2_500.0,
        ),
        (
            "symmetrical",
            FloatParam::new(
                "Symmetrical",
                0.0,
                FloatRange::SymmetricalSkewed {
                    min: -12.0,
                    max: 12.0,
                    factor: FloatRange::skew_factor(-1.0),
                    center: 0.0,
                },
            ),
            -3.5,
            6.25,
        ),
        (
            "reversed",
            FloatParam::new("Reversed", 25.0, FloatRange::Reversed(&REVERSED_INNER)),
            37.5,
            62.5,
        ),
    ];

    for (label, param, initial, updated) in cases {
        let ctx = RecordingGuiContext {
            calls: AtomicUsize::new(0),
            last_normalized: AtomicU32::new(f32::NAN.to_bits()),
        };
        let setter = ParamSetter::new(&ctx);

        let expected_initial_norm = param.preview_normalized(initial);
        let expected_updated_norm = param.preview_normalized(updated);

        setter.begin_set_parameter(&param);
        setter.set_parameter(&param, initial);
        assert_eq!(ctx.calls.load(Ordering::Relaxed), 1);
        assert!(
            (f32::from_bits(ctx.last_normalized.load(Ordering::Relaxed)) - expected_initial_norm)
                .abs()
                < 1e-6,
            "{label}: initial normalized mismatch"
        );

        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            setter.set_parameter(&param, bad);
            setter.set_parameter_normalized(&param, bad);
            assert!(
                (f32::from_bits(ctx.last_normalized.load(Ordering::Relaxed))
                    - expected_initial_norm)
                    .abs()
                    < 1e-6,
                "{label}: non-finite {bad} corrupted last normalized value"
            );
        }
        assert_eq!(
            ctx.calls.load(Ordering::Relaxed),
            1,
            "{label}: non-finite values must not invoke raw_set_parameter_normalized"
        );

        setter.set_parameter(&param, updated);
        assert_eq!(ctx.calls.load(Ordering::Relaxed), 2);
        assert!(
            (f32::from_bits(ctx.last_normalized.load(Ordering::Relaxed)) - expected_updated_norm)
                .abs()
                < 1e-6,
            "{label}: finite update {updated} normalized mismatch"
        );
        setter.end_set_parameter(&param);
    }
}

#[test]
fn saturated_modulation_does_not_restart_unchanged_smoothing_target_at_48khz_5ms() {
    const SAMPLES_5MS: usize = 240;

    let find_ids = |inst: &RawClapInstance| {
        let params = inst.param_ids();
        let lin_id = params
            .iter()
            .find(|(n, _)| n == "Linear")
            .expect("Linear")
            .1;
        let steps_id = params.iter().find(|(n, _)| n == "Steps").expect("Steps").1;
        (lin_id, steps_id)
    };

    // 1) Unmodulated Float reaches exact 1.0 at sample 240 (48 kHz / 5 ms).
    {
        let mut inst = RawClapInstance::create();
        let (lin_id, _) = find_ids(&inst);
        inst.activate_and_start(SAMPLES_5MS as u32);
        let mut in_l = [1.0_f32; SAMPLES_5MS];
        let mut in_r = [1.0_f32; SAMPLES_5MS];
        let mut out_l = [0.0_f32; SAMPLES_5MS];
        let mut out_r = [0.0_f32; SAMPLES_5MS];
        let events = vec![param_value_ev(0, lin_id, 1.0)];
        inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &events);
        assert!(out_l[SAMPLES_5MS - 2] < 1.0);
        assert_eq!(out_l[SAMPLES_5MS - 1], 1.0);
    }

    // 2a) Saturated Float with one base update mid-ramp reaches exact 1.0 at sample 240
    //     and persists base 0.875 after MOD 0 and fresh state.load.
    {
        let mut inst = RawClapInstance::create();
        let (lin_id, _) = find_ids(&inst);
        inst.activate_and_start(SAMPLES_5MS as u32);
        let mut in_l = [1.0_f32; SAMPLES_5MS];
        let mut in_r = [1.0_f32; SAMPLES_5MS];
        let mut out_l = [0.0_f32; SAMPLES_5MS];
        let mut out_r = [0.0_f32; SAMPLES_5MS];
        let events = vec![
            param_value_ev(0, lin_id, 0.75),
            param_mod_ev(0, lin_id, 0.5),
            param_value_ev(120, lin_id, 0.875),
        ];
        inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &events);
        assert!(out_l[SAMPLES_5MS - 2] < 1.0);
        assert_eq!(out_l[SAMPLES_5MS - 1], 1.0);

        // Clear modulation and verify persisted 0.875 both live and across fresh state.load.
        let clear = vec![param_mod_ev(0, lin_id, 0.0)];
        inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &clear);
        assert!((inst.get_value(lin_id) - 0.875).abs() < 1e-6);
        assert_eq!(out_l[SAMPLES_5MS - 1], 0.875);

        let saved = inst.save_state();
        let fresh = RawClapInstance::create();
        assert!(fresh.load_state(&saved));
        assert!((fresh.get_value(lin_id) - 0.875).abs() < 1e-6);
    }

    // 2b) Saturated Float with repeated base updates mid-ramp + post-convergence reaches exact 1.0
    //     at sample 240 and persists base 0.875 after MOD 0 and fresh state.load.
    {
        let mut inst = RawClapInstance::create();
        let (lin_id, _) = find_ids(&inst);
        inst.activate_and_start(SAMPLES_5MS as u32);
        let mut in_l = [1.0_f32; SAMPLES_5MS];
        let mut in_r = [1.0_f32; SAMPLES_5MS];
        let mut out_l = [0.0_f32; SAMPLES_5MS];
        let mut out_r = [0.0_f32; SAMPLES_5MS];
        let events = vec![
            param_value_ev(0, lin_id, 0.75),
            param_mod_ev(0, lin_id, 0.5),
            param_value_ev(40, lin_id, 0.80),
            param_value_ev(80, lin_id, 0.85),
            param_value_ev(120, lin_id, 0.90),
            param_value_ev(160, lin_id, 0.82),
            param_value_ev(200, lin_id, 0.875),
        ];
        inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &events);
        assert!(out_l[SAMPLES_5MS - 2] < 1.0);
        assert_eq!(out_l[SAMPLES_5MS - 1], 1.0);

        // Post-convergence base updates while saturated must keep output pinned at exact 1.0.
        let post_updates = vec![
            param_value_ev(0, lin_id, 0.92),
            param_value_ev(60, lin_id, 0.875),
        ];
        inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &post_updates);
        assert!(out_l.iter().all(|&s| s == 1.0));

        let clear = vec![param_mod_ev(0, lin_id, 0.0)];
        inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &clear);
        assert!((inst.get_value(lin_id) - 0.875).abs() < 1e-6);
        assert_eq!(out_l[SAMPLES_5MS - 1], 0.875);

        let saved = inst.save_state();
        let fresh = RawClapInstance::create();
        assert!(fresh.load_state(&saved));
        assert!((fresh.get_value(lin_id) - 0.875).abs() < 1e-6);
    }

    // 3) Saturated Int (0..=7, default 3) with repeated base updates reaches exact 7 at sample 240
    //    and persists base 6 after MOD 0 and fresh state.load.
    {
        let mut inst = RawClapInstance::create();
        let (_, steps_id) = find_ids(&inst);
        inst.activate_and_start(SAMPLES_5MS as u32);
        let mut in_l = [1.0_f32; SAMPLES_5MS];
        let mut in_r = [1.0_f32; SAMPLES_5MS];
        let mut out_l = [0.0_f32; SAMPLES_5MS];
        let mut out_r = [0.0_f32; SAMPLES_5MS];
        let events = vec![
            param_value_ev(0, steps_id, 5.0),
            param_mod_ev(0, steps_id, 5.0),
            param_value_ev(40, steps_id, 6.0),
            param_value_ev(80, steps_id, 5.0),
            param_value_ev(120, steps_id, 7.0),
            param_value_ev(160, steps_id, 6.0),
        ];
        inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &events);
        assert_eq!(out_r[SAMPLES_5MS - 1], 7.0);

        let post_updates = vec![
            param_value_ev(0, steps_id, 5.0),
            param_value_ev(60, steps_id, 6.0),
        ];
        inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &post_updates);
        assert!(out_r.iter().all(|&s| s == 7.0));

        let clear = vec![param_mod_ev(0, steps_id, 0.0)];
        inst.process_block(&mut in_l, &mut in_r, &mut out_l, &mut out_r, &clear);
        assert!((inst.get_value(steps_id) - 6.0).abs() < 1e-6);
        assert_eq!(out_r[SAMPLES_5MS - 1], 6.0);

        let saved = inst.save_state();
        let fresh = RawClapInstance::create();
        assert!(fresh.load_state(&saved));
        assert!((fresh.get_value(steps_id) - 6.0).abs() < 1e-6);
    }
}
