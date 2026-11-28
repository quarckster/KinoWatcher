// glibc shims for linking against the webOS SDK's glibc 2.12 sysroot.
//
// Rust's std calls getauxval() (glibc 2.16+) when it sets up the main
// thread's signal stack. The TV's own glibc is 2.24 and has it, but the SDK
// we link against doesn't, so define it here: the executable's definition
// wins at run time. It reads /proc/self/auxv with plain libc calls (no std,
// as std is still initialising when this runs).

use std::os::raw::{c_char, c_int, c_ulong, c_void};

extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}

#[no_mangle]
pub extern "C" fn getauxval(kind: c_ulong) -> c_ulong {
    // On 32-bit ARM each auxv entry is two u32 words: type, value.
    let mut buf = [0u32; 128];
    unsafe {
        let fd = open(b"/proc/self/auxv\0".as_ptr() as *const c_char, 0);
        if fd < 0 {
            return 0;
        }
        let n = read(fd, buf.as_mut_ptr() as *mut c_void, std::mem::size_of_val(&buf));
        close(fd);
        if n <= 0 {
            return 0;
        }
        let words = n as usize / 4;
        let mut i = 0;
        while i + 1 < words {
            if buf[i] == 0 {
                break; // AT_NULL
            }
            if buf[i] as c_ulong == kind {
                return buf[i + 1] as c_ulong;
            }
            i += 2;
        }
    }
    0
}
