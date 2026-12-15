use super::*;
use crate::prelude::{Buffer, ClapFeature, FloatParam, FloatRange, Param};
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::version::CLAP_VERSION;

struct Level(FloatParam);

// SAFETY: the pointer refers to a parameter owned by this Params instance.
unsafe impl Params for Level {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
        vec![("level".into(), self.0.as_ptr(), String::new())]
    }
}

struct Probe(Arc<Level>);

impl Default for Probe {
    fn default() -> Self {
        Self(Arc::new(Level(FloatParam::new(
            "Level",
            0.0,
            FloatRange::Linear { min: 0.0, max: 1.0 },
        ))))
    }
}

impl Plugin for Probe {
    const NAME: &'static str = "automation timing test";
    const VENDOR: &'static str = "test";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = "0";
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_output_channels: NonZeroU32::new(1),
        ..AudioIOLayout::const_default()
    }];
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.0.clone()
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _: &mut AuxiliaryBuffers,
        _: &mut impl crate::prelude::ProcessContext<Self>,
    ) -> ProcessStatus {
        buffer.as_slice()[0].fill(self.0 .0.value());
        ProcessStatus::Normal
    }
}

impl ClapPlugin for Probe {
    const CLAP_ID: &'static str = "com.idlefoundry.automation-timing-test";
    const CLAP_DESCRIPTION: Option<&'static str> = None;
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[];
}

unsafe extern "C" fn no_extensions(_: *const clap_host, _: *const c_char) -> *const c_void {
    std::ptr::null()
}

unsafe extern "C" fn request(_: *const clap_host) {}

unsafe extern "C" fn size(events: *const clap_input_events) -> u32 {
    // SAFETY: render installs a live Vec of parameter events as the context.
    unsafe { (&*(*events).ctx.cast::<Vec<clap_event_param_value>>()).len() as u32 }
}

unsafe extern "C" fn get(events: *const clap_input_events, index: u32) -> *const clap_event_header {
    // SAFETY: the queue and its events are borrowed for the duration of process().
    let events = unsafe { &*(*events).ctx.cast::<Vec<clap_event_param_value>>() };
    events
        .get(index as usize)
        .map_or(std::ptr::null(), |event| &event.header)
}

fn render(changes: &[(u32, f64)]) -> [f32; 8] {
    let host = clap_host {
        clap_version: CLAP_VERSION,
        host_data: std::ptr::null_mut(),
        name: c"test host".as_ptr(),
        vendor: c"test".as_ptr(),
        url: c"".as_ptr(),
        version: c"0".as_ptr(),
        get_extension: Some(no_extensions),
        request_restart: Some(request),
        request_process: Some(request),
        request_callback: Some(request),
    };
    let events: Vec<_> = changes
        .iter()
        .map(|&(time, value)| clap_event_param_value {
            header: clap_event_header {
                size: mem::size_of::<clap_event_param_value>() as u32,
                time,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_PARAM_VALUE,
                flags: 0,
            },
            param_id: hash_param_id("level"),
            cookie: std::ptr::null_mut(),
            note_id: -1,
            port_index: -1,
            channel: -1,
            key: -1,
            value,
        })
        .collect();
    let queue = clap_input_events {
        ctx: (&events as *const Vec<clap_event_param_value>)
            .cast_mut()
            .cast(),
        size: Some(size),
        get: Some(get),
    };
    let mut output = [f32::NAN; 8];
    let mut channels = [output.as_mut_ptr()];
    let mut audio = clap_audio_buffer {
        data32: channels.as_mut_ptr(),
        data64: std::ptr::null_mut(),
        channel_count: 1,
        latency: 0,
        constant_mask: 0,
    };
    let process = clap_process {
        steady_time: -1,
        frames_count: output.len() as u32,
        transport: std::ptr::null(),
        audio_inputs: std::ptr::null(),
        audio_outputs: &mut audio,
        audio_inputs_count: 0,
        audio_outputs_count: 1,
        in_events: &queue,
        out_events: std::ptr::null(),
    };
    // SAFETY: host, events and audio storage outlive all CLAP calls. The fixture owns
    // the wrapper and calls the CLAP lifecycle and process entry points in order.
    unsafe {
        let wrapper = Wrapper::<Probe>::new(&host);
        let plugin = { &*wrapper.clap_plugin.borrow() as *const clap_plugin };
        assert!(Wrapper::<Probe>::init(plugin));
        assert!(Wrapper::<Probe>::activate(plugin, 48_000.0, 1, 8));
        assert!(Wrapper::<Probe>::start_processing(plugin));
        assert_ne!(
            Wrapper::<Probe>::process(plugin, &process),
            CLAP_PROCESS_ERROR
        );
        Wrapper::<Probe>::stop_processing(plugin);
        Wrapper::<Probe>::deactivate(plugin);
    }
    output
}

#[test]
fn a_late_first_parameter_event_preserves_the_earlier_samples() {
    assert_eq!(
        render(&[(3, 1.0)]),
        [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0]
    );
    assert_eq!(
        render(&[(3, 0.25), (3, 0.5), (5, 1.0)]),
        [0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0]
    );
    assert_eq!(
        render(&[(0, 0.5), (5, 1.0)]),
        [0.5, 0.5, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0]
    );
}
