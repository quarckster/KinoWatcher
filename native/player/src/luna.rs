//! A small binding to webOS's Luna bus (libluna-service2) for a service
//! running a GLib main loop: register methods, answer calls, keep
//! subscriptions.

use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int, c_uint, c_ulong};

#[repr(C)]
struct LSError {
    error_code: c_int,
    message: *mut c_char,
    file: *const c_char,
    line: c_int,
    func: *const c_char,
    padding: *mut c_void,
    magic: c_ulong,
}

pub type MethodFn = extern "C" fn(sh: *mut c_void, msg: *mut c_void, ctx: *mut c_void) -> bool;
type CancelFn = extern "C" fn(sh: *mut c_void, msg: *mut c_void, ctx: *mut c_void) -> bool;
type SourceFn = extern "C" fn(data: *mut c_void) -> c_int;

#[repr(C)]
struct LSMethod {
    name: *const c_char,
    function: Option<MethodFn>,
    flags: c_int,
}

#[link(name = "luna-service2")]
extern "C" {
    fn LSErrorInit(e: *mut LSError) -> bool;
    fn LSErrorFree(e: *mut LSError);
    fn LSRegister(name: *const c_char, sh: *mut *mut c_void, e: *mut LSError) -> bool;
    fn LSRegisterCategory(sh: *mut c_void, category: *const c_char, methods: *const LSMethod, signals: *const c_void, props: *const c_void, e: *mut LSError) -> bool;
    fn LSGmainAttach(sh: *mut c_void, main_loop: *mut c_void, e: *mut LSError) -> bool;
    fn LSMessageGetPayload(msg: *mut c_void) -> *const c_char;
    fn LSMessageGetApplicationID(msg: *mut c_void) -> *const c_char;
    fn LSMessageGetSenderServiceName(msg: *mut c_void) -> *const c_char;
    fn LSMessageIsSubscription(msg: *mut c_void) -> bool;
    fn LSMessageReply(sh: *mut c_void, msg: *mut c_void, payload: *const c_char, e: *mut LSError) -> bool;
    fn LSSubscriptionAdd(sh: *mut c_void, key: *const c_char, msg: *mut c_void, e: *mut LSError) -> bool;
    fn LSSubscriptionReply(sh: *mut c_void, key: *const c_char, payload: *const c_char, e: *mut LSError) -> bool;
    fn LSSubscriptionSetCancelFunction(sh: *mut c_void, f: CancelFn, ctx: *mut c_void, e: *mut LSError) -> bool;
    fn LSSubscriptionGetHandleSubscribersCount(sh: *mut c_void, key: *const c_char) -> c_uint;
}

#[link(name = "glib-2.0")]
extern "C" {
    fn g_main_loop_new(context: *mut c_void, is_running: c_int) -> *mut c_void;
    fn g_main_loop_run(main_loop: *mut c_void);
    fn g_main_loop_quit(main_loop: *mut c_void);
    fn g_timeout_add(interval: c_uint, f: SourceFn, data: *mut c_void) -> c_uint;
}

fn text(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() }
    }
}

struct Error(LSError);

impl Error {
    fn new() -> Error {
        let mut e: LSError = unsafe { std::mem::zeroed() };
        unsafe { LSErrorInit(&mut e) };
        Error(e)
    }

    fn message(&self) -> String {
        text(self.0.message)
    }
}

impl Drop for Error {
    fn drop(&mut self) {
        unsafe { LSErrorFree(&mut self.0) };
    }
}

/// The service's bus handle.
#[derive(Clone, Copy)]
pub struct Handle(*mut c_void);

unsafe impl Send for Handle {}

/// An incoming call.
pub struct Message {
    sh: *mut c_void,
    msg: *mut c_void,
}

impl Message {
    pub fn payload(&self) -> String {
        text(unsafe { LSMessageGetPayload(self.msg) })
    }

    /// The calling app's id ("" for services and luna-send).
    pub fn app_id(&self) -> String {
        text(unsafe { LSMessageGetApplicationID(self.msg) })
    }

    pub fn sender(&self) -> String {
        text(unsafe { LSMessageGetSenderServiceName(self.msg) })
    }

    pub fn wants_subscription(&self) -> bool {
        unsafe { LSMessageIsSubscription(self.msg) }
    }

    pub fn reply(&self, payload: &str) {
        let c = CString::new(payload).unwrap_or_default();
        let mut e = Error::new();
        unsafe { LSMessageReply(self.sh, self.msg, c.as_ptr(), &mut e.0) };
    }

    /// Keep this call as a subscription under `key`.
    pub fn subscribe(&self, key: &str) -> bool {
        let k = CString::new(key).unwrap();
        let mut e = Error::new();
        unsafe { LSSubscriptionAdd(self.sh, k.as_ptr(), self.msg, &mut e.0) }
    }
}

impl Handle {
    /// Register `name` on the bus with methods at "/".
    pub fn register(name: &str, methods: &[(&'static str, MethodFn)]) -> Result<Handle, String> {
        let mut e = Error::new();
        let mut sh: *mut c_void = std::ptr::null_mut();
        let n = CString::new(name).unwrap();
        if !unsafe { LSRegister(n.as_ptr(), &mut sh, &mut e.0) } {
            return Err(format!("LSRegister {}: {}", name, e.message()));
        }
        let mut table: Vec<LSMethod> = methods.iter().map(|(m, f)| LSMethod { name: CString::new(*m).unwrap().into_raw(), function: Some(*f), flags: 0 }).collect();
        table.push(LSMethod { name: std::ptr::null(), function: None, flags: 0 });
        // The table must outlive the service.
        let table: &'static [LSMethod] = Box::leak(table.into_boxed_slice());
        let root = CString::new("/").unwrap();
        if !unsafe { LSRegisterCategory(sh, root.as_ptr(), table.as_ptr(), std::ptr::null(), std::ptr::null(), &mut e.0) } {
            return Err(format!("LSRegisterCategory: {}", e.message()));
        }
        Ok(Handle(sh))
    }

    /// Wrap a method callback's arguments.
    pub fn message(sh: *mut c_void, msg: *mut c_void) -> Message {
        Message { sh, msg }
    }

    pub fn post(&self, key: &str, payload: &str) {
        let k = CString::new(key).unwrap();
        let p = CString::new(payload).unwrap_or_default();
        let mut e = Error::new();
        unsafe { LSSubscriptionReply(self.0, k.as_ptr(), p.as_ptr(), &mut e.0) };
    }

    pub fn subscribers(&self, key: &str) -> u32 {
        let k = CString::new(key).unwrap();
        unsafe { LSSubscriptionGetHandleSubscribersCount(self.0, k.as_ptr()) }
    }

    pub fn on_cancel(&self, f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> bool) {
        let mut e = Error::new();
        unsafe { LSSubscriptionSetCancelFunction(self.0, f, std::ptr::null_mut(), &mut e.0) };
    }
}

/// The GLib main loop the service runs in.
pub struct MainLoop(*mut c_void);

unsafe impl Send for MainLoop {}
unsafe impl Sync for MainLoop {}

impl MainLoop {
    pub fn new() -> MainLoop {
        MainLoop(unsafe { g_main_loop_new(std::ptr::null_mut(), 0) })
    }

    pub fn attach(&self, h: Handle) -> Result<(), String> {
        let mut e = Error::new();
        if unsafe { LSGmainAttach(h.0, self.0, &mut e.0) } {
            Ok(())
        } else {
            Err(format!("LSGmainAttach: {}", e.message()))
        }
    }

    /// Call `f` every `ms` milliseconds on the loop (while it returns true).
    pub fn every(&self, ms: u32, f: SourceFn) {
        unsafe { g_timeout_add(ms, f, std::ptr::null_mut()) };
    }

    pub fn run(&self) {
        unsafe { g_main_loop_run(self.0) };
    }

    pub fn quit(&self) {
        unsafe { g_main_loop_quit(self.0) };
    }
}

impl Default for MainLoop {
    fn default() -> Self {
        Self::new()
    }
}
