//! App activations for the local history filter. Run on AppKit's main
//! thread and retain no application list, PID, or pasteboard snapshot.
use cliphost_core::HostState;
use std::{
    cell::RefCell,
    sync::{Arc, Weak},
};

thread_local! {
    static HOST: RefCell<Weak<HostState>> = RefCell::new(Weak::new());
}

type Activation = unsafe extern "C" fn(u32, *const u8, usize, *const u8, usize);
unsafe extern "C" {
    fn eaclip_observe_foreground(callback: Option<Activation>);
}

pub(super) struct Observer;

pub(super) fn observe(host: Arc<HostState>) -> Option<Observer> {
    if cfg!(test)
        || cliphost_core::is_headless()
        || cliphost_core::NATIVE_ACCEPTANCE_BUILD
        || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
    {
        return None;
    }
    HOST.with(|owner| owner.replace(Arc::downgrade(&host)));
    unsafe { eaclip_observe_foreground(Some(activated)) };
    Some(Observer)
}

impl Drop for Observer {
    fn drop(&mut self) {
        HOST.with(|owner| owner.replace(Weak::new()));
        unsafe { eaclip_observe_foreground(None) };
    }
}

unsafe extern "C" fn activated(
    pid: u32,
    name: *const u8,
    name_len: usize,
    bundle: *const u8,
    bundle_len: usize,
) {
    let _ = std::panic::catch_unwind(|| {
        let Some(host) = HOST.with(|owner| owner.borrow().upgrade()) else {
            return;
        };
        let read = |bytes: *const u8, len: usize| {
            if bytes.is_null() || len == 0 || len > 1024 {
                return String::new();
            }
            // AppKit keeps the NSData alive for this call only.
            std::str::from_utf8(unsafe { std::slice::from_raw_parts(bytes, len) })
                .unwrap_or_default()
                .to_owned()
        };
        host.macos_active_app_changed(pid, &read(name, name_len), &read(bundle, bundle_len));
    });
}
