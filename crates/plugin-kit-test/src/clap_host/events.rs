use clap_sys::events::*;
use std::ptr::{from_mut, from_ref, null, null_mut};

/// A sample-offset event. Parameters use the plug-in's plain CLAP values.
#[derive(Debug, Clone, Copy)]
pub struct Event(Payload);

#[derive(Debug, Clone, Copy)]
enum Payload {
    Param(clap_event_param_value),
    Midi(clap_event_midi),
    Note(clap_event_note),
}

fn header<T>(time: u32, type_: u16) -> clap_event_header {
    clap_event_header {
        size: size_of::<T>() as u32,
        time,
        space_id: CLAP_CORE_EVENT_SPACE_ID,
        type_,
        flags: 0,
    }
}

impl Event {
    pub fn param(time: u32, id: u32, value: f64) -> Self {
        Self(Payload::Param(clap_event_param_value {
            header: header::<clap_event_param_value>(time, CLAP_EVENT_PARAM_VALUE),
            param_id: id,
            cookie: null_mut(),
            note_id: -1,
            port_index: -1,
            channel: -1,
            key: -1,
            value,
        }))
    }

    pub fn midi(time: u32, port: u16, data: [u8; 3]) -> Self {
        Self(Payload::Midi(clap_event_midi {
            header: header::<clap_event_midi>(time, CLAP_EVENT_MIDI),
            port_index: port,
            data,
        }))
    }

    /// A key press or release with a zero-based channel and an anonymous note ID.
    pub fn note(time: u32, port: i16, channel: i16, key: i16, on: bool, velocity: f64) -> Self {
        Self(Payload::Note(clap_event_note {
            header: header::<clap_event_note>(
                time,
                if on {
                    CLAP_EVENT_NOTE_ON
                } else {
                    CLAP_EVENT_NOTE_OFF
                },
            ),
            note_id: -1,
            port_index: port,
            channel,
            key,
            velocity,
        }))
    }

    // Return a pointer derived from the entire payload, whose first field is
    // the header. The receiver can read the remaining bytes of the event.
    fn ptr(&self) -> *const clap_event_header {
        match &self.0 {
            Payload::Param(p) => from_ref(p).cast(),
            Payload::Midi(m) => from_ref(m).cast(),
            Payload::Note(n) => from_ref(n).cast(),
        }
    }

    pub fn time(&self) -> u32 {
        // SAFETY: every payload is repr(C) and starts with a live header.
        unsafe { (*self.ptr()).time }
    }
}

/// A parameter value sent back to the host, including the original event flags.
#[derive(Debug, Clone, Copy)]
pub struct Change {
    pub id: u32,
    pub time: u32,
    pub value: f64,
    pub flags: u32,
}

unsafe extern "C" fn count(list: *const clap_input_events) -> u32 {
    // SAFETY: with_lists keeps the slice reference alive for the call.
    let events = unsafe { *(*list).ctx.cast::<&[Event]>() };
    events.len() as u32
}

unsafe extern "C" fn get(list: *const clap_input_events, index: u32) -> *const clap_event_header {
    // SAFETY: as above. Out-of-range reads return null.
    let events = unsafe { *(*list).ctx.cast::<&[Event]>() };
    events.get(index as usize).map_or(null(), Event::ptr)
}

unsafe extern "C" fn push(
    list: *const clap_output_events,
    event: *const clap_event_header,
) -> bool {
    // SAFETY: the plugin supplies a live event and exclusive access to the list.
    let (header, changes) = unsafe { (&*event, &mut *(*list).ctx.cast::<Vec<Change>>()) };
    if header.space_id != CLAP_CORE_EVENT_SPACE_ID || header.type_ != CLAP_EVENT_PARAM_VALUE {
        return true; // Consume other event types without retaining them.
    }
    if changes.len() == changes.capacity()
        || header.size < size_of::<clap_event_param_value>() as u32
    {
        return false;
    }
    // SAFETY: checked the event space, payload type and size above.
    let value = unsafe { &*event.cast::<clap_event_param_value>() };
    changes.push(Change {
        id: value.param_id,
        time: header.time,
        value: value.value,
        flags: header.flags,
    });
    true
}

pub(super) fn with_lists<T>(
    events: &[Event],
    changes: &mut Vec<Change>,
    run: impl FnOnce(&clap_input_events, &clap_output_events) -> T,
) -> T {
    changes.clear();
    let input = clap_input_events {
        ctx: from_ref(&events).cast_mut().cast(),
        size: Some(count),
        get: Some(get),
    };
    let output = clap_output_events {
        ctx: from_mut(changes).cast(),
        try_push: Some(push),
    };
    run(&input, &output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_parameter_keeps_its_nonzero_offset_across_the_abi() {
        let events = [Event::param(4, 123, 0.25)];
        with_lists(&events, &mut Vec::new(), |list, _| {
            // SAFETY: with_lists owns these callbacks and keeps the typed
            // parameter payload above alive throughout this call.
            unsafe {
                assert_eq!(list.size.expect("size")(list), 1);
                let get = list.get.expect("event");
                let value = &*get(list, 0).cast::<clap_event_param_value>();
                assert_eq!(value.header.type_, CLAP_EVENT_PARAM_VALUE);
                assert_eq!(
                    (value.header.time, value.param_id, value.value),
                    (4, 123, 0.25)
                );
                assert!(get(list, 1).is_null());
            }
        });
    }
}
