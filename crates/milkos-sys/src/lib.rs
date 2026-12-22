//! Minimal Linux system helpers for the MILKOS userland.
//! No external crates: only the C library that std already links.

use std::ffi::CString;
use std::io;
use std::os::raw::{c_char, c_int, c_void};

pub const RB_AUTOBOOT: c_int = 0x01234567;
const RB_POWER_OFF: c_int = 0x4321_fedc;
const SYS_FINIT_MODULE: i64 = 313;

pub const O_RDONLY: c_int = 0;
pub const O_NONBLOCK: c_int = 0o4000;
pub const F_GETFL: c_int = 3;
pub const F_SETFL: c_int = 4;
pub const PROT_READ: c_int = 1;
pub const PROT_WRITE: c_int = 2;
pub const MAP_SHARED: c_int = 1;
pub const MAP_FAILED: *mut c_void = !0usize as *mut c_void;

extern "C" {
    fn mount(
        source: *const c_char,
        target: *const c_char,
        fstype: *const c_char,
        flags: u64,
        data: *const c_void,
    ) -> c_int;
    fn sethostname(name: *const c_char, len: usize) -> c_int;
    fn reboot(howto: c_int) -> c_int;
    fn sync();
    fn syscall(num: i64, ...) -> i64;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    pub fn close(fd: c_int) -> c_int;
    pub fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    pub fn ioctl(fd: c_int, request: u64, ...) -> c_int;
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
    pub fn munmap(addr: *mut c_void, len: usize) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}

fn last_err() -> io::Error {
    io::Error::last_os_error()
}

/// Mount a filesystem. `data` is an optional mount option string.
pub fn mount_fs(
    source: &str,
    target: &str,
    fstype: &str,
    flags: u64,
    data: Option<&str>,
) -> io::Result<()> {
    let c_source = CString::new(source).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad source"))?;
    let c_target = CString::new(target).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad target"))?;
    let c_type = CString::new(fstype).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad type"))?;
    let c_data = match data {
        Some(d) => Some(CString::new(d).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad data"))?),
        None => None,
    };
    let data_ptr = match &c_data {
        Some(d) => d.as_ptr() as *const c_void,
        None => std::ptr::null(),
    };
    let rc = unsafe { mount(c_source.as_ptr(), c_target.as_ptr(), c_type.as_ptr(), flags, data_ptr) };
    if rc == 0 {
        Ok(())
    } else {
        Err(last_err())
    }
}

pub fn set_hostname(name: &str) -> io::Result<()> {
    let rc = unsafe { sethostname(name.as_ptr() as *const c_char, name.len()) };
    if rc == 0 {
        Ok(())
    } else {
        Err(last_err())
    }
}

/// Load a kernel module with finit_module(2).
pub fn load_module(path: &str) -> io::Result<()> {
    let c_path = CString::new(path).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad path"))?;
    let fd = unsafe { open(c_path.as_ptr(), O_RDONLY) };
    if fd < 0 {
        return Err(last_err());
    }
    let empty = CString::new("").unwrap();
    let rc = unsafe { syscall(SYS_FINIT_MODULE, fd, empty.as_ptr(), 0i32) };
    let err = last_err();
    unsafe {
        close(fd);
    }
    if rc == 0 {
        Ok(())
    } else {
        Err(err)
    }
}

/// Power off or reboot. Does not return.
pub fn reboot_system(howto: c_int) -> ! {
    unsafe {
        sync();
        let _ = reboot(howto);
        loop {
            std::hint::spin_loop();
        }
    }
}

pub fn power_off() -> ! {
    reboot_system(RB_POWER_OFF)
}

pub fn reboot_now() -> ! {
    reboot_system(RB_AUTOBOOT)
}

pub fn open_raw(path: &str, flags: c_int) -> io::Result<c_int> {
    let c_path = CString::new(path).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad path"))?;
    let fd = unsafe { open(c_path.as_ptr(), flags) };
    if fd < 0 {
        Err(last_err())
    } else {
        Ok(fd)
    }
}

pub fn set_nonblocking(fd: c_int) -> io::Result<()> {
    let flags = unsafe { fcntl(fd, F_GETFL) };
    if flags < 0 {
        return Err(last_err());
    }
    let rc = unsafe { fcntl(fd, F_SETFL, flags | O_NONBLOCK) };
    if rc < 0 {
        Err(last_err())
    } else {
        Ok(())
    }
}

pub fn read_raw(fd: c_int, buf: &mut [u8]) -> io::Result<usize> {
    let n = unsafe { read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
    if n < 0 {
        Err(last_err())
    } else {
        Ok(n as usize)
    }
}

pub fn ioctl_raw(fd: c_int, request: u64, arg: *mut c_void) -> io::Result<()> {
    let rc = unsafe { ioctl(fd, request, arg) };
    if rc < 0 {
        Err(last_err())
    } else {
        Ok(())
    }
}

pub fn mmap_shared(fd: c_int, len: usize) -> io::Result<*mut u8> {
    let ptr = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) };
    if ptr == MAP_FAILED {
        Err(last_err())
    } else {
        Ok(ptr as *mut u8)
    }
}
