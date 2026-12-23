//! Continuous (or discrete, with a step size) floating point parameters.

use atomic_float::AtomicF32;
use std::fmt::{Debug, Display};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use super::internals::ParamPtr;
use super::range::FloatRange;
use super::smoothing::{Smoother, SmoothingStyle};
use super::{Param, ParamFlags, ParamMut};

/// A floating point parameter that's stored unnormalized. The range is used for the normalization
/// process.
pub struct FloatParam {
    /// The field's current plain value, after monophonic modulation has been applied.
    value: AtomicF32,
    /// The field's current value normalized to the `[0, 1]` range.
    normalized_value: AtomicF32,
    /// The field's plain, unnormalized value before any monophonic automation coming from the host
    /// has been applied. This will always be the same as `value` for VST3 plugins.
    unmodulated_value: AtomicF32,
    /// The field's value normalized to the `[0, 1]` range before any monophonic automation coming
    /// from the host has been applied. This will always be the same as `value` for VST3 plugins.
    unmodulated_normalized_value: AtomicF32,
    /// A value in `[-1, 1]` indicating the amount of modulation applied to
    /// `unmodulated_normalized_`. This needs to be stored separately since the normalized values are
    /// clamped, and this value persists after new automation events.
    modulation_offset: AtomicF32,
    /// The field's default plain, unnormalized value.
    default: f32,
    /// An optional smoother that will automatically interpolate between the new automation values
    /// set by the host.
    pub smoothed: Smoother<f32>,

    /// Flags to control the parameter's behavior. See [`ParamFlags`].
    flags: ParamFlags,
    /// Optional callback for listening to value changes. The argument passed to this function is
    /// the parameter's new **plain** value. This should not do anything expensive as it may be
    /// called multiple times in rapid succession.
    ///
    /// To use this, you'll probably want to store an `Arc<Atomic*>` alongside the parameter in the
    /// parameters struct, move a clone of that `Arc` into this closure, and then modify that.
    ///
    /// TODO: We probably also want to pass the old value to this function.
    value_changed: Option<Arc<dyn Fn(f32) + Send + Sync>>,

    /// The distribution of the parameter's values.
    range: FloatRange,
    /// The distance between discrete steps in this parameter. Mostly useful for quantizing GUI
    /// input. If this is set and if [`value_to_string`][Self::value_to_string] is not set, then
    /// this is also used when formatting the parameter. This must be a positive, nonzero number.
    step_size: Option<f32>,
    /// The parameter's human readable display name.
    name: String,
    /// The parameter value's unit, added after [`value_to_string`][Self::value_to_string] if that
    /// is set. NIH-plug will not automatically add a space before the unit.
    unit: &'static str,
    /// If this parameter has been marked as polyphonically modulatable, then this will be a unique
    /// integer identifying the parameter. Because this value is determined by the plugin itself,
    /// the plugin can easily map
    /// [`NoteEvent::PolyModulation`][crate::prelude::NoteEvent::PolyModulation] events to the
    /// correct parameter by pattern matching on a constant.
    poly_modulation_id: Option<u32>,
    /// Optional custom conversion function from a plain **unnormalized** value to a string.
    value_to_string: Option<Arc<dyn Fn(f32) -> String + Send + Sync>>,
    /// Optional custom conversion function from a string to a plain **unnormalized** value. If the
    /// string cannot be parsed, then this should return a `None`. If this happens while the
    /// parameter is being updated then the update will be canceled.
    ///
    /// The input string may or may not contain the unit, so you will need to be able to handle
    /// that.
    string_to_value: Option<Arc<dyn Fn(&str) -> Option<f32> + Send + Sync>>,
}

impl Display for FloatParam {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.value_to_string, &self.step_size) {
            (Some(func), _) => write!(f, "{}{}", func(self.value()), self.unit),
            (None, Some(step_size)) => {
                let num_digits = decimals_from_step_size(*step_size);
                write!(f, "{:.num_digits$}{}", self.value(), self.unit)
            }
            _ => write!(f, "{}{}", self.value(), self.unit),
        }
    }
}

impl Debug for FloatParam {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // This uses the above `Display` instance to show the value
        if self.modulated_plain_value() != self.unmodulated_plain_value() {
            write!(f, "{}: {} (modulated)", &self.name, &self)
        } else {
            write!(f, "{}: {}", &self.name, &self)
        }
    }
}

// `Params` can not be implemented outside of NIH-plug itself because `ParamPtr` is also closed
impl super::Sealed for FloatParam {}

impl Param for FloatParam {
    type Plain = f32;

    fn name(&self) -> &str {
        &self.name
    }

    fn unit(&self) -> &'static str {
        self.unit
    }

    fn poly_modulation_id(&self) -> Option<u32> {
        self.poly_modulation_id
    }

    #[inline]
    fn modulated_plain_value(&self) -> Self::Plain {
        self.value.load(Ordering::Relaxed)
    }

    #[inline]
    fn modulated_normalized_value(&self) -> f32 {
        self.normalized_value.load(Ordering::Relaxed)
    }

    #[inline]
    fn unmodulated_plain_value(&self) -> Self::Plain {
        self.unmodulated_value.load(Ordering::Relaxed)
    }

    #[inline]
    fn unmodulated_normalized_value(&self) -> f32 {
        self.unmodulated_normalized_value.load(Ordering::Relaxed)
    }

    #[inline]
    fn default_plain_value(&self) -> Self::Plain {
        self.default
    }

    fn step_count(&self) -> Option<usize> {
        None
    }

    fn previous_step(&self, from: Self::Plain, finer: bool) -> Self::Plain {
        self.range.previous_step(from, self.step_size, finer)
    }

    fn next_step(&self, from: Self::Plain, finer: bool) -> Self::Plain {
        self.range.next_step(from, self.step_size, finer)
    }

    fn normalized_value_to_string(&self, normalized: f32, include_unit: bool) -> String {
        let value = self.preview_plain(normalized);
        match (&self.value_to_string, &self.step_size, include_unit) {
            (Some(f), _, true) => format!("{}{}", f(value), self.unit),
            (Some(f), _, false) => f(value),
            (None, Some(step_size), true) => {
                let num_digits = decimals_from_step_size(*step_size);
                format!("{:.num_digits$}{}", value, self.unit)
            }
            (None, Some(step_size), false) => {
                let num_digits = decimals_from_step_size(*step_size);
                format!("{value:.num_digits$}")
            }
            (None, None, true) => format!("{}{}", value, self.unit),
            (None, None, false) => format!("{value}"),
        }
    }

    fn string_to_normalized_value(&self, string: &str) -> Option<f32> {
        let value = match &self.string_to_value {
            Some(f) => f(string.trim()),
            // In the CLAP wrapper the unit will be included, so make sure to handle that
            None => string.trim().trim_end_matches(self.unit).parse().ok(),
        }?;
        if !value.is_finite() {
            return None;
        }

        Some(self.preview_normalized(value))
    }

    #[inline]
    fn preview_normalized(&self, plain: Self::Plain) -> f32 {
        self.range.normalize(plain)
    }

    #[inline]
    fn preview_normalized_checked(&self, plain: Self::Plain) -> Option<f32> {
        if !plain.is_finite() {
            return None;
        }
        Some(self.range.normalize(plain))
    }

    #[inline]
    fn preview_plain(&self, normalized: f32) -> Self::Plain {
        let value = self.range.unnormalize(normalized);
        match &self.step_size {
            Some(step_size) => self.range.snap_to_step(value, *step_size as Self::Plain),
            None => value,
        }
    }

    fn flags(&self) -> ParamFlags {
        self.flags
    }

    fn as_ptr(&self) -> ParamPtr {
        ParamPtr::FloatParam(self as *const _ as *mut _)
    }
}

impl ParamMut for FloatParam {
    fn set_plain_value(&self, plain: Self::Plain) -> bool {
        if !plain.is_finite() {
            return false;
        }

        let unmodulated_value = plain;
        let unmodulated_normalized_value = self.preview_normalized(plain);

        let modulation_offset = self.modulation_offset.load(Ordering::Relaxed);
        let (value, normalized_value) = if modulation_offset == 0.0 {
            (unmodulated_value, unmodulated_normalized_value)
        } else {
            let normalized_value =
                (unmodulated_normalized_value + modulation_offset).clamp(0.0, 1.0);

            (self.preview_plain(normalized_value), normalized_value)
        };

        let old_unmodulated_value = self
            .unmodulated_value
            .swap(unmodulated_value, Ordering::Relaxed);
        let unmodulated_changed = unmodulated_value != old_unmodulated_value;
        if unmodulated_changed {
            self.unmodulated_normalized_value
                .store(unmodulated_normalized_value, Ordering::Relaxed);
        }

        // REAPER spams automation events with the same value. This prevents callbacks from firing
        // multiple times. This can be problematic when they're used to trigger expensive
        // computations when a parameter changes.
        let old_value = self.value.swap(value, Ordering::Relaxed);
        let old_normalized_value = self
            .normalized_value
            .swap(normalized_value, Ordering::Relaxed);
        if value != old_value {
            if let Some(f) = &self.value_changed {
                f(value);
            }

            true
        } else {
            unmodulated_changed || normalized_value != old_normalized_value
        }
    }

    fn set_normalized_value(&self, normalized: f32) -> bool {
        if !normalized.is_finite() {
            return false;
        }

        // NOTE: The double conversion here is to make sure the state is reproducible. State is
        //       saved and restored using plain values, and the new normalized value will be
        //       different from `normalized`. This is not necessary for the modulation as these
        //       values are never shown to the host.
        self.set_plain_value(self.preview_plain(normalized))
    }

    fn modulate_value(&self, modulation_offset: f32) -> bool {
        if !modulation_offset.is_finite() {
            return false;
        }

        self.modulation_offset
            .store(modulation_offset, Ordering::Relaxed);

        // TODO: This renormalizes this value, which is not necessary
        self.set_plain_value(self.unmodulated_plain_value())
    }

    fn update_smoother(&self, sample_rate: f32, reset: bool) {
        let target = self.modulated_plain_value();
        if reset {
            self.smoothed.reset(target);
        } else if self.smoothed.target() != target {
            self.smoothed.set_target(sample_rate, target);
        }
    }
}

impl FloatParam {
    /// Build a new [`FloatParam`]. Use the other associated functions to modify the behavior of the
    /// parameter.
    pub fn new(name: impl Into<String>, default: f32, range: FloatRange) -> Self {
        range.assert_validity();

        Self {
            value: AtomicF32::new(default),
            normalized_value: AtomicF32::new(range.normalize(default)),
            unmodulated_value: AtomicF32::new(default),
            unmodulated_normalized_value: AtomicF32::new(range.normalize(default)),
            modulation_offset: AtomicF32::new(0.0),
            default,
            smoothed: Smoother::none(),

            flags: ParamFlags::default(),
            value_changed: None,

            range,
            step_size: None,
            name: name.into(),
            unit: "",
            poly_modulation_id: None,
            value_to_string: None,
            string_to_value: None,
        }
    }

    /// The field's current plain value, after monophonic modulation has been applied. Equivalent to
    /// calling `param.plain_value()`.
    #[inline]
    pub fn value(&self) -> f32 {
        self.modulated_plain_value()
    }

    /// The range of valid plain values for this parameter.
    #[inline]
    pub fn range(&self) -> FloatRange {
        self.range
    }

    /// Enable polyphonic modulation for this parameter. The ID is used to uniquely identify this
    /// parameter in [`NoteEvent::PolyModulation`][crate::prelude::NoteEvent::PolyModulation]
    /// events, and must thus be unique between _all_ polyphonically modulatable parameters. See the
    /// event's documentation on how to use polyphonic modulation. Also consider configuring the
    /// [`ClapPlugin::CLAP_POLY_MODULATION_CONFIG`][crate::prelude::ClapPlugin::CLAP_POLY_MODULATION_CONFIG]
    /// constant when enabling this.
    ///
    /// # Important
    ///
    /// After enabling polyphonic modulation, the plugin **must** start sending
    /// [`NoteEvent::VoiceTerminated`][crate::prelude::NoteEvent::VoiceTerminated] events to the
    /// host when a voice has fully ended. This allows the host to reuse its modulation resources.
    pub fn with_poly_modulation_id(mut self, id: u32) -> Self {
        self.poly_modulation_id = Some(id);
        self
    }

    /// Set up a smoother that can gradually interpolate changes made to this parameter, preventing
    /// clicks and zipper noises.
    pub fn with_smoother(mut self, style: SmoothingStyle) -> Self {
        // Logarithmic smoothing will cause problems if the range goes through zero since then you
        // end up multiplying by zero
        let goes_through_zero = match (&style, &self.range) {
            (
                SmoothingStyle::Logarithmic(_),
                FloatRange::Linear { min, max }
                | FloatRange::Skewed { min, max, .. }
                | FloatRange::SymmetricalSkewed { min, max, .. },
            ) => *min == 0.0 || *max == 0.0 || min.signum() != max.signum(),
            _ => false,
        };
        nih_debug_assert!(
            !goes_through_zero,
            "Logarithmic smoothing does not work with ranges that go through zero"
        );

        self.smoothed = Smoother::new(style);
        self
    }

    /// Run a callback whenever this parameter's value changes. The argument passed to this function
    /// is the parameter's new value. This should not do anything expensive as it may be called
    /// multiple times in rapid succession, and it can be run from both the GUI and the audio
    /// thread.
    pub fn with_callback(mut self, callback: Arc<dyn Fn(f32) + Send + Sync>) -> Self {
        self.value_changed = Some(callback);
        self
    }

    /// Display a unit when rendering this parameter to a string. Appended after the
    /// [`value_to_string`][Self::with_value_to_string()] function if that is also set. NIH-plug
    /// will not automatically add a space before the unit.
    pub fn with_unit(mut self, unit: &'static str) -> Self {
        self.unit = unit;
        self
    }

    /// Set the distance between steps of a [`FloatParam`]. Mostly useful for quantizing GUI input. If
    /// this is set and a [`value_to_string`][Self::with_value_to_string()] function is not set,
    /// then this is also used when formatting the parameter. This must be a positive, nonzero
    /// number.
    pub fn with_step_size(mut self, step_size: f32) -> Self {
        self.step_size = Some(step_size);
        self
    }

    /// Use a custom conversion function to convert the plain, unnormalized value to a
    /// string.
    pub fn with_value_to_string(
        mut self,
        callback: Arc<dyn Fn(f32) -> String + Send + Sync>,
    ) -> Self {
        self.value_to_string = Some(callback);
        self
    }

    /// Use a custom conversion function to convert from a string to a plain, unnormalized
    /// value. If the string cannot be parsed, then this should return a `None`. If this
    /// happens while the parameter is being updated then the update will be canceled.
    ///
    /// The input string may or may not contain the unit, so you will need to be able to handle
    /// that.
    pub fn with_string_to_value(
        mut self,
        callback: Arc<dyn Fn(&str) -> Option<f32> + Send + Sync>,
    ) -> Self {
        self.string_to_value = Some(callback);
        self
    }

    /// Mark the parameter as non-automatable. This means that the parameter cannot be changed from
    /// an automation lane. The parameter can however still be manually changed by the user from
    /// either the plugin's own GUI or from the host's generic UI.
    pub fn non_automatable(mut self) -> Self {
        self.flags.insert(ParamFlags::NON_AUTOMATABLE);
        self
    }

    /// Hide the parameter in the host's generic UI for this plugin. This also implies
    /// `NON_AUTOMATABLE`. Setting this does not prevent you from changing the parameter in the
    /// plugin's editor GUI.
    pub fn hide(mut self) -> Self {
        self.flags.insert(ParamFlags::HIDDEN);
        self
    }

    /// Don't show this parameter when generating a generic UI for the plugin using one of
    /// NIH-plug's generic UI widgets.
    pub fn hide_in_generic_ui(mut self) -> Self {
        self.flags.insert(ParamFlags::HIDE_IN_GENERIC_UI);
        self
    }
}

/// Calculate how many decimals to round to when displaying a floating point value with a specific
/// step size. We'll perform some rounding to ignore spurious extra precision caused by the floating
/// point quantization.
fn decimals_from_step_size(step_size: f32) -> usize {
    const SCALE: f32 = 1_000_000.0; // 10.0f32.powi(f32::DIGITS as i32)
    let step_size = (step_size * SCALE).round() / SCALE;

    let mut num_digits = 0;
    for decimals in 0..f32::DIGITS as i32 {
        if step_size * 10.0f32.powi(decimals) >= 1.0 {
            num_digits = decimals;
            break;
        }
    }

    num_digits as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    #[test]
    fn non_finite_updates_are_rejected_and_preserve_last_valid_value() {
        let callback_calls = Arc::new(AtomicUsize::new(0));
        let callback_calls_clone = callback_calls.clone();
        let param = FloatParam::new(
            "Level",
            12.5,
            FloatRange::Linear {
                min: 10.0,
                max: 20.0,
            },
        )
        .with_callback(Arc::new(move |value| {
            assert!(value.is_finite());
            callback_calls_clone.fetch_add(1, AtomicOrdering::Relaxed);
        }));

        assert!(param.set_normalized_value(0.75));
        assert_eq!(param.unmodulated_plain_value(), 17.5);
        assert_eq!(param.modulated_plain_value(), 17.5);
        assert_eq!(param.unmodulated_normalized_value(), 0.75);
        assert_eq!(param.modulated_normalized_value(), 0.75);
        assert_eq!(callback_calls.load(AtomicOrdering::Relaxed), 1);

        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(!param.set_plain_value(bad));
            assert!(!param.set_normalized_value(bad));
            assert!(!param.modulate_value(bad));
            assert_eq!(param.unmodulated_plain_value(), 17.5);
            assert_eq!(param.modulated_plain_value(), 17.5);
            assert_eq!(param.unmodulated_normalized_value(), 0.75);
            assert_eq!(param.modulated_normalized_value(), 0.75);
        }

        assert_eq!(callback_calls.load(AtomicOrdering::Relaxed), 1);

        for bad_text in ["NaN", "nan", "inf", "-inf", "Infinity", "-Infinity"] {
            assert_eq!(param.string_to_normalized_value(bad_text), None);
        }
    }

    #[test]
    fn saturated_modulation_preserves_unmodulated_automation_updates() {
        let param = FloatParam::new("Gain", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 });

        assert!(param.set_normalized_value(0.75));
        assert!(param.modulate_value(0.5));
        assert_eq!(param.modulated_plain_value(), 1.0);
        assert_eq!(param.unmodulated_plain_value(), 0.75);

        // Effective modulated value stays saturated at 1.0, but the unmodulated base must update.
        assert!(param.set_normalized_value(0.875));
        assert_eq!(param.modulated_plain_value(), 1.0);
        assert_eq!(param.unmodulated_plain_value(), 0.875);
        assert_eq!(param.unmodulated_normalized_value(), 0.875);

        assert!(param.modulate_value(0.0));
        assert_eq!(param.modulated_plain_value(), 0.875);
        assert_eq!(param.unmodulated_plain_value(), 0.875);
    }

    #[test]
    fn saturated_modulation_does_not_restart_unchanged_float_smoother_target() {
        const SR: f32 = 48_000.0;
        const SAMPLES_5MS: usize = 240;

        // 1) Unmodulated baseline: 0.5 -> 1.0 reaches exact 1.0 on sample 240.
        let unmod = FloatParam::new("Gain", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 })
            .with_smoother(SmoothingStyle::Linear(5.0));
        unmod.update_smoother(SR, true);
        assert!(unmod.set_normalized_value(1.0));
        unmod.update_smoother(SR, false);
        for _ in 0..(SAMPLES_5MS - 2) {
            unmod.smoothed.next();
        }
        assert!(unmod.smoothed.next() < 1.0);
        assert_eq!(unmod.smoothed.next(), 1.0);
        assert!(!unmod.smoothed.is_smoothing());

        // 2) Saturated modulation with a single base update mid-ramp:
        //    VALUE 0.75 -> MOD +0.5 -> VALUE 0.875 at sample 120 must still hit 1.0 at sample 240.
        let single = FloatParam::new("Gain", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 })
            .with_smoother(SmoothingStyle::Linear(5.0));
        single.update_smoother(SR, true);
        assert!(single.set_normalized_value(0.75));
        single.update_smoother(SR, false);
        assert!(single.modulate_value(0.5));
        single.update_smoother(SR, false);

        for _ in 0..120 {
            single.smoothed.next();
        }
        assert!(single.set_normalized_value(0.875));
        single.update_smoother(SR, false);
        assert_eq!(single.smoothed.steps_left(), 120);

        for _ in 120..(SAMPLES_5MS - 1) {
            assert!(single.smoothed.next() < 1.0);
        }
        assert_eq!(single.smoothed.next(), 1.0);
        assert!(!single.smoothed.is_smoothing());

        // Clearing modulation drops to persisted unmodulated base 0.875.
        assert!(single.modulate_value(0.0));
        single.update_smoother(SR, false);
        assert_eq!(single.modulated_plain_value(), 0.875);
        assert_eq!(single.unmodulated_plain_value(), 0.875);
        for _ in 0..(SAMPLES_5MS - 1) {
            single.smoothed.next();
        }
        assert_eq!(single.smoothed.next(), 0.875);

        // 3) Saturated modulation with repeated base updates mid-ramp AND post-convergence:
        let repeated = FloatParam::new("Gain", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 })
            .with_smoother(SmoothingStyle::Linear(5.0));
        repeated.update_smoother(SR, true);
        assert!(repeated.set_normalized_value(0.75));
        repeated.update_smoother(SR, false);
        assert!(repeated.modulate_value(0.5));
        repeated.update_smoother(SR, false);

        let updates = [
            (40usize, 0.80f32),
            (80, 0.85),
            (120, 0.90),
            (160, 0.82),
            (200, 0.875),
        ];
        let mut last = 0.0_f32;
        for sample in 0..SAMPLES_5MS {
            if let Some(&(_, base)) = updates.iter().find(|&&(t, _)| t == sample) {
                assert!(repeated.set_normalized_value(base));
                repeated.update_smoother(SR, false);
            }
            last = repeated.smoothed.next();
        }
        assert_eq!(last, 1.0);
        assert!(!repeated.smoothed.is_smoothing());

        // Post-convergence base update while still saturated must NOT restart smoothing.
        assert!(repeated.set_normalized_value(0.92));
        repeated.update_smoother(SR, false);
        assert!(!repeated.smoothed.is_smoothing());
        assert_eq!(repeated.smoothed.next(), 1.0);
        assert!(repeated.set_normalized_value(0.875));
        repeated.update_smoother(SR, false);
        assert!(!repeated.smoothed.is_smoothing());
        assert_eq!(repeated.unmodulated_plain_value(), 0.875);
    }
}
