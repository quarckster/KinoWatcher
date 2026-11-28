// Probe: a native Luna service in Rust on webOS 4 — the way the web app would
// talk to a native player. Registers com.kinowatcher.lunaprobe.service on the
// Luna bus and answers
//
//   luna://com.kinowatcher.lunaprobe.service/status '{}'
//
// with who it runs as (uid, jailed or not, whether the decoder's memory
// device is reachable) and who called. ls-hubd starts it on the first call
// (dynamic service); Homebrew Channel's elevate-service makes it run as root
// outside the jail.

#[path = "../../ndl-probe/src/compat.rs"]
mod compat;

use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int, c_ulong};

const SERVICE: &str = "com.kinowatcher.lunaprobe.service";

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

type LSMethodFunction = extern "C" fn(sh: *mut c_void, msg: *mut c_void, ctx: *mut c_void) -> bool;

#[repr(C)]
struct LSMethod {
    name: *const c_char,
    function: Option<LSMethodFunction>,
    flags: c_int,
}

#[link(name = "luna-service2")]
extern "C" {
    fn LSErrorInit(e: *mut LSError) -> bool;
    fn LSRegister(name: *const c_char, sh: *mut *mut c_void, e: *mut LSError) -> bool;
    fn LSRegisterCategory(sh: *mut c_void, category: *const c_char, methods: *const LSMethod, signals: *const c_void, props: *const c_void, e: *mut LSError) -> bool;
    fn LSGmainAttach(sh: *mut c_void, main_loop: *mut c_void, e: *mut LSError) -> bool;
    fn LSMessageGetPayload(msg: *mut c_void) -> *const c_char;
    fn LSMessageGetApplicationID(msg: *mut c_void) -> *const c_char;
    fn LSMessageGetSenderServiceName(msg: *mut c_void) -> *const c_char;
    fn LSMessageReply(sh: *mut c_void, msg: *mut c_void, payload: *const c_char, e: *mut LSError) -> bool;
}

#[link(name = "glib-2.0")]
extern "C" {
    fn g_main_loop_new(context: *mut c_void, is_running: c_int) -> *mut c_void;
    fn g_main_loop_run(main_loop: *mut c_void);
}

extern "C" {
    fn geteuid() -> u32;
}

fn text(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() }
    }
}

fn new_error() -> LSError {
    let mut e: LSError = unsafe { std::mem::zeroed() };
    unsafe { LSErrorInit(&mut e) };
    e
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

extern "C" fn status(sh: *mut c_void, msg: *mut c_void, _ctx: *mut c_void) -> bool {
    let (payload, app, sender) = unsafe { (text(LSMessageGetPayload(msg)), text(LSMessageGetApplicationID(msg)), text(LSMessageGetSenderServiceName(msg))) };
    let exe = std::fs::read_link("/proc/self/exe").map(|p| p.display().to_string()).unwrap_or_default();
    let reply = format!(
        "{{\"returnValue\":true,\"uid\":{},\"exe\":\"{}\",\"rtkmem\":{},\"developerDir\":{},\"callerApp\":\"{}\",\"callerService\":\"{}\",\"echo\":\"{}\"}}",
        unsafe { geteuid() },
        esc(&exe),
        std::fs::File::open("/dev/rtkmem").is_ok(),
        std::path::Path::new("/media/developer/apps").exists(),
        esc(&app),
        esc(&sender),
        esc(&payload)
    );
    let c = CString::new(reply).unwrap();
    let mut e = new_error();
    unsafe { LSMessageReply(sh, msg, c.as_ptr(), &mut e) };
    true
}

fn main() {
    let _ = compat::getauxval(16);
    unsafe {
        let mut e = new_error();
        let mut sh: *mut c_void = std::ptr::null_mut();
        let name = CString::new(SERVICE).unwrap();
        if !LSRegister(name.as_ptr(), &mut sh, &mut e) {
            eprintln!("LSRegister failed: {} {}", e.error_code, text(e.message));
            std::process::exit(1);
        }
        let method = CString::new("status").unwrap();
        // The table must outlive the service: leak it.
        let methods: &'static [LSMethod] = Box::leak(Box::new([
            LSMethod { name: method.into_raw(), function: Some(status), flags: 0 },
            LSMethod { name: std::ptr::null(), function: None, flags: 0 },
        ]));
        let root = CString::new("/").unwrap();
        if !LSRegisterCategory(sh, root.as_ptr(), methods.as_ptr(), std::ptr::null(), std::ptr::null(), &mut e) {
            eprintln!("LSRegisterCategory failed: {}", text(e.message));
            std::process::exit(1);
        }
        let main_loop = g_main_loop_new(std::ptr::null_mut(), 0);
        if !LSGmainAttach(sh, main_loop, &mut e) {
            eprintln!("LSGmainAttach failed: {}", text(e.message));
            std::process::exit(1);
        }
        g_main_loop_run(main_loop);
    }
}
