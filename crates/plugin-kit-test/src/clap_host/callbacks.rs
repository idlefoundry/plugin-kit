//! The test thread takes the main and audio roles in turn. Other threads
//! satisfy neither check, even if a worker runs during process.

use clap_sys::ext::params::{CLAP_EXT_PARAMS, clap_host_params};
use clap_sys::ext::thread_check::{CLAP_EXT_THREAD_CHECK, clap_host_thread_check};
use clap_sys::host::clap_host;
use clap_sys::version::CLAP_VERSION;
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, ThreadId};

#[derive(Debug)]
pub(super) struct Callbacks {
    owner: ThreadId,
    audio: AtomicBool,
    pub callback: AtomicBool,
    pub restart: AtomicBool,
    pub process: AtomicBool,
    pub rescan: AtomicU32,
}

impl Callbacks {
    pub fn new() -> Self {
        Self {
            owner: thread::current().id(),
            audio: AtomicBool::new(false),
            callback: AtomicBool::new(false),
            restart: AtomicBool::new(false),
            process: AtomicBool::new(false),
            rescan: AtomicU32::new(0),
        }
    }

    pub fn host(&self) -> clap_host {
        clap_host {
            clap_version: CLAP_VERSION,
            host_data: std::ptr::from_ref(self).cast_mut().cast(),
            name: c"Test host".as_ptr(),
            vendor: c"Tests".as_ptr(),
            url: c"https://example.org".as_ptr(),
            version: c"1".as_ptr(),
            get_extension: Some(extension),
            request_restart: Some(restart),
            request_process: Some(process),
            request_callback: Some(callback),
        }
    }

    pub fn audio<T>(&self, run: impl FnOnce() -> T) -> T {
        struct Restore<'a>(&'a AtomicBool);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Relaxed);
            }
        }
        self.audio.store(true, Ordering::Relaxed);
        let _restore = Restore(&self.audio);
        run()
    }
}

unsafe fn state<'a>(host: *const clap_host) -> &'a Callbacks {
    // SAFETY: the instance owns both allocations until after plugin destruction.
    unsafe { &*(*host).host_data.cast::<Callbacks>() }
}

unsafe extern "C" fn main_thread(host: *const clap_host) -> bool {
    // SAFETY: the host is live for the callback.
    let state = unsafe { state(host) };
    thread::current().id() == state.owner && !state.audio.load(Ordering::Relaxed)
}

unsafe extern "C" fn audio_thread(host: *const clap_host) -> bool {
    // SAFETY: the host is live for the callback.
    let state = unsafe { state(host) };
    thread::current().id() == state.owner && state.audio.load(Ordering::Relaxed)
}

unsafe extern "C" fn restart(host: *const clap_host) {
    // SAFETY: the host is live for the callback.
    unsafe { state(host) }
        .restart
        .store(true, Ordering::Release);
}
unsafe extern "C" fn process(host: *const clap_host) {
    // SAFETY: the host is live for the callback.
    unsafe { state(host) }
        .process
        .store(true, Ordering::Release);
}
unsafe extern "C" fn callback(host: *const clap_host) {
    // SAFETY: the host is live for the callback.
    unsafe { state(host) }
        .callback
        .store(true, Ordering::Release);
}
unsafe extern "C" fn rescan(host: *const clap_host, flags: u32) {
    // SAFETY: the host is live for the callback.
    unsafe { state(host) }
        .rescan
        .fetch_or(flags, Ordering::Release);
}
unsafe extern "C" fn clear(_: *const clap_host, _: u32, _: u32) {}

unsafe extern "C" fn extension(_: *const clap_host, id: *const c_char) -> *const c_void {
    static CHECK: clap_host_thread_check = clap_host_thread_check {
        is_main_thread: Some(main_thread),
        is_audio_thread: Some(audio_thread),
    };
    static PARAMS: clap_host_params = clap_host_params {
        clear: Some(clear),
        rescan: Some(rescan),
        request_flush: Some(process),
    };
    // SAFETY: CLAP supplies an extension ID terminated by NUL.
    match unsafe { CStr::from_ptr(id) } {
        id if id == CLAP_EXT_THREAD_CHECK => std::ptr::from_ref(&CHECK).cast(),
        id if id == CLAP_EXT_PARAMS => std::ptr::from_ref(&PARAMS).cast(),
        _ => std::ptr::null(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_check_reports_only_the_current_role_of_the_owner() {
        let state = Callbacks::new();
        let host = state.host();
        // SAFETY: the state and host outlive all callbacks, including the worker.
        let roles = || unsafe {
            let check =
                &*extension(&host, CLAP_EXT_THREAD_CHECK.as_ptr()).cast::<clap_host_thread_check>();
            (
                (check.is_main_thread.expect("main"))(&host),
                (check.is_audio_thread.expect("audio"))(&host),
            )
        };
        assert_eq!(roles(), (true, false));
        state.audio(|| {
            assert_eq!(roles(), (false, true));
            thread::scope(|s| assert_eq!(s.spawn(roles).join().expect("worker"), (false, false)));
        });
        assert_eq!(roles(), (true, false));
    }
}
