//! A synchronous, in-process CLAP test host for trusted plug-ins.
//!
//! Load a module once, enumerate [Module::ids], and [instantiate](Module::instantiate)
//! one or more plug-ins. Each instance discovers the default audio ports, owns
//! planar f32 buffers and keeps the module loaded. The calling thread alternates
//! main and audio roles through `clap.thread-check`. The harness never drives a
//! device or spawns an audio thread. Deliver requested [Instance::on_main_thread]
//! calls between blocks. Recreate the instance on a restart request.
//!
//! Use [Module::from_entry] for linked exports (including allocation checks in
//! the same Rust binary). [Module::load] runs native code in the test process.

#![allow(unsafe_code)]

mod callbacks;
mod events;
mod ports;

pub use clap_sys;
pub use events::{Change, Event};

use callbacks::Callbacks;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::ext::audio_ports::{CLAP_EXT_AUDIO_PORTS, clap_plugin_audio_ports};
use clap_sys::ext::params::{CLAP_EXT_PARAMS, clap_param_info, clap_plugin_params};
use clap_sys::factory::plugin_factory::{CLAP_PLUGIN_FACTORY_ID, clap_plugin_factory};
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::{CLAP_PROCESS_ERROR, clap_process};
use clap_sys::version::clap_version_is_compatible;
use libloading::Library;
use ports::Ports;
use std::ffi::{CStr, CString};
use std::path::Path;
use std::ptr::{NonNull, null};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

#[derive(Debug)]
struct Entry {
    entry: clap_plugin_entry,
    _library: Option<Library>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        // SAFETY: only successfully initialized entries are owned. The library
        // stays loaded until after this callback and all plugin destructions.
        unsafe { (self.entry.deinit.expect("checked on load"))() };
    }
}

/// An initialized CLAP entry, confined to the loading thread.
#[derive(Debug, Clone)]
pub struct Module(Rc<Entry>);

impl Module {
    /// Load the native binary. Pass the enclosing bundle path as `plugin_path`
    /// on bundle platforms, otherwise the binary's own path.
    ///
    /// # Safety
    /// The trusted binary must export a valid CLAP entry and uphold the CLAP
    /// ABI, callback, thread and lifetime contracts through library unload.
    /// Call on the main thread and serialize initialization of the same module.
    pub unsafe fn load(binary: &Path, plugin_path: &CStr) -> Result<Self, String> {
        // SAFETY: the caller guarantees the library and its initialization code.
        let library = unsafe { Library::new(binary) }.map_err(|e| e.to_string())?;
        // SAFETY: clap_entry is a static C structure, not a function symbol.
        let symbol = unsafe { library.get::<*const clap_plugin_entry>(b"clap_entry\0") }
            .map_err(|e| e.to_string())?;
        // SAFETY: the entry is valid and the library remains owned by the module.
        let entry = unsafe { **symbol };
        Self::initialize(entry, plugin_path, Some(library)).map_err(str::to_owned)
    }

    /// Use a linked `clap_entry` without loading a second copy of the binary.
    ///
    /// # Safety
    /// The entry must implement the CLAP ABI and honor its pointer, lifetime
    /// and threading contracts. Initialize on the main thread once per module.
    pub unsafe fn from_entry(
        entry: &'static clap_plugin_entry,
        plugin_path: &CStr,
    ) -> Result<Self, &'static str> {
        Self::initialize(*entry, plugin_path, None)
    }

    fn initialize(
        entry: clap_plugin_entry,
        path: &CStr,
        library: Option<Library>,
    ) -> Result<Self, &'static str> {
        if !clap_version_is_compatible(entry.clap_version) || entry.deinit.is_none() {
            return Err("invalid CLAP entry");
        }
        // SAFETY: a trusted entry and a NUL-terminated path valid during init.
        if !unsafe { entry.init.ok_or("missing entry init")?(path.as_ptr()) } {
            return Err("CLAP initialization failed");
        }
        let module = Self(Rc::new(Entry {
            entry,
            _library: library,
        }));
        module.factory()?;
        Ok(module)
    }

    fn factory(&self) -> Result<&clap_plugin_factory, &'static str> {
        let get = self.0.entry.get_factory.ok_or("missing factory getter")?;
        // SAFETY: the factory ID determines the type, valid until entry deinit.
        unsafe {
            get(CLAP_PLUGIN_FACTORY_ID.as_ptr())
                .cast::<clap_plugin_factory>()
                .as_ref()
        }
        .ok_or("no plugin factory")
    }

    pub fn ids(&self) -> Result<Vec<CString>, &'static str> {
        let factory = self.factory()?;
        let descriptor = factory
            .get_plugin_descriptor
            .ok_or("missing descriptor getter")?;
        // SAFETY: the module owns the live factory during enumeration.
        let count = unsafe { factory.get_plugin_count.ok_or("missing plugin count")?(factory) };
        (0..count)
            .map(|i| {
                // SAFETY: a valid index in this factory's descriptor array.
                let d = unsafe { descriptor(factory, i).as_ref() }.ok_or("missing descriptor")?;
                if d.id.is_null() || !clap_version_is_compatible(d.clap_version) {
                    return Err("invalid plugin descriptor");
                }
                // SAFETY: CLAP IDs are NUL-terminated strings owned by the module.
                Ok(unsafe { CStr::from_ptr(d.id) }.to_owned())
            })
            .collect()
    }

    /// Initialize, activate and start processing blocks of 1 through `max_frames`.
    pub fn instantiate(
        &self,
        id: &CStr,
        rate: f64,
        max_frames: u32,
    ) -> Result<Instance, &'static str> {
        if !rate.is_finite() || rate <= 0.0 || max_frames == 0 || max_frames > i32::MAX as u32 {
            return Err("invalid processing configuration");
        }
        let factory = self.factory()?;
        let callbacks = Arc::new(Callbacks::new());
        let host = Rc::new(callbacks.host());
        // SAFETY: the stable host and callback storage are retained by the instance.
        let ptr = unsafe {
            factory.create_plugin.ok_or("missing creator")?(factory, &*host, id.as_ptr())
        };
        let mut instance = Instance {
            ptr: NonNull::new(ptr.cast_mut()).ok_or("plugin creation failed")?,
            _module: self.clone(),
            _host: host,
            callbacks,
            active: false,
            processing: false,
            max_frames,
            rendered: 0,
            inputs: Ports::default(),
            outputs: Ports::default(),
            changes: Vec::with_capacity(1024),
        };
        instance.start(rate)?;
        Ok(instance)
    }
}

/// Parameter metadata in plain value units. Discover IDs instead of hashing names.
#[derive(Debug, Clone)]
pub struct Parameter {
    pub id: u32,
    pub flags: u32,
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

/// A running instance. Drop stops processing, deactivates and destroys it.
#[derive(Debug)]
pub struct Instance {
    ptr: NonNull<clap_plugin>,
    _module: Module,
    _host: Rc<clap_host>,
    callbacks: Arc<Callbacks>,
    active: bool,
    processing: bool,
    max_frames: u32,
    rendered: usize,
    inputs: Ports,
    outputs: Ports,
    changes: Vec<Change>,
}

impl Instance {
    fn plugin(&self) -> &clap_plugin {
        // SAFETY: the plugin returned by create_plugin is live through destroy.
        unsafe { self.ptr.as_ref() }
    }

    fn start(&mut self, rate: f64) -> Result<(), &'static str> {
        let p = self.plugin();
        if p.destroy.is_none()
            || p.deactivate.is_none()
            || p.stop_processing.is_none()
            || p.process.is_none()
        {
            return Err("incomplete plugin lifecycle");
        }
        // SAFETY: init runs once after creation, before querying extensions.
        if !unsafe { p.init.ok_or("missing init")?(p) } {
            return Err("plugin init failed");
        }
        let get = p.get_extension.ok_or("missing extension getter")?;
        // SAFETY: the standard ID fixes the type, valid during enumeration.
        if let Some(ports) = unsafe {
            get(p, CLAP_EXT_AUDIO_PORTS.as_ptr())
                .cast::<clap_plugin_audio_ports>()
                .as_ref()
        } {
            let inputs = Ports::new(p, ports, true, self.max_frames)?;
            let outputs = Ports::new(p, ports, false, self.max_frames)?;
            self.inputs = inputs;
            self.outputs = outputs;
        }
        let p = self.plugin();
        // SAFETY: initialized and inactive, with a checked rate and frame range.
        if !unsafe { p.activate.ok_or("missing activate")?(p, rate, 1, self.max_frames) } {
            return Err("activation failed");
        }
        self.active = true;
        let p = self.plugin();
        let start = p.start_processing.ok_or("missing start")?;
        // SAFETY: active and not yet processing, under the audio role.
        if !self.callbacks.audio(|| unsafe { start(p) }) {
            return Err("start failed");
        }
        self.processing = true;
        Ok(())
    }

    fn params(&self) -> Option<&clap_plugin_params> {
        let p = self.plugin();
        // SAFETY: the initialized plugin owns the extension of this standard type.
        unsafe {
            p.get_extension?(p, CLAP_EXT_PARAMS.as_ptr())
                .cast::<clap_plugin_params>()
                .as_ref()
        }
    }

    pub fn parameters(&self) -> Result<Vec<Parameter>, &'static str> {
        let Some(params) = self.params() else {
            return Ok(Vec::new());
        };
        let p = self.plugin();
        // SAFETY: querying the plugin's own extension on the main thread.
        let count = unsafe { params.count.ok_or("missing parameter count")?(p) };
        (0..count)
            .map(|i| {
                // SAFETY: a zero bit pattern is valid for the C fields and raw pointer.
                let mut info: clap_param_info = unsafe { std::mem::zeroed() };
                // SAFETY: the index is in range and the destination remains writable.
                if !unsafe { params.get_info.ok_or("missing parameter getter")?(p, i, &mut info) } {
                    return Err("parameter query failed");
                }
                let bytes: Vec<_> = info
                    .name
                    .iter()
                    .take_while(|&&b| b != 0)
                    .map(|&b| b as u8)
                    .collect();
                Ok(Parameter {
                    id: info.id,
                    flags: info.flags,
                    name: String::from_utf8_lossy(&bytes).into_owned(),
                    min: info.min_value,
                    max: info.max_value,
                    default: info.default_value,
                })
            })
            .collect()
    }

    pub fn value(&self, id: u32) -> Option<f64> {
        let get = self.params()?.get_value?;
        let mut value = 0.0;
        // SAFETY: writable destination, queried on the main thread.
        unsafe { get(self.plugin(), id, &mut value) }.then_some(value)
    }

    /// Channel counts in port order, including auxiliary ports.
    pub fn channels(&self, input: bool) -> impl Iterator<Item = usize> {
        let ports = if input { &self.inputs } else { &self.outputs };
        ports.samples.iter().map(Vec::len)
    }

    /// A full-capacity channel. Inputs persist until overwritten.
    pub fn input_mut(&mut self, port: usize, channel: usize) -> Option<&mut [f32]> {
        Some(self.inputs.samples.get_mut(port)?.get_mut(channel)?)
    }

    /// Samples from the most recent successful block, empty after reset.
    pub fn output(&self, port: usize, channel: usize) -> Option<&[f32]> {
        Some(&self.outputs.samples.get(port)?.get(channel)?[..self.rendered])
    }

    /// Up to 1024 outgoing parameter events from the most recent block.
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Run one block with time-ordered input. Host buffers and output event
    /// storage were reserved at activation. Returns the CLAP processing status.
    pub fn process(&mut self, frames: u32, events: &[Event]) -> Result<i32, &'static str> {
        if frames == 0 || frames > self.max_frames {
            return Err("block outside activation range");
        }
        if events.len() > u32::MAX as usize
            || events.iter().any(|e| e.time() >= frames)
            || !events.is_sorted_by_key(Event::time)
        {
            return Err("events must be ordered and inside the block");
        }
        let process = self.plugin().process.expect("checked on creation");
        let plugin = self.ptr.as_ptr();
        let inputs = self.inputs.prepare();
        let outputs = self.outputs.prepare();
        self.rendered = 0;
        let status = events::with_lists(events, &mut self.changes, |input, output| {
            let block = clap_process {
                steady_time: -1,
                frames_count: frames,
                transport: null(),
                audio_inputs: inputs,
                audio_outputs: outputs,
                audio_inputs_count: self.inputs.samples.len() as u32,
                audio_outputs_count: self.outputs.samples.len() as u32,
                in_events: input,
                out_events: output,
            };
            // SAFETY: the unique instance, planar buffers, and both event
            // lists live through this synchronous call on the audio role.
            self.callbacks.audio(|| unsafe { process(plugin, &block) })
        });
        if status == CLAP_PROCESS_ERROR {
            return Err("process failed");
        }
        self.rendered = frames as usize;
        Ok(status)
    }

    pub fn reset(&mut self) -> Result<(), &'static str> {
        let p = self.plugin();
        let reset = p.reset.ok_or("missing reset")?;
        // SAFETY: active, with no concurrent process call.
        self.callbacks.audio(|| unsafe { reset(p) });
        self.rendered = 0;
        self.changes.clear();
        Ok(())
    }

    /// Deliver at most one requested main-thread callback.
    pub fn on_main_thread(&mut self) -> bool {
        if !self.callbacks.callback.swap(false, Ordering::AcqRel) {
            return false;
        }
        let p = self.plugin();
        if let Some(call) = p.on_main_thread {
            // SAFETY: this non-Send instance stays on its main thread.
            unsafe { call(p) };
            true
        } else {
            false
        }
    }

    pub fn take_restart_request(&self) -> bool {
        self.callbacks.restart.swap(false, Ordering::AcqRel)
    }
    pub fn take_process_request(&self) -> bool {
        self.callbacks.process.swap(false, Ordering::AcqRel)
    }
    pub fn take_rescan_flags(&self) -> u32 {
        self.callbacks.rescan.swap(0, Ordering::AcqRel)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let p = self.plugin();
        if self.processing {
            // SAFETY: paired with a successful start and no process in flight.
            self.callbacks
                .audio(|| unsafe { p.stop_processing.expect("checked on start")(p) });
        }
        if self.active {
            // SAFETY: paired with a successful activation after processing stopped.
            unsafe { p.deactivate.expect("checked on start")(p) };
        }
        if let Some(destroy) = p.destroy {
            // SAFETY: the last call on this instance, including on init failure.
            unsafe { destroy(p) };
        }
    }
}
