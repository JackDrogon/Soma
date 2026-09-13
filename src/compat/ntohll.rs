unsafe extern "C" {
    unsafe fn ntohl(__netlong: uint32_t) -> uint32_t;
}
pub type uint32_t = u32;
pub type uint64_t = u64;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ntohll(mut v: uint64_t) -> uint64_t {
    let mut b: uint32_t = 0;
    let mut t: uint32_t = 0;
    b = ntohl((v & 0xffffffff as uint64_t) as uint32_t);
    t = ntohl((v >> 32 as ::core::ffi::c_int) as uint32_t);
    return (b as uint64_t) << 32 as ::core::ffi::c_int | t as uint64_t;
}
