#![allow(non_camel_case_types)]
#[repr(C)] pub struct statvfs { pub f_bavail: u64, pub f_frsize: u64 }
pub unsafe fn statvfs(_p: *const i8, _s: *mut statvfs) -> i32 { -1 }
