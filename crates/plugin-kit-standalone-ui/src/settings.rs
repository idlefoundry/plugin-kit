//! Audio and MIDI device choices adapted for standalone editors.
//!
//! Read a [snapshot](plugin_kit_standalone::AppHandle::snapshot), display the
//! [choices] and [summary_lines], then edit a copy of the configuration.
//! Use [crate::Picker] to keep a draft across inventory changes and apply it
//! asynchronously. Hardware access belongs to the runtime.

use plugin_kit_standalone::{Config, DeviceId, Devices, Phase, Snapshot, negotiate};

/// One setting the selector offers, for [`choices`], [`step`] and [`value_label`]. The MIDI
/// inputs are a set rather than a list to step through: see [`toggle_midi_input`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Output,
    OutputChannels,
    Input,
    InputChannels,
    SampleRate,
    BufferSize,
    MidiChannel,
}

impl Setting {
    /// Every setting [`step`] changes, in the order a selector lists them.
    pub const ALL: [Setting; 7] = [
        Setting::Output,
        Setting::OutputChannels,
        Setting::Input,
        Setting::InputChannels,
        Setting::SampleRate,
        Setting::BufferSize,
        Setting::MidiChannel,
    ];

    /// The setting's name, as a selector's row shows it.
    pub fn name(self) -> &'static str {
        match self {
            Setting::Output => "Output",
            Setting::OutputChannels => "Output channels",
            Setting::Input => "Audio input",
            Setting::InputChannels => "Audio input channels",
            Setting::SampleRate => "Sample rate",
            Setting::BufferSize => "Buffer size",
            Setting::MidiChannel => "MIDI channel",
        }
    }
}

/// The buffer sizes always offered, in frames, besides the device's own limits.
pub const BUFFER_SIZES: [u32; 9] = [32, 64, 128, 256, 512, 1024, 2048, 4096, 8192];

/// The output devices to choose from: `None` (the system's default) first, then every device
/// with an output, then the configured one if it is no longer listed (so that it stays visible).
pub fn output_choices(config: &Config, devices: &Devices) -> Vec<Option<DeviceId>> {
    device_choices(&config.output, devices, |id| id.output_channels > 0)
}

/// The audio inputs to choose from: `None` (disabled) first, then every
/// device with an input, then the configured one if it is no longer listed.
pub fn input_choices(config: &Config, devices: &Devices) -> Vec<Option<DeviceId>> {
    device_choices(&config.input, devices, |id| id.input_channels > 0)
}

fn device_choices(
    current: &Option<DeviceId>,
    devices: &Devices,
    keep: impl Fn(&DeviceId) -> bool,
) -> Vec<Option<DeviceId>> {
    let mut choices = vec![None];
    choices.extend(
        devices
            .audio
            .iter()
            .filter(|device| keep(&device.id))
            .map(|device| Some(device.id.clone())),
    );
    if !choices.contains(current) {
        choices.push(current.clone());
    }
    choices
}

/// The output the configuration plays through: the one chosen, else the system's default.
pub fn effective_output<'a>(config: &'a Config, devices: &'a Devices) -> Option<&'a DeviceId> {
    config.output.as_ref().or(devices.default_output.as_ref())
}

/// The channels (zero-based, as [`Config`] keeps them) of the output, or of the input with
/// `input`: every single channel (`[n, n]`, mono) then every adjacent pair (`[n, n + 1]`).
pub fn channel_choices(config: &Config, devices: &Devices, input: bool) -> Vec<[u16; 2]> {
    let channels = if input {
        config.input.as_ref().map_or(0, |id| id.input_channels)
    } else {
        effective_output(config, devices).map_or(0, |id| id.output_channels)
    };
    let mut choices: Vec<_> = (0..channels).map(|channel| [channel, channel]).collect();
    choices.extend((0..channels.saturating_sub(1)).map(|channel| [channel, channel + 1]));
    choices
}

/// The sample rates to choose from, in hertz, ascending: 0 (the output device's default)
/// first, then the rates the output device lists, and the configured rate whatever it is.
pub fn sample_rate_choices(config: &Config, devices: &Devices) -> Vec<u32> {
    let mut rates = vec![0];
    if let Some(device) = output_info(config, devices) {
        rates.extend(device.sample_rates.iter().copied());
    }
    rates.push(config.sample_rate);
    rates.sort_unstable();
    rates.dedup();
    rates
}

/// The buffer sizes to choose from, in frames, ascending: [`BUFFER_SIZES`], the output device's
/// own smallest and largest, and the configured size, all within the host's 16 to 8192.
pub fn buffer_size_choices(config: &Config, devices: &Devices) -> Vec<u32> {
    let mut sizes = BUFFER_SIZES.to_vec();
    if let Some(device) = output_info(config, devices) {
        for capability in &device.output_configs {
            if let Some([minimum, maximum]) = capability.buffer_range {
                sizes.extend([minimum.max(16), maximum.min(8192)]);
            }
        }
    }
    sizes.push(config.buffer_frames);
    sizes.retain(|frames| (16..=8192).contains(frames));
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

/// The MIDI channels to choose from: `None` (all) first, then 1 to 16.
pub fn midi_channel_choices() -> Vec<Option<u8>> {
    std::iter::once(None).chain((1..=16).map(Some)).collect()
}

/// The hardware MIDI input ports the system lists, by name.
pub fn midi_input_choices(devices: &Devices) -> &[String] {
    &devices.midi_inputs
}

fn output_info<'a>(
    config: &Config,
    devices: &'a Devices,
) -> Option<&'a plugin_kit_standalone::DeviceInfo> {
    let id = effective_output(config, devices)?;
    devices.audio.iter().find(|device| device.id == *id)
}

/// A typed menu item. Retain the highlighted item across a device rescan
/// and find it in the new [options] by equality, independent of label or index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Output(Option<DeviceId>),
    OutputChannels([u16; 2]),
    Input(Option<DeviceId>),
    InputChannels([u16; 2]),
    SampleRate(u32),
    BufferSize(u32),
    MidiChannel(Option<u8>),
    Automatic,
    DisableMidi,
    MidiInput(String),
}

impl Choice {
    pub fn label(&self, devices: &Devices) -> String {
        match self {
            Self::Output(id) => output_label(id.as_ref(), devices),
            Self::OutputChannels(pair) | Self::InputChannels(pair) => channels_label(*pair),
            Self::Input(id) => id.as_ref().map_or_else(|| "Disabled".into(), device_label),
            Self::SampleRate(rate) => rate_label(*rate),
            Self::BufferSize(frames) => buffer_label(*frames),
            Self::MidiChannel(channel) => midi_channel_label(*channel),
            Self::Automatic => "Automatic (first available input)".into(),
            Self::DisableMidi => "Disable hardware MIDI inputs".into(),
            Self::MidiInput(name) => name.clone(),
        }
    }

    pub fn selected(&self, config: &Config) -> bool {
        match self {
            Self::Output(id) => id == &config.output,
            Self::OutputChannels(pair) => *pair == config.output_channels,
            Self::Input(id) => id == &config.input,
            Self::InputChannels(pair) => config.input.is_some() && *pair == config.input_channels,
            Self::SampleRate(rate) => *rate == config.sample_rate,
            Self::BufferSize(frames) => *frames == config.buffer_frames,
            Self::MidiChannel(channel) => *channel == config.midi_channel,
            Self::Automatic => config.auto_midi,
            Self::DisableMidi => !config.auto_midi && config.midi_inputs.is_empty(),
            Self::MidiInput(name) => config.midi_inputs.contains(name),
        }
    }

    /// Apply the selected item to a draft. The running configuration supplies
    /// previously resolved ports when switching MIDI back to automatic.
    pub fn choose(self, draft: &mut Config, devices: &Devices, running: &Config) {
        match self {
            Self::Output(id) => select_output(draft, devices, id),
            Self::OutputChannels(pair) => draft.output_channels = pair,
            Self::Input(id) => {
                if draft.input != id {
                    draft.input = id;
                    draft.input_channels = [0, 0];
                }
            }
            Self::InputChannels(pair) => draft.input_channels = pair,
            Self::SampleRate(rate) => draft.sample_rate = rate,
            Self::BufferSize(frames) => draft.buffer_frames = frames,
            Self::MidiChannel(channel) => draft.midi_channel = channel,
            Self::Automatic => *draft = automatic_midi_inputs(draft, running),
            Self::DisableMidi => *draft = disable_midi_inputs(draft),
            Self::MidiInput(name) => *draft = toggle_midi_input(draft, &name),
        }
    }
}

fn current(setting: Setting, config: &Config) -> Choice {
    match setting {
        Setting::Output => Choice::Output(config.output.clone()),
        Setting::OutputChannels => Choice::OutputChannels(config.output_channels),
        Setting::Input => Choice::Input(config.input.clone()),
        Setting::InputChannels => Choice::InputChannels(config.input_channels),
        Setting::SampleRate => Choice::SampleRate(config.sample_rate),
        Setting::BufferSize => Choice::BufferSize(config.buffer_frames),
        Setting::MidiChannel => Choice::MidiChannel(config.midi_channel),
    }
}

/// Typed single-select choices in stepping order.
pub fn options(setting: Setting, config: &Config, devices: &Devices) -> Vec<Choice> {
    match setting {
        Setting::Output => output_choices(config, devices)
            .into_iter()
            .map(Choice::Output)
            .collect(),
        Setting::OutputChannels => channel_choices(config, devices, false)
            .into_iter()
            .map(Choice::OutputChannels)
            .collect(),
        Setting::Input => input_choices(config, devices)
            .into_iter()
            .map(Choice::Input)
            .collect(),
        Setting::InputChannels => channel_choices(config, devices, true)
            .into_iter()
            .map(Choice::InputChannels)
            .collect(),
        Setting::SampleRate => sample_rate_choices(config, devices)
            .into_iter()
            .map(Choice::SampleRate)
            .collect(),
        Setting::BufferSize => buffer_size_choices(config, devices)
            .into_iter()
            .map(Choice::BufferSize)
            .collect(),
        Setting::MidiChannel => midi_channel_choices()
            .into_iter()
            .map(Choice::MidiChannel)
            .collect(),
    }
}

/// The separate multi-select menu of MIDI ports and routing policies.
pub fn midi_options(devices: &Devices) -> Vec<Choice> {
    [Choice::Automatic, Choice::DisableMidi]
        .into_iter()
        .chain(
            midi_input_choices(devices)
                .iter()
                .cloned()
                .map(Choice::MidiInput),
        )
        .collect()
}

/// The labels of [options] in the same order.
pub fn choices(setting: Setting, config: &Config, devices: &Devices) -> Vec<String> {
    options(setting, config, devices)
        .iter()
        .map(|item| item.label(devices))
        .collect()
}

/// The label of the configured value, including a missing device.
pub fn value_label(setting: Setting, config: &Config, devices: &Devices) -> String {
    if setting == Setting::InputChannels && config.input.is_none() {
        return "None".into();
    }
    current(setting, config).label(devices)
}

/// Step forward or backward, wrapping at either end. Selecting a different
/// output resets its channels and disables the external input.
pub fn step(setting: Setting, config: &Config, devices: &Devices, by: i32) -> Config {
    let mut next = config.clone();
    if let Some(item) = stepped(
        &options(setting, config, devices),
        &current(setting, config),
        by,
    ) {
        item.clone().choose(&mut next, devices, config);
    }
    next
}

fn select_output(config: &mut Config, devices: &Devices, output: Option<DeviceId>) {
    if config.output == output {
        return;
    }
    config.output = output;
    config.input = None;
    config.input_channels = [0, 0];
    config.output_channels =
        if effective_output(config, devices).is_some_and(|id| id.output_channels > 1) {
            [0, 1]
        } else {
            [0, 0]
        };
}

/// [`step`] the output device to the next choice.
pub fn next_output_device(config: &Config, devices: &Devices) -> Config {
    step(Setting::Output, config, devices, 1)
}

/// [`step`] the audio input to the next choice.
pub fn next_input_device(config: &Config, devices: &Devices) -> Config {
    step(Setting::Input, config, devices, 1)
}

/// [`step`] the sample rate to the next choice.
pub fn next_sample_rate(config: &Config, devices: &Devices) -> Config {
    step(Setting::SampleRate, config, devices, 1)
}

/// [`step`] the buffer size to the next choice.
pub fn next_buffer_size(config: &Config, devices: &Devices) -> Config {
    step(Setting::BufferSize, config, devices, 1)
}

/// [`step`] the MIDI channel to the next choice.
pub fn next_midi_channel(config: &Config, devices: &Devices) -> Config {
    step(Setting::MidiChannel, config, devices, 1)
}

/// `config` with the MIDI input port `name` taken out of the requested inputs if it is there,
/// else added to them. An explicit choice ends the automatic selection.
pub fn toggle_midi_input(config: &Config, name: &str) -> Config {
    let mut next = config.clone();
    next.auto_midi = false;
    if next.midi_inputs.iter().any(|selected| selected == name) {
        next.midi_inputs.retain(|selected| selected != name);
    } else {
        next.midi_inputs.push(name.to_owned());
    }
    next
}

/// `config` with the MIDI inputs chosen automatically (the first unambiguous port that
/// appears). Turning it back on keeps the ports the automatic choice had picked, when `running`
/// (the configuration the host runs) was automatic, and none otherwise.
pub fn automatic_midi_inputs(config: &Config, running: &Config) -> Config {
    let mut next = config.clone();
    if !next.auto_midi {
        next.auto_midi = true;
        next.midi_inputs = if running.auto_midi {
            running.midi_inputs.clone()
        } else {
            Vec::new()
        };
    }
    next
}

/// `config` with every hardware MIDI input off (the editor's keyboard still plays).
pub fn disable_midi_inputs(config: &Config) -> Config {
    let mut next = config.clone();
    next.auto_midi = false;
    next.midi_inputs.clear();
    next
}

/// Whether the host would accept `config` with these devices: the host's own check
/// ([`negotiate`]), its message when not.
pub fn validate(config: &Config, devices: &Devices) -> Result<(), String> {
    negotiate(config, devices).map(|_| ())
}

/// A text readout of the running settings and their state, one line each, for the selector to
/// show beneath its choices.
pub fn summary_lines(snapshot: &Snapshot) -> Vec<String> {
    let config = &snapshot.config;
    let devices = &snapshot.devices;
    let backend = if devices.backend.is_empty() {
        "no audio system"
    } else {
        devices.backend.as_str()
    };
    let mut lines = vec![
        format!("Audio: {} ({backend})", phase_label(snapshot.phase)),
        format!(
            "Output: {}, {}",
            output_label(config.output.as_ref(), devices),
            channels_label(config.output_channels)
        ),
        match &config.input {
            None => "Audio input: Disabled".into(),
            Some(id) => format!(
                "Audio input: {}, {}",
                device_label(id),
                channels_label(config.input_channels)
            ),
        },
    ];
    lines.push(if snapshot.actual_sample_rate > 0 {
        format!(
            "Sample rate: {} Hz (asked: {})",
            snapshot.actual_sample_rate,
            rate_label(config.sample_rate)
        )
    } else {
        format!("Sample rate: {}", rate_label(config.sample_rate))
    });
    lines.push(match snapshot.buffer_duration_ms() {
        Some(ms) => format!(
            "Buffer: {} frames, {ms:.1} ms (asked: {})",
            snapshot.actual_buffer_frames, config.buffer_frames
        ),
        None => format!("Buffer: {}", buffer_label(config.buffer_frames)),
    });
    let ports = if config.midi_inputs.is_empty() {
        "none".to_owned()
    } else {
        config.midi_inputs.join(", ")
    };
    lines.push(if config.auto_midi {
        format!("MIDI inputs: automatic ({ports})")
    } else {
        format!("MIDI inputs: {ports}")
    });
    lines.push(format!(
        "MIDI channel: {}",
        midi_channel_label(config.midi_channel)
    ));
    if snapshot.xruns > 0 {
        lines.push(format!("Dropouts: {}", snapshot.xruns));
    }
    if !devices.unresponsive.is_empty() {
        lines.push(format!(
            "Not answering: {}",
            devices.unresponsive.join(", ")
        ));
    }
    if let Some(warning) = &snapshot.warning {
        lines.push(format!("Warning: {warning}"));
    }
    if let Some(error) = &snapshot.error {
        lines.push(format!("Error: {error}"));
    }
    lines
}

/// A device's name with its channel counts.
pub fn device_label(id: &DeviceId) -> String {
    format!(
        "{} ({} out / {} in)",
        id.name, id.output_channels, id.input_channels
    )
}

/// An output choice: a device, or the system's default (named when there is one).
pub fn output_label(id: Option<&DeviceId>, devices: &Devices) -> String {
    match (id, &devices.default_output) {
        (Some(id), _) => device_label(id),
        (None, Some(default)) => format!("System default ({})", default.name),
        (None, None) => "System default".into(),
    }
}

/// Zero-based channels as one-based text: "Mono 1", "Stereo 1 / 2".
pub fn channels_label(channels: [u16; 2]) -> String {
    if channels[0] == channels[1] {
        format!("Mono {}", u32::from(channels[0]) + 1)
    } else {
        format!(
            "Stereo {} / {}",
            u32::from(channels[0]) + 1,
            u32::from(channels[1]) + 1
        )
    }
}

/// A sample rate in hertz, 0 the device's default.
pub fn rate_label(rate: u32) -> String {
    if rate == 0 {
        "Device default".into()
    } else {
        format!("{rate} Hz")
    }
}

/// A buffer size in frames.
pub fn buffer_label(frames: u32) -> String {
    format!("{frames} frames")
}

/// A MIDI channel, `None` all of them.
pub fn midi_channel_label(channel: Option<u8>) -> String {
    channel.map_or_else(|| "All".into(), |channel| channel.to_string())
}

/// The host's state in a word.
pub fn phase_label(phase: Phase) -> &'static str {
    match phase {
        Phase::Stopped => "stopped",
        Phase::Starting => "starting",
        Phase::Running => "running",
        Phase::Recovering => "recovering",
        Phase::Error => "error",
    }
}

/// The choice `by` places from `current` in `choices`, wrapping round; from the first when
/// `current` is not among them. `None` when there are no choices.
fn stepped<'a, T: PartialEq>(choices: &'a [T], current: &T, by: i32) -> Option<&'a T> {
    let count = i64::try_from(choices.len()).ok().filter(|&n| n > 0)?;
    let index = choices
        .iter()
        .position(|choice| choice == current)
        .and_then(|i| i64::try_from(i).ok())
        .unwrap_or(0);
    let next = usize::try_from((index + i64::from(by)).rem_euclid(count)).ok()?;
    choices.get(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use plugin_kit_standalone::{DeviceInfo, StreamCapability};

    fn device(name: &str, outputs: u16, inputs: u16, buffers: Option<[u32; 2]>) -> DeviceInfo {
        let capability = |channels| StreamCapability {
            channels,
            min_sample_rate: 44_100,
            max_sample_rate: 96_000,
            buffer_range: buffers,
        };
        DeviceInfo {
            id: DeviceId {
                name: name.into(),
                input_channels: inputs,
                output_channels: outputs,
            },
            input_configs: if inputs > 0 {
                vec![capability(inputs)]
            } else {
                Vec::new()
            },
            output_configs: if outputs > 0 {
                vec![capability(outputs)]
            } else {
                Vec::new()
            },
            sample_rates: if outputs > 0 {
                vec![44_100, 48_000, 96_000]
            } else {
                Vec::new()
            },
            default_sample_rate: 48_000,
        }
    }

    /// A stereo default output, a four-in, eight-out interface and a microphone, with two MIDI
    /// ports.
    fn devices() -> Devices {
        let speakers = device("Speakers", 2, 0, Some([64, 4096]));
        let interface = device("Interface", 8, 4, Some([24, 2048]));
        let microphone = device("Microphone", 0, 1, None);
        Devices {
            backend: "Fake".into(),
            default_output: Some(speakers.id.clone()),
            audio: vec![speakers, interface, microphone],
            default_sample_rate: 48_000,
            midi_inputs: vec!["Keys".into(), "Pads".into()],
            unresponsive: Vec::new(),
        }
    }

    fn id(devices: &Devices, name: &str) -> DeviceId {
        devices
            .audio
            .iter()
            .find(|d| d.id.name == name)
            .map(|d| d.id.clone())
            .expect("a listed device")
    }

    #[test]
    fn output_choices_start_with_the_default_and_skip_inputs_only() {
        let devices = devices();
        let config = Config::initial();
        assert_eq!(
            output_choices(&config, &devices),
            vec![
                None,
                Some(id(&devices, "Speakers")),
                Some(id(&devices, "Interface"))
            ]
        );
        assert_eq!(
            choices(Setting::Output, &config, &devices)[0],
            "System default (Speakers)"
        );
        assert_eq!(
            input_choices(&config, &devices),
            vec![
                None,
                Some(id(&devices, "Interface")),
                Some(id(&devices, "Microphone"))
            ]
        );
    }

    #[test]
    fn a_vanished_device_stays_among_the_choices() {
        let mut devices = devices();
        let mut config = Config::initial();
        config.output = Some(id(&devices, "Interface"));
        devices.audio.retain(|d| d.id.name != "Interface");
        let choices = output_choices(&config, &devices);
        assert_eq!(choices.last(), Some(&config.output));
        assert!(validate(&config, &devices).is_err());
    }

    #[test]
    fn stepping_the_output_wraps_and_resets_its_channels_and_the_input() {
        let devices = devices();
        let mut config = Config::initial();
        config.input = Some(id(&devices, "Microphone"));
        let speakers = next_output_device(&config, &devices);
        assert_eq!(speakers.output, Some(id(&devices, "Speakers")));
        assert_eq!(speakers.output_channels, [0, 1]);
        assert_eq!(speakers.input, None);
        let interface = next_output_device(&speakers, &devices);
        assert_eq!(interface.output, Some(id(&devices, "Interface")));
        let default = next_output_device(&interface, &devices);
        assert_eq!(default.output, None);
        assert_eq!(
            step(Setting::Output, &config, &devices, -1).output,
            Some(id(&devices, "Interface"))
        );
        for config in [&speakers, &interface, &default] {
            assert_eq!(validate(config, &devices), Ok(()));
        }
    }

    #[test]
    fn channels_are_every_mono_channel_then_every_adjacent_pair() {
        let devices = devices();
        let mut config = Config::initial();
        assert_eq!(
            channel_choices(&config, &devices, false),
            vec![[0, 0], [1, 1], [0, 1]]
        );
        assert!(channel_choices(&config, &devices, true).is_empty());
        config.output = Some(id(&devices, "Interface"));
        config.input = Some(id(&devices, "Interface"));
        assert_eq!(channel_choices(&config, &devices, false).len(), 8 + 7);
        assert_eq!(channel_choices(&config, &devices, true).len(), 4 + 3);
        // [0, 1] is the first pair, after the eight mono channels.
        let stepped = step(Setting::OutputChannels, &config, &devices, 1);
        assert_eq!(stepped.output_channels, [1, 2]);
        assert_eq!(channels_label(stepped.output_channels), "Stereo 2 / 3");
        assert_eq!(
            step(Setting::OutputChannels, &config, &devices, -1).output_channels,
            [7, 7]
        );
        assert_eq!(channels_label([2, 2]), "Mono 3");
        assert_eq!(validate(&stepped, &devices), Ok(()));
    }

    #[test]
    fn sample_rates_start_with_the_device_default_and_keep_the_configured_one() {
        let devices = devices();
        let mut config = Config::initial();
        assert_eq!(
            sample_rate_choices(&config, &devices),
            vec![0, 44_100, 48_000, 96_000]
        );
        let config_48 = next_sample_rate(&next_sample_rate(&config, &devices), &devices);
        assert_eq!(config_48.sample_rate, 48_000);
        assert_eq!(
            value_label(Setting::SampleRate, &config_48, &devices),
            "48000 Hz"
        );
        assert_eq!(
            step(Setting::SampleRate, &config, &devices, -1).sample_rate,
            96_000
        );
        config.sample_rate = 22_050;
        assert_eq!(sample_rate_choices(&config, &devices)[1], 22_050);
    }

    #[test]
    fn buffer_sizes_include_the_device_limits_within_the_host_range() {
        let devices = devices();
        let mut config = Config::initial();
        assert_eq!(
            buffer_size_choices(&config, &devices),
            vec![32, 64, 128, 256, 512, 1024, 2048, 4096, 8192]
        );
        assert_eq!(next_buffer_size(&config, &devices).buffer_frames, 512);
        config.output = Some(id(&devices, "Interface"));
        let sizes = buffer_size_choices(&config, &devices);
        assert_eq!(sizes.first(), Some(&24));
        config.buffer_frames = 100;
        assert!(buffer_size_choices(&config, &devices).contains(&100));
        assert!(
            buffer_size_choices(&config, &devices)
                .iter()
                .all(|frames| (16..=8192).contains(frames))
        );
        assert_eq!(
            step(Setting::BufferSize, &config, &devices, 1).buffer_frames,
            128
        );
    }

    #[test]
    fn midi_inputs_toggle_and_return_to_automatic() {
        let devices = devices();
        let running = Config::initial();
        assert_eq!(midi_input_choices(&devices), ["Keys", "Pads"]);
        let keys = toggle_midi_input(&running, "Keys");
        assert!(!keys.auto_midi);
        assert_eq!(keys.midi_inputs, ["Keys"]);
        let both = toggle_midi_input(&keys, "Pads");
        assert_eq!(both.midi_inputs, ["Keys", "Pads"]);
        assert_eq!(toggle_midi_input(&both, "Keys").midi_inputs, ["Pads"]);
        let none = disable_midi_inputs(&both);
        assert!(!none.auto_midi && none.midi_inputs.is_empty());
        let mut auto_running = running.clone();
        auto_running.midi_inputs = vec!["Keys".into()];
        let automatic = automatic_midi_inputs(&none, &auto_running);
        assert!(automatic.auto_midi);
        assert_eq!(automatic.midi_inputs, ["Keys"]);
        assert!(automatic_midi_inputs(&none, &none).midi_inputs.is_empty());
        assert_eq!(validate(&both, &devices), Ok(()));
    }

    #[test]
    fn midi_channel_steps_through_all_then_one_to_sixteen() {
        let devices = devices();
        let config = Config::initial();
        let one = next_midi_channel(&config, &devices);
        assert_eq!(one.midi_channel, Some(1));
        assert_eq!(
            step(Setting::MidiChannel, &config, &devices, -1).midi_channel,
            Some(16)
        );
        assert_eq!(value_label(Setting::MidiChannel, &config, &devices), "All");
        assert_eq!(choices(Setting::MidiChannel, &config, &devices).len(), 17);
    }

    #[test]
    fn no_devices_leave_the_device_settings_alone() {
        let devices = Devices::default();
        let config = Config::initial();
        for setting in [
            Setting::Output,
            Setting::OutputChannels,
            Setting::Input,
            Setting::InputChannels,
            Setting::SampleRate,
        ] {
            let stepped = step(setting, &config, &devices, 1);
            assert_eq!(stepped, config, "{}", setting.name());
        }
        for setting in Setting::ALL {
            assert!(!value_label(setting, &config, &devices).is_empty());
        }
        assert_eq!(
            value_label(Setting::Output, &config, &devices),
            "System default"
        );
        assert!(validate(&config, &devices).is_err());
    }

    #[test]
    fn every_setting_has_as_many_labels_as_choices_and_marks_its_value() {
        let devices = devices();
        let mut config = Config::initial();
        config.input = Some(id(&devices, "Interface"));
        for setting in Setting::ALL {
            let labels = choices(setting, &config, &devices);
            assert!(!labels.is_empty(), "{}", setting.name());
            let label = value_label(setting, &config, &devices);
            assert!(labels.contains(&label), "{}: {label}", setting.name());
        }
    }

    #[test]
    fn menu_selection_follows_the_device_when_the_inventory_changes() {
        let mut devices = devices();
        let mut draft = Config::initial();
        let running = draft.clone();
        let item = options(Setting::Output, &draft, &devices)[2].clone();
        devices.audio.swap(0, 1);
        assert_eq!(options(Setting::Output, &draft, &devices)[1], item);
        item.clone().choose(&mut draft, &devices, &running);
        assert!(item.selected(&draft));
        let midi = midi_options(&devices);
        assert!(midi[0].selected(&draft));
        midi[2].clone().choose(&mut draft, &devices, &running);
        assert!(midi[2].selected(&draft));
        assert!(!midi[0].selected(&draft));
        midi[1].clone().choose(&mut draft, &devices, &running);
        assert!(midi[1].selected(&draft));
    }

    #[test]
    fn device_lost_after_selection_rejects_only_the_submitted_draft() {
        use plugin_kit_standalone::{AppOptions, AudioBlock, AudioProcessor, ProcessConfig, spawn};
        use std::time::{Duration, Instant};

        struct Silent;
        impl AudioProcessor for Silent {
            fn prepare(&mut self, _: ProcessConfig) -> Result<(), String> {
                Ok(())
            }
            fn process(&mut self, block: AudioBlock<'_>) {
                block.left.fill(0.0);
                block.right.fill(0.0);
            }
            fn deactivate(&mut self) {}
        }

        let dir = tempfile::tempdir().expect("temporary session");
        let mut runtime = spawn(
            Box::new(Silent),
            None,
            AppOptions {
                app_id: "org.example.picker".into(),
                state_dir: dir.path().into(),
                device_access: false,
            },
        )
        .expect("runtime");
        runtime.wait_ready(Duration::from_secs(5)).expect("ready");
        let app = runtime.handle();
        // Model an old listing on the UI side. The control thread has no devices.
        let mut stale = app.snapshot();
        stale.devices = devices();
        let mut picker = crate::Picker::new(stale);
        assert_eq!(picker.apply(&app), Ok(false));
        picker.choose(Choice::SampleRate(48_000));
        assert_eq!(picker.apply(&app), Ok(true));
        picker.step(Setting::MidiChannel, 1);
        assert_eq!(picker.apply(&app), Ok(false));
        let deadline = Instant::now() + Duration::from_secs(5);
        while picker.pending() {
            assert!(Instant::now() < deadline, "missing apply receipt");
            picker.poll(&app);
            std::thread::yield_now();
        }
        assert!(picker.error().is_some());
        assert_eq!(picker.draft().midi_channel, Some(1));
        assert_eq!(picker.draft().sample_rate, 48_000);
        assert_eq!(picker.snapshot().config, Config::initial());
        assert!(picker.has_changes());
        assert!(picker.validate().is_err());
        runtime.shutdown().expect("shutdown");
    }

    #[test]
    fn the_summary_reads_the_running_settings() {
        let devices = devices();
        let mut config = Config::initial();
        config.midi_inputs = vec!["Keys".into()];
        let mut snapshot = Snapshot {
            config,
            devices,
            phase: Phase::Running,
            error: None,
            warning: Some("MIDI input 'Pads' is busy.".into()),
            actual_sample_rate: 48_000,
            actual_buffer_frames: 256,
            xruns: 0,
            midi_overflows: 0,
            input_overflows: 0,
            output_frames: 0,
        };
        let lines = summary_lines(&snapshot);
        assert_eq!(
            lines,
            [
                "Audio: running (Fake)",
                "Output: System default (Speakers), Stereo 1 / 2",
                "Audio input: Disabled",
                "Sample rate: 48000 Hz (asked: Device default)",
                "Buffer: 256 frames, 5.3 ms (asked: 256)",
                "MIDI inputs: automatic (Keys)",
                "MIDI channel: All",
                "Warning: MIDI input 'Pads' is busy.",
            ]
        );
        snapshot.phase = Phase::Error;
        snapshot.actual_sample_rate = 0;
        snapshot.xruns = 3;
        snapshot.error = Some("No audio output is available.".into());
        let lines = summary_lines(&snapshot);
        assert!(lines.contains(&"Sample rate: Device default".to_owned()));
        assert!(lines.contains(&"Buffer: 256 frames".to_owned()));
        assert!(lines.contains(&"Dropouts: 3".to_owned()));
        assert_eq!(
            lines.last().map(String::as_str),
            Some("Error: No audio output is available.")
        );
    }
}
