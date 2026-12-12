use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::ext::audio_ports::{clap_audio_port_info, clap_plugin_audio_ports};
use clap_sys::plugin::clap_plugin;
use std::ptr::null_mut;

#[derive(Debug, Default)]
pub(super) struct Ports {
    pub samples: Vec<Vec<Vec<f32>>>,
    pointers: Vec<Vec<*mut f32>>,
    buffers: Vec<clap_audio_buffer>,
}

impl Ports {
    pub fn new(
        plugin: &clap_plugin,
        ports: &clap_plugin_audio_ports,
        input: bool,
        frames: u32,
    ) -> Result<Self, &'static str> {
        let mut storage = Self::default();
        // SAFETY: the extension belongs to the initialized, inactive plugin.
        let count = unsafe { ports.count.ok_or("missing port count")?(plugin, input) };
        for index in 0..count {
            // SAFETY: this C struct contains only integers, arrays and raw pointers.
            let mut info: clap_audio_port_info = unsafe { std::mem::zeroed() };
            // SAFETY: index is in the reported range and info is writable.
            if !unsafe { ports.get.ok_or("missing port getter")?(plugin, index, input, &mut info) }
                || info.channel_count == 0
            {
                return Err("invalid audio port");
            }
            storage.samples.push(vec![
                vec![0.0; frames as usize];
                info.channel_count as usize
            ]);
            storage
                .pointers
                .push(vec![null_mut(); info.channel_count as usize]);
            storage.buffers.push(clap_audio_buffer {
                data32: null_mut(),
                data64: null_mut(),
                channel_count: info.channel_count,
                latency: 0,
                constant_mask: 0,
            });
        }
        Ok(storage)
    }

    /// Refresh pointers after any safe slice borrows. No resizing during process.
    pub fn prepare(&mut self) -> *mut clap_audio_buffer {
        for ((channels, pointers), buffer) in self
            .samples
            .iter_mut()
            .zip(&mut self.pointers)
            .zip(&mut self.buffers)
        {
            for (channel, pointer) in channels.iter_mut().zip(pointers.iter_mut()) {
                *pointer = channel.as_mut_ptr();
            }
            buffer.data32 = pointers.as_mut_ptr();
            buffer.constant_mask = 0;
        }
        if self.buffers.is_empty() {
            null_mut()
        } else {
            self.buffers.as_mut_ptr()
        }
    }
}
