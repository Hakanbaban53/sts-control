//! The package check is the same code in the app, on the network card and on the Pico (`sts-package`); here it is only exposed to C.
//! Used by: `firmware/pico/grblhal/sts17_update.c`.
#![no_std]

extern crate alloc;

use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;
use sts_package::{Identity, Keys, Reject, Role, head_len, open, sha256, this_version};

unsafe extern "C" {
    fn malloc(n: usize) -> *mut c_void;
    fn free(p: *mut c_void);
    fn abort() -> !;
}

struct Heap;

// Safe: requests go to the C library's heap; malloc aligns to 8 bytes and nothing larger is asked for.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.align() > 8 { core::ptr::null_mut() } else { unsafe { malloc(l.size()).cast() } }
    }
    unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
        unsafe { free(p.cast()) }
    }
}

#[global_allocator]
static HEAP: Heap = Heap;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { abort() }
}

/// Software of one card; its length is 0 if the package has none.
#[repr(C)]
#[derive(Default)]
pub struct Part {
    pub len: u32,
    pub sha256: [u8; 32],
}

/// What matters to this board in a package that passed the check.
#[repr(C)]
pub struct Package {
    /// Version text ending in zero.
    pub version: [u8; 25],
    pub main: Part,
    pub head: Part,
}

/// Checks a package header for this board. 0: the header is not complete yet, 1: passed, negative: refused.
///
/// # Safety
/// `head` must be readable for at least `len` bytes and `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sts_check(head: *const u8, len: usize, sale: bool, out: *mut Package) -> i32 {
    let head = unsafe { core::slice::from_raw_parts(head, len) };
    let me = Identity { model: "sts17".into(), board: "r1".into(), sale, counter: this_version().1 };
    let check = || {
        if head_len(head)?.is_none() {
            return Ok(None);
        }
        let m = open(head, &Keys::built_in(), &me)?;
        let part = |r| m.part(r).map(|p| Part { len: p.len, sha256: p.sha256 });
        let main = part(Role::Main).ok_or(Reject::NotPackage)?;
        let mut version = [0; 25];
        version.iter_mut().take(24).zip(m.version.bytes()).for_each(|(o, b)| *o = b);
        Ok(Some(Package { version, main, head: part(Role::Head).unwrap_or_default() }))
    };
    match check() {
        Ok(None) => 0,
        Ok(Some(p)) => {
            unsafe { out.write(p) };
            1
        }
        Err(e) => match e {
            Reject::NotPackage | Reject::Damaged => -1,
            Reject::Signature => -2,
            Reject::Model => -3,
            Reject::Board => -4,
            Reject::Kind => -5,
            Reject::Old => -6,
        },
    }
}

/// Whether the digest of the software in memory is the expected one.
///
/// # Safety
/// `data` must be readable for at least `len` bytes and `want` for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sts_digest_matches(data: *const u8, len: usize, want: *const u8) -> bool {
    let (data, want) = unsafe { (core::slice::from_raw_parts(data, len), core::slice::from_raw_parts(want, 32)) };
    sha256(data)[..] == *want
}
