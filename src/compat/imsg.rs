use crate::libc_bindings::{__errno_location, getpid, memset};
use crate::runtime::event;
unsafe extern "C" {
    pub type ibufqueue;
    pub type msgbuf;
    unsafe fn ibuf_open(_: size_t) -> *mut ibuf;
    unsafe fn ibuf_dynamic(_: size_t, _: size_t) -> *mut ibuf;
    unsafe fn ibuf_add(
        _: *mut ibuf,
        _: *const ::core::ffi::c_void,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn ibuf_add_ibuf(_: *mut ibuf, _: *const ibuf) -> ::core::ffi::c_int;
    unsafe fn ibuf_set_h32(_: *mut ibuf, _: size_t, _: uint64_t) -> ::core::ffi::c_int;
    unsafe fn ibuf_set_maxsize(_: *mut ibuf, _: size_t) -> ::core::ffi::c_int;
    unsafe fn ibuf_data(_: *const ibuf) -> *mut ::core::ffi::c_void;
    unsafe fn ibuf_size(_: *const ibuf) -> size_t;
    unsafe fn ibuf_rewind(_: *mut ibuf);
    unsafe fn ibuf_close(_: *mut msgbuf, _: *mut ibuf);
    unsafe fn ibuf_get(
        _: *mut ibuf,
        _: *mut ::core::ffi::c_void,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn ibuf_get_ibuf(_: *mut ibuf, _: size_t, _: *mut ibuf) -> ::core::ffi::c_int;
    unsafe fn ibuf_get_strbuf(
        _: *mut ibuf,
        _: *mut ::core::ffi::c_char,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn ibuf_skip(_: *mut ibuf, _: size_t) -> ::core::ffi::c_int;
    unsafe fn ibuf_free(_: *mut ibuf);
    unsafe fn ibuf_fd_avail(_: *mut ibuf) -> ::core::ffi::c_int;
    unsafe fn ibuf_fd_get(_: *mut ibuf) -> ::core::ffi::c_int;
    unsafe fn ibuf_fd_set(_: *mut ibuf, _: ::core::ffi::c_int);
    unsafe fn msgbuf_new_reader(
        _: size_t,
        _: Option<
            unsafe extern "C" fn(
                *mut ibuf,
                *mut ::core::ffi::c_void,
                *mut ::core::ffi::c_int,
            ) -> *mut ibuf,
        >,
        _: *mut ::core::ffi::c_void,
    ) -> *mut msgbuf;
    unsafe fn msgbuf_free(_: *mut msgbuf);
    unsafe fn msgbuf_queuelen(_: *mut msgbuf) -> uint32_t;
    unsafe fn ibuf_write(_: ::core::ffi::c_int, _: *mut msgbuf) -> ::core::ffi::c_int;
    unsafe fn msgbuf_write(_: ::core::ffi::c_int, _: *mut msgbuf) -> ::core::ffi::c_int;
    unsafe fn ibuf_read(_: ::core::ffi::c_int, _: *mut msgbuf) -> ::core::ffi::c_int;
    unsafe fn msgbuf_read(_: ::core::ffi::c_int, _: *mut msgbuf) -> ::core::ffi::c_int;
    #[cfg(feature = "tokio-backend")]
    unsafe fn ibuf_write_event(
        _: ::core::ffi::c_int,
        _: *mut msgbuf,
        _: *const event,
    ) -> ::core::ffi::c_int;
    #[cfg(feature = "tokio-backend")]
    unsafe fn msgbuf_write_event(
        _: ::core::ffi::c_int,
        _: *mut msgbuf,
        _: *const event,
    ) -> ::core::ffi::c_int;
    #[cfg(feature = "tokio-backend")]
    unsafe fn ibuf_read_event(
        _: ::core::ffi::c_int,
        _: *mut msgbuf,
        _: *const event,
    ) -> ::core::ffi::c_int;
    #[cfg(feature = "tokio-backend")]
    unsafe fn msgbuf_read_event(
        _: ::core::ffi::c_int,
        _: *mut msgbuf,
        _: *const event,
    ) -> ::core::ffi::c_int;
    unsafe fn msgbuf_get(_: *mut msgbuf) -> *mut ibuf;
    unsafe fn ibufq_pop(bufq: *mut ibufqueue) -> *mut ibuf;
    unsafe fn ibufq_push(_: *mut ibufqueue, _: *mut ibuf);
}
pub use crate::libc_bindings::{
    __pid_t, iovec, pid_t, size_t, ssize_t, uint32_t, uint64_t, EBADMSG, EINVAL, ERANGE, NULL,
    UINT32_MAX,
};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct ibuf {
    pub entry: C2Rust_Unnamed,
    pub buf: *mut ::core::ffi::c_uchar,
    pub size: size_t,
    pub max: size_t,
    pub wpos: size_t,
    pub rpos: size_t,
    pub fd: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed {
    pub tqe_next: *mut ibuf,
    pub tqe_prev: *mut *mut ibuf,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct imsgbuf {
    pub w: *mut msgbuf,
    pub pid: pid_t,
    pub maxsize: uint32_t,
    pub fd: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct imsg_hdr {
    pub r#type: uint32_t,
    pub len: uint32_t,
    pub peerid: uint32_t,
    pub pid: uint32_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct imsg {
    pub hdr: imsg_hdr,
    pub data: *mut ::core::ffi::c_void,
    pub buf: *mut ibuf,
}
pub const IMSG_HEADER_SIZE: usize = ::core::mem::size_of::<imsg_hdr>();
pub const MAX_IMSGSIZE: ::core::ffi::c_int = 16384 as ::core::ffi::c_int;
pub const IMSG_ALLOW_FDPASS: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const IMSG_FD_MARK: ::core::ffi::c_uint = 0x80000000 as ::core::ffi::c_uint;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_init(
    mut imsgbuf: *mut imsgbuf,
    mut fd: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    (*imsgbuf).w = msgbuf_new_reader(
        IMSG_HEADER_SIZE,
        Some(
            imsg_parse_hdr
                as unsafe extern "C" fn(
                    *mut ibuf,
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_int,
                ) -> *mut ibuf,
        ),
        imsgbuf as *mut ::core::ffi::c_void,
    );
    if (*imsgbuf).w.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    (*imsgbuf).pid = getpid() as pid_t;
    (*imsgbuf).maxsize = MAX_IMSGSIZE as uint32_t;
    (*imsgbuf).fd = fd;
    (*imsgbuf).flags = 0 as ::core::ffi::c_int;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_allow_fdpass(mut imsgbuf: *mut imsgbuf) {
    (*imsgbuf).flags |= IMSG_ALLOW_FDPASS;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_set_maxsize(
    mut imsgbuf: *mut imsgbuf,
    mut max: uint32_t,
) -> ::core::ffi::c_int {
    if max as usize > (UINT32_MAX as usize).wrapping_sub(IMSG_HEADER_SIZE) {
        *__errno_location() = ERANGE;
        return -1 as ::core::ffi::c_int;
    }
    max = (max as usize).wrapping_add(IMSG_HEADER_SIZE) as uint32_t;
    if max & IMSG_FD_MARK as uint32_t != 0 {
        *__errno_location() = EINVAL;
        return -1 as ::core::ffi::c_int;
    }
    (*imsgbuf).maxsize = max;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_read(mut imsgbuf: *mut imsgbuf) -> ::core::ffi::c_int {
    return imsgbuf_read_inner(imsgbuf, None);
}
#[cfg(feature = "tokio-backend")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_read_event(
    mut imsgbuf: *mut imsgbuf,
    mut owner: *const event,
) -> ::core::ffi::c_int {
    if owner.is_null() {
        *__errno_location() = EINVAL;
        return -1 as ::core::ffi::c_int;
    }
    return imsgbuf_read_inner(imsgbuf, Some(&*owner));
}
unsafe fn imsgbuf_read_inner(
    mut imsgbuf: *mut imsgbuf,
    mut owner: Option<&event>,
) -> ::core::ffi::c_int {
    if (*imsgbuf).flags & IMSG_ALLOW_FDPASS != 0 {
        #[cfg(feature = "tokio-backend")]
        if let Some(owner) = owner {
            return msgbuf_read_event((*imsgbuf).fd, (*imsgbuf).w, owner);
        }
        return msgbuf_read((*imsgbuf).fd, (*imsgbuf).w)
    } else {
        #[cfg(feature = "tokio-backend")]
        if let Some(owner) = owner {
            return ibuf_read_event((*imsgbuf).fd, (*imsgbuf).w, owner);
        }
        return ibuf_read((*imsgbuf).fd, (*imsgbuf).w)
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_write(mut imsgbuf: *mut imsgbuf) -> ::core::ffi::c_int {
    return imsgbuf_write_inner(imsgbuf, None);
}
#[cfg(feature = "tokio-backend")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_write_event(
    mut imsgbuf: *mut imsgbuf,
    mut owner: *const event,
) -> ::core::ffi::c_int {
    if owner.is_null() {
        *__errno_location() = EINVAL;
        return -1 as ::core::ffi::c_int;
    }
    return imsgbuf_write_inner(imsgbuf, Some(&*owner));
}
unsafe fn imsgbuf_write_inner(
    mut imsgbuf: *mut imsgbuf,
    mut owner: Option<&event>,
) -> ::core::ffi::c_int {
    if (*imsgbuf).flags & IMSG_ALLOW_FDPASS != 0 {
        #[cfg(feature = "tokio-backend")]
        if let Some(owner) = owner {
            return msgbuf_write_event((*imsgbuf).fd, (*imsgbuf).w, owner);
        }
        return msgbuf_write((*imsgbuf).fd, (*imsgbuf).w)
    } else {
        #[cfg(feature = "tokio-backend")]
        if let Some(owner) = owner {
            return ibuf_write_event((*imsgbuf).fd, (*imsgbuf).w, owner);
        }
        return ibuf_write((*imsgbuf).fd, (*imsgbuf).w)
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_flush(mut imsgbuf: *mut imsgbuf) -> ::core::ffi::c_int {
    while imsgbuf_queuelen(imsgbuf) > 0 as uint32_t {
        if imsgbuf_write(imsgbuf) == -1 as ::core::ffi::c_int {
            return -1 as ::core::ffi::c_int;
        }
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_clear(mut imsgbuf: *mut imsgbuf) {
    msgbuf_free((*imsgbuf).w);
    (*imsgbuf).w = ::core::ptr::null_mut::<msgbuf>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_queuelen(mut imsgbuf: *mut imsgbuf) -> uint32_t {
    return msgbuf_queuelen((*imsgbuf).w);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsgbuf_get(
    mut imsgbuf: *mut imsgbuf,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut m: imsg = imsg {
        hdr: imsg_hdr {
            r#type: 0,
            len: 0,
            peerid: 0,
            pid: 0,
        },
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        buf: ::core::ptr::null_mut::<ibuf>(),
    };
    let mut buf: *mut ibuf = ::core::ptr::null_mut::<ibuf>();
    buf = msgbuf_get((*imsgbuf).w);
    if buf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if ibuf_get(
        buf,
        &raw mut m.hdr as *mut ::core::ffi::c_void,
        ::core::mem::size_of::<imsg_hdr>(),
    ) == -1 as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    if ibuf_size(buf) != 0 {
        m.data = ibuf_data(buf);
    } else {
        m.data = NULL;
    }
    m.buf = buf;
    m.hdr.len = (m.hdr.len as ::core::ffi::c_uint & !IMSG_FD_MARK) as uint32_t;
    *imsg = m;
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get(
    mut imsgbuf: *mut imsgbuf,
    mut imsg: *mut imsg,
) -> ssize_t {
    let mut rv: ::core::ffi::c_int = 0;
    rv = imsgbuf_get(imsgbuf, imsg);
    if rv != 1 as ::core::ffi::c_int {
        return rv as ssize_t;
    }
    return imsg_get_len(imsg).wrapping_add(IMSG_HEADER_SIZE) as ssize_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_ibufq_pop(
    mut bufq: *mut ibufqueue,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut m: imsg = imsg {
        hdr: imsg_hdr {
            r#type: 0,
            len: 0,
            peerid: 0,
            pid: 0,
        },
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        buf: ::core::ptr::null_mut::<ibuf>(),
    };
    let mut buf: *mut ibuf = ::core::ptr::null_mut::<ibuf>();
    buf = ibufq_pop(bufq);
    if buf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if ibuf_get(
        buf,
        &raw mut m.hdr as *mut ::core::ffi::c_void,
        ::core::mem::size_of::<imsg_hdr>(),
    ) == -1 as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    if ibuf_size(buf) != 0 {
        m.data = ibuf_data(buf);
    } else {
        m.data = NULL;
    }
    m.buf = buf;
    m.hdr.len = (m.hdr.len as ::core::ffi::c_uint & !IMSG_FD_MARK) as uint32_t;
    *imsg = m;
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_ibufq_push(mut bufq: *mut ibufqueue, mut imsg: *mut imsg) {
    ibuf_rewind((*imsg).buf);
    ibufq_push(bufq, (*imsg).buf);
    memset(
        imsg as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<imsg>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get_ibuf(
    mut imsg: *mut imsg,
    mut ibuf: *mut ibuf,
) -> ::core::ffi::c_int {
    if ibuf_size((*imsg).buf) == 0 as size_t {
        *__errno_location() = EBADMSG;
        return -1 as ::core::ffi::c_int;
    }
    return ibuf_get_ibuf((*imsg).buf, ibuf_size((*imsg).buf), ibuf);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get_data(
    mut imsg: *mut imsg,
    mut data: *mut ::core::ffi::c_void,
    mut len: size_t,
) -> ::core::ffi::c_int {
    if len == 0 as size_t {
        *__errno_location() = EINVAL;
        return -1 as ::core::ffi::c_int;
    }
    if ibuf_size((*imsg).buf) != len {
        *__errno_location() = EBADMSG;
        return -1 as ::core::ffi::c_int;
    }
    return ibuf_get((*imsg).buf, data, len);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get_buf(
    mut imsg: *mut imsg,
    mut data: *mut ::core::ffi::c_void,
    mut len: size_t,
) -> ::core::ffi::c_int {
    return ibuf_get((*imsg).buf, data, len);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get_strbuf(
    mut imsg: *mut imsg,
    mut str: *mut ::core::ffi::c_char,
    mut len: size_t,
) -> ::core::ffi::c_int {
    return ibuf_get_strbuf((*imsg).buf, str, len);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get_fd(mut imsg: *mut imsg) -> ::core::ffi::c_int {
    return ibuf_fd_get((*imsg).buf);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get_id(mut imsg: *mut imsg) -> uint32_t {
    return (*imsg).hdr.peerid;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get_len(mut imsg: *mut imsg) -> size_t {
    return ibuf_size((*imsg).buf);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get_pid(mut imsg: *mut imsg) -> pid_t {
    return (*imsg).hdr.pid as pid_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_get_type(mut imsg: *mut imsg) -> uint32_t {
    return (*imsg).hdr.r#type;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_compose(
    mut imsgbuf: *mut imsgbuf,
    mut r#type: uint32_t,
    mut id: uint32_t,
    mut pid: pid_t,
    mut fd: ::core::ffi::c_int,
    mut data: *const ::core::ffi::c_void,
    mut datalen: size_t,
) -> ::core::ffi::c_int {
    let mut wbuf: *mut ibuf = ::core::ptr::null_mut::<ibuf>();
    wbuf = imsg_create(imsgbuf, r#type, id, pid, datalen);
    if !wbuf.is_null() {
        if ibuf_add(wbuf, data, datalen) != -1 as ::core::ffi::c_int {
            ibuf_fd_set(wbuf, fd);
            imsg_close(imsgbuf, wbuf);
            return 1 as ::core::ffi::c_int;
        }
    }
    ibuf_free(wbuf);
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_composev(
    mut imsgbuf: *mut imsgbuf,
    mut r#type: uint32_t,
    mut id: uint32_t,
    mut pid: pid_t,
    mut fd: ::core::ffi::c_int,
    mut iov: *const iovec,
    mut iovcnt: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut wbuf: *mut ibuf = ::core::ptr::null_mut::<ibuf>();
    let mut i: ::core::ffi::c_int = 0;
    let mut datalen: size_t = 0 as size_t;
    i = 0 as ::core::ffi::c_int;
    while i < iovcnt {
        datalen = datalen.wrapping_add((*iov.offset(i as isize)).iov_len);
        i += 1;
    }
    '_fail: {
        wbuf = imsg_create(imsgbuf, r#type, id, pid, datalen);
        if !wbuf.is_null() {
            i = 0 as ::core::ffi::c_int;
            while i < iovcnt {
                if ibuf_add(
                    wbuf,
                    (*iov.offset(i as isize)).iov_base,
                    (*iov.offset(i as isize)).iov_len,
                ) == -1 as ::core::ffi::c_int
                {
                    break '_fail;
                }
                i += 1;
            }
            ibuf_fd_set(wbuf, fd);
            imsg_close(imsgbuf, wbuf);
            return 1 as ::core::ffi::c_int;
        }
    }
    ibuf_free(wbuf);
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_compose_ibuf(
    mut imsgbuf: *mut imsgbuf,
    mut r#type: uint32_t,
    mut id: uint32_t,
    mut pid: pid_t,
    mut buf: *mut ibuf,
) -> ::core::ffi::c_int {
    let mut hdrbuf: *mut ibuf = ::core::ptr::null_mut::<ibuf>();
    let mut hdr: imsg_hdr = imsg_hdr {
        r#type: 0,
        len: 0,
        peerid: 0,
        pid: 0,
    };
    if ibuf_size(buf).wrapping_add(IMSG_HEADER_SIZE) > (*imsgbuf).maxsize as size_t {
        *__errno_location() = ERANGE;
    } else {
        hdr.r#type = r#type;
        hdr.len = ibuf_size(buf).wrapping_add(IMSG_HEADER_SIZE) as uint32_t;
        hdr.peerid = id;
        hdr.pid = pid as uint32_t;
        if hdr.pid == 0 as uint32_t {
            hdr.pid = (*imsgbuf).pid as uint32_t;
        }
        hdrbuf = ibuf_open(IMSG_HEADER_SIZE);
        if !hdrbuf.is_null() {
            if ibuf_add(
                hdrbuf,
                &raw mut hdr as *const ::core::ffi::c_void,
                ::core::mem::size_of::<imsg_hdr>(),
            ) != -1 as ::core::ffi::c_int
            {
                ibuf_close((*imsgbuf).w, hdrbuf);
                ibuf_close((*imsgbuf).w, buf);
                return 1 as ::core::ffi::c_int;
            }
        }
    }
    ibuf_free(buf);
    ibuf_free(hdrbuf);
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_forward(
    mut imsgbuf: *mut imsgbuf,
    mut msg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut wbuf: *mut ibuf = ::core::ptr::null_mut::<ibuf>();
    let mut len: size_t = 0;
    ibuf_rewind((*msg).buf);
    ibuf_skip((*msg).buf, ::core::mem::size_of::<imsg_hdr>());
    len = ibuf_size((*msg).buf);
    wbuf = imsg_create(
        imsgbuf,
        (*msg).hdr.r#type,
        (*msg).hdr.peerid,
        (*msg).hdr.pid as pid_t,
        len,
    );
    if wbuf.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    if len != 0 as size_t {
        if ibuf_add_ibuf(wbuf, (*msg).buf) == -1 as ::core::ffi::c_int {
            ibuf_free(wbuf);
            return -1 as ::core::ffi::c_int;
        }
    }
    imsg_close(imsgbuf, wbuf);
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_create(
    mut imsgbuf: *mut imsgbuf,
    mut r#type: uint32_t,
    mut id: uint32_t,
    mut pid: pid_t,
    mut datalen: size_t,
) -> *mut ibuf {
    let mut wbuf: *mut ibuf = ::core::ptr::null_mut::<ibuf>();
    let mut hdr: imsg_hdr = imsg_hdr {
        r#type: 0,
        len: 0,
        peerid: 0,
        pid: 0,
    };
    datalen = (datalen as ::core::ffi::c_ulong)
        .wrapping_add(IMSG_HEADER_SIZE as ::core::ffi::c_ulong) as size_t;
    if datalen > (*imsgbuf).maxsize as size_t {
        *__errno_location() = ERANGE;
        return ::core::ptr::null_mut::<ibuf>();
    }
    hdr.len = 0 as uint32_t;
    hdr.r#type = r#type;
    hdr.peerid = id;
    hdr.pid = pid as uint32_t;
    if hdr.pid == 0 as uint32_t {
        hdr.pid = (*imsgbuf).pid as uint32_t;
    }
    wbuf = ibuf_dynamic(datalen, (*imsgbuf).maxsize as size_t);
    if !wbuf.is_null() {
        if ibuf_add(
            wbuf,
            &raw mut hdr as *const ::core::ffi::c_void,
            ::core::mem::size_of::<imsg_hdr>(),
        ) != -1 as ::core::ffi::c_int
        {
            return wbuf;
        }
    }
    ibuf_free(wbuf);
    return ::core::ptr::null_mut::<ibuf>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_add(
    mut msg: *mut ibuf,
    mut data: *const ::core::ffi::c_void,
    mut datalen: size_t,
) -> ::core::ffi::c_int {
    if datalen != 0 {
        if ibuf_add(msg, data, datalen) == -1 as ::core::ffi::c_int {
            ibuf_free(msg);
            return -1 as ::core::ffi::c_int;
        }
    }
    return datalen as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_close(mut imsgbuf: *mut imsgbuf, mut msg: *mut ibuf) {
    let mut len: uint32_t = 0;
    len = ibuf_size(msg) as uint32_t;
    if ibuf_fd_avail(msg) != 0 {
        len = (len as ::core::ffi::c_uint | IMSG_FD_MARK) as uint32_t;
    }
    ibuf_set_h32(msg, 4 as size_t, len as uint64_t);
    ibuf_close((*imsgbuf).w, msg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_free(mut imsg: *mut imsg) {
    ibuf_free((*imsg).buf);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn imsg_set_maxsize(
    mut msg: *mut ibuf,
    mut max: size_t,
) -> ::core::ffi::c_int {
    if max > (UINT32_MAX as usize).wrapping_sub(IMSG_HEADER_SIZE) {
        *__errno_location() = ERANGE;
        return -1 as ::core::ffi::c_int;
    }
    return ibuf_set_maxsize(msg, max.wrapping_add(IMSG_HEADER_SIZE));
}
unsafe extern "C" fn imsg_parse_hdr(
    mut buf: *mut ibuf,
    mut arg: *mut ::core::ffi::c_void,
    mut fd: *mut ::core::ffi::c_int,
) -> *mut ibuf {
    let mut imsgbuf: *mut imsgbuf = arg as *mut imsgbuf;
    let mut hdr: imsg_hdr = imsg_hdr {
        r#type: 0,
        len: 0,
        peerid: 0,
        pid: 0,
    };
    let mut b: *mut ibuf = ::core::ptr::null_mut::<ibuf>();
    let mut len: uint32_t = 0;
    if ibuf_get(
        buf,
        &raw mut hdr as *mut ::core::ffi::c_void,
        ::core::mem::size_of::<imsg_hdr>(),
    ) == -1 as ::core::ffi::c_int
    {
        return ::core::ptr::null_mut::<ibuf>();
    }
    len = hdr.len & !(IMSG_FD_MARK as uint32_t);
    if (len as usize) < IMSG_HEADER_SIZE || len > (*imsgbuf).maxsize {
        *__errno_location() = ERANGE;
        return ::core::ptr::null_mut::<ibuf>();
    }
    b = ibuf_open(len as size_t);
    if b.is_null() {
        return ::core::ptr::null_mut::<ibuf>();
    }
    if hdr.len & IMSG_FD_MARK as uint32_t != 0 {
        ibuf_fd_set(b, *fd);
        *fd = -1 as ::core::ffi::c_int;
    }
    return b;
}
