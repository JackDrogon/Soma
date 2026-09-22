use super::*;

use core::ffi::{c_int, c_longlong, c_uint};

unsafe extern "C" fn append_printf(
    buffer: *mut Buffer,
    format: *const c_char,
    mut arguments: ...
) -> c_int {
    unsafe {
        (*buffer)
            .append_vprintf(format, arguments.clone())
            .unwrap_or(-1)
    }
}

fn logical_bytes(buffer: &Buffer) -> &[u8] {
    if buffer.len() == 0 {
        &[]
    } else {
        buffer.pullup(-1).expect("nonempty buffer did not pull up")
    }
}

fn assert_line(buffer: &mut Buffer, style: evbuffer_eol_style, expected: Option<&[u8]>) {
    let actual = buffer
        .read_line(style)
        .expect("line allocation failed")
        .map(|line| line.as_bytes().to_vec());
    assert_eq!(actual.as_deref(), expected);
}

fn assert_line_bytes(buffer: &mut Buffer, style: evbuffer_eol_style, expected: Option<&[u8]>) {
    let actual = buffer
        .take_line_bytes(style)
        .expect("line allocation failed");
    assert_eq!(actual.as_deref(), expected);
}

#[test]
fn empty_buffer_and_native_pullup_size_rules() {
    let mut buffer = Buffer::new();
    assert_eq!(buffer.len(), 0);
    assert_eq!(buffer.pullup(-1), None);
    assert_eq!(buffer.pullup(-9), None);
    assert_eq!(buffer.pullup(0), None);
    assert_eq!(buffer.pullup(1), None);

    buffer.append(b"abc").expect("append failed");
    assert_eq!(buffer.pullup(-1), Some(&b"abc"[..]));
    assert_eq!(buffer.pullup(-9), Some(&b"abc"[..]));
    assert_eq!(buffer.pullup(1), Some(&b"a"[..]));
    assert_eq!(buffer.pullup(3), Some(&b"abc"[..]));
    assert_eq!(buffer.pullup(4), None);
    assert_eq!(buffer.pullup(0), None);
    drop(buffer);
}

#[test]
fn append_and_clamped_drain_preserve_binary_bytes() {
    let mut buffer = Buffer::new();
    let binary = [0, 0xff, b'x', 0x80, b'\n'];
    buffer.append(&binary[..2]).expect("first append failed");
    buffer.append(&binary[2..]).expect("second append failed");
    assert_eq!(buffer.len(), binary.len());
    assert_eq!(logical_bytes(&buffer), binary);

    buffer.drain(2);
    assert_eq!(logical_bytes(&buffer), &binary[2..]);
    buffer.drain(usize::MAX);
    assert_eq!(buffer.len(), 0);
    assert_eq!(buffer.pullup(-1), None);
}

#[test]
fn fixed_native_readln_stimuli_match_all_five_styles() {
    let mut any = Buffer::new();
    any.append(b"a\r").expect("ANY fragment 1 failed");
    assert_line(&mut any, evbuffer_eol_style::EVBUFFER_EOL_ANY, Some(b"a"));
    any.append(b"\nb").expect("ANY fragment 2 failed");
    assert_line(&mut any, evbuffer_eol_style::EVBUFFER_EOL_ANY, Some(b""));
    assert_line(&mut any, evbuffer_eol_style::EVBUFFER_EOL_ANY, None);
    assert_eq!(logical_bytes(&any), b"b");

    let mut crlf = Buffer::new();
    crlf.append(b"a\r").expect("CRLF fragment 1 failed");
    assert_line(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, None);
    crlf.append(b"\nb\nrest").expect("CRLF fragment 2 failed");
    assert_line(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, Some(b"a"));
    assert_line(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, Some(b"b"));
    assert_line(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, None);
    assert_eq!(logical_bytes(&crlf), b"rest");

    let mut strict = Buffer::new();
    strict.append(b"a\r").expect("STRICT fragment 1 failed");
    assert_line(
        &mut strict,
        evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT,
        None,
    );
    strict
        .append(b"\nb\nc\r\nrest")
        .expect("STRICT fragment 2 failed");
    assert_line(
        &mut strict,
        evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT,
        Some(b"a"),
    );
    assert_line(
        &mut strict,
        evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT,
        Some(b"b\nc"),
    );
    assert_line(
        &mut strict,
        evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT,
        None,
    );
    assert_eq!(logical_bytes(&strict), b"rest");

    let mut lf = Buffer::new();
    lf.append(b"a\r").expect("LF fragment 1 failed");
    assert_line(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, None);
    lf.append(b"\nb\nrest").expect("LF fragment 2 failed");
    assert_line(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, Some(b"a\r"));
    assert_line(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, Some(b"b"));
    assert_line(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, None);
    assert_eq!(logical_bytes(&lf), b"rest");

    let mut nul = Buffer::new();
    nul.append(b"a").expect("NUL fragment 1 failed");
    assert_line(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, None);
    nul.append(&[0, b'b', 0, b'z'])
        .expect("NUL fragment 2 failed");
    assert_line(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, Some(b"a"));
    assert_line(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, Some(b"b"));
    assert_line(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, None);
    assert_eq!(logical_bytes(&nul), b"z");
}

#[test]
fn owned_byte_lines_preserve_bytes_and_all_five_eol_styles() {
    let mut any = Buffer::new();
    any.append(b"a\0b\r\nrest").expect("ANY append failed");
    assert_line_bytes(
        &mut any,
        evbuffer_eol_style::EVBUFFER_EOL_ANY,
        Some(b"a\0b"),
    );
    assert_eq!(any.as_bytes(), b"rest");

    let mut crlf = Buffer::new();
    crlf.append(b"line\r").expect("CRLF fragment 1 failed");
    assert_line_bytes(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, None);
    crlf.append(b"\nrest").expect("CRLF fragment 2 failed");
    assert_line_bytes(
        &mut crlf,
        evbuffer_eol_style::EVBUFFER_EOL_CRLF,
        Some(b"line"),
    );
    assert_eq!(crlf.as_bytes(), b"rest");

    let mut strict = Buffer::new();
    strict.append(b"line\r").expect("STRICT fragment 1 failed");
    assert_line_bytes(
        &mut strict,
        evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT,
        None,
    );
    strict.append(b"\nrest").expect("STRICT fragment 2 failed");
    assert_line_bytes(
        &mut strict,
        evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT,
        Some(b"line"),
    );
    assert_eq!(strict.as_bytes(), b"rest");

    let mut lf = Buffer::new();
    lf.append(b"a\0b\nrest").expect("LF append failed");
    assert_line_bytes(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, Some(b"a\0b"));
    assert_eq!(lf.as_bytes(), b"rest");

    let mut nul = Buffer::new();
    nul.append(b"line\0rest").expect("NUL append failed");
    assert_line_bytes(
        &mut nul,
        evbuffer_eol_style::EVBUFFER_EOL_NUL,
        Some(b"line"),
    );
    assert_eq!(nul.as_bytes(), b"rest");
}

#[test]
fn owned_byte_line_returns_empty_vec_for_an_empty_line() {
    let mut buffer = Buffer::new();
    buffer.append(b"\nrest").expect("append failed");

    let line = buffer
        .take_line_bytes(evbuffer_eol_style::EVBUFFER_EOL_LF)
        .expect("line allocation failed")
        .expect("empty line was not returned");

    assert!(line.is_empty());
    assert_eq!(buffer.as_bytes(), b"rest");
}

#[test]
fn owned_byte_line_allocation_failure_leaves_buffer_unchanged() {
    let mut buffer = Buffer::new();
    buffer
        .append(b"xxline\0bytes\nrest")
        .expect("append failed");
    buffer.drain(2);
    let before = buffer.as_bytes().to_vec();

    buffer.fail_next_line_allocation_for_test();
    assert!(
        buffer
            .take_line_bytes(evbuffer_eol_style::EVBUFFER_EOL_LF)
            .is_err()
    );
    assert_eq!(buffer.as_bytes(), before);

    assert_line_bytes(
        &mut buffer,
        evbuffer_eol_style::EVBUFFER_EOL_LF,
        Some(b"line\0bytes"),
    );
    assert_eq!(buffer.as_bytes(), b"rest");
}

#[test]
fn any_style_consumes_the_current_complete_cr_lf_run() {
    let mut buffer = Buffer::new();
    buffer.append(b"line\r\n\n\rrest\n").expect("append failed");
    assert_line(
        &mut buffer,
        evbuffer_eol_style::EVBUFFER_EOL_ANY,
        Some(b"line"),
    );
    assert_eq!(logical_bytes(&buffer), b"rest\n");
    assert_line(
        &mut buffer,
        evbuffer_eol_style::EVBUFFER_EOL_ANY,
        Some(b"rest"),
    );
    assert_eq!(buffer.len(), 0);
}

#[test]
fn unknown_eol_style_does_not_consume_bytes() {
    let mut buffer = Buffer::new();
    buffer.append(b"line\nrest").expect("append failed");
    assert_line(&mut buffer, evbuffer_eol_style(99), None);
    assert_eq!(logical_bytes(&buffer), b"line\nrest");
}

#[test]
fn empty_line_has_nonnull_malloc_owned_storage() {
    let mut buffer = Buffer::new();
    buffer.append(b"\n").expect("append failed");
    let line = buffer
        .read_line(evbuffer_eol_style::EVBUFFER_EOL_LF)
        .expect("line allocation failed")
        .expect("empty line was not returned");
    assert_eq!(line.len(), 0);
    assert!(line.as_bytes().is_empty());
    assert!(!line.as_ptr().is_null());
    assert_eq!(unsafe { *line.as_ptr() }, 0);
    drop(line);
    assert_eq!(buffer.len(), 0);
}

#[test]
fn raw_line_ownership_can_be_released_with_c_free() {
    let mut buffer = Buffer::new();
    buffer
        .append(&[0xff, 0, 0x80, b'\n'])
        .expect("append failed");
    let line = buffer
        .read_line(evbuffer_eol_style::EVBUFFER_EOL_LF)
        .expect("line allocation failed")
        .expect("line was not returned");
    assert_eq!(line.as_bytes(), &[0xff, 0, 0x80]);

    let (pointer, length) = line.into_raw();
    assert!(!pointer.is_null());
    assert_eq!(length, 3);
    assert_eq!(
        unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) },
        &[0xff, 0, 0x80]
    );
    assert_eq!(unsafe { *pointer.add(length) }, 0);
    unsafe { crate::platform::libc_bindings::free(pointer.cast()) };
}

#[test]
fn append_growth_failures_preserve_logical_contents() {
    let mut fresh = Buffer::new();
    fresh.fail_next_growth_for_test();
    assert!(fresh.append(&[]).is_err());
    assert_eq!(fresh.len(), 0);
    assert_eq!(fresh.storage.capacity(), 0);

    let mut buffer = Buffer::new();
    buffer.append(b"abc").expect("initial append failed");
    buffer.drain(1);
    let before = logical_bytes(&buffer).to_vec();
    let growth = vec![b'x'; buffer.storage.capacity() + 1];
    buffer.fail_next_growth_for_test();
    assert!(buffer.append(&growth).is_err());
    assert_eq!(logical_bytes(&buffer), before);
}

#[test]
fn line_allocation_failure_preserves_complete_line_and_terminator() {
    let mut buffer = Buffer::new();
    buffer.append(b"line\nrest").expect("append failed");
    buffer.fail_next_line_allocation_for_test();
    assert!(
        buffer
            .read_line(evbuffer_eol_style::EVBUFFER_EOL_LF)
            .is_err()
    );
    assert_eq!(logical_bytes(&buffer), b"line\nrest");
    assert_line(
        &mut buffer,
        evbuffer_eol_style::EVBUFFER_EOL_LF,
        Some(b"line"),
    );
    assert_eq!(logical_bytes(&buffer), b"rest");
}

#[test]
fn append_compacts_when_reclaimed_prefix_covers_live_suffix() {
    let mut buffer = Buffer::new();
    buffer.append(&[b'a'; 64]).expect("initial append failed");
    let capacity = buffer.storage.capacity();
    buffer
        .append(&vec![b'b'; capacity - buffer.storage.len()])
        .expect("capacity fill failed");
    let mut expected = logical_bytes(&buffer).to_vec();

    let consumed = buffer.len().div_ceil(2);
    buffer.drain(consumed);
    expected.drain(..consumed);
    let front = buffer.front;

    buffer.append(&[]).expect("empty append failed");
    assert_eq!(buffer.front, front, "empty append compacted storage");

    buffer
        .append(&vec![b'c'; consumed])
        .expect("replacement append failed");
    expected.extend(std::iter::repeat_n(b'c', consumed));
    assert_eq!(buffer.front, 0, "worthwhile compaction did not run");
    assert_eq!(buffer.compacted_bytes, capacity - consumed);
    assert_eq!(buffer.storage.capacity(), capacity);
    assert_eq!(logical_bytes(&buffer), expected);
}

#[test]
fn one_byte_churn_does_not_repeatedly_move_the_large_live_suffix() {
    const LARGE_LIVE_BYTES: usize = 64 * 1024;
    const CHURN_OPERATIONS: usize = 1024;

    let mut buffer = Buffer::new();
    buffer
        .append(&vec![b'a'; LARGE_LIVE_BYTES])
        .expect("initial append failed");
    let initial_capacity = buffer.storage.capacity();
    buffer
        .append(&vec![b'a'; initial_capacity - buffer.len()])
        .expect("capacity fill failed");
    let initial_len = buffer.len();
    let mut appended = Vec::with_capacity(CHURN_OPERATIONS);

    for step in 0..CHURN_OPERATIONS {
        let marker = (step % 251) as u8;
        buffer.drain(1);
        buffer.append(&[marker]).expect("one-byte append failed");
        appended.push(marker);
    }

    assert_eq!(
        buffer.compacted_bytes, 0,
        "one-byte churn moved {} suffix bytes",
        buffer.compacted_bytes
    );
    assert!(buffer.storage.capacity() > initial_capacity);
    assert_eq!(buffer.len(), initial_len);
    assert!(
        logical_bytes(&buffer)[..initial_len - CHURN_OPERATIONS]
            .iter()
            .all(|byte| *byte == b'a')
    );
    assert_eq!(
        &logical_bytes(&buffer)[initial_len - CHURN_OPERATIONS..],
        appended
    );
}

#[test]
fn full_drain_releases_storage_while_already_empty_drain_is_noop() {
    let mut buffer = Buffer::new();
    buffer.append(&[]).expect("fresh empty append failed");
    let empty_capacity = buffer.storage.capacity();
    assert!(empty_capacity > 0);
    buffer.drain(usize::MAX);
    assert_eq!(buffer.storage.capacity(), empty_capacity);

    buffer.append(b"data").expect("data append failed");
    buffer.drain(usize::MAX);
    assert_eq!(buffer.len(), 0);
    assert_eq!(buffer.front, 0);
    assert_eq!(buffer.storage.capacity(), 0);

    buffer.append(b"reuse").expect("reuse append failed");
    assert_eq!(logical_bytes(&buffer), b"reuse");
}

#[test]
fn append_buffer_handles_empty_and_consumed_sources() {
    let mut destination = Buffer::new();
    destination
        .append(b"DST")
        .expect("destination append failed");
    let mut empty = Buffer::new();
    destination
        .append_buffer(&mut empty)
        .expect("empty move failed");
    assert_eq!(logical_bytes(&destination), b"DST");
    assert_eq!(empty.len(), 0);

    let mut source = Buffer::new();
    source.append(b"xxSRC").expect("source append failed");
    source.drain(2);
    destination.drain(1);
    destination
        .append_buffer(&mut source)
        .expect("nonempty move failed");
    assert_eq!(logical_bytes(&destination), b"STSRC");
    assert_eq!(source.len(), 0);
    assert_eq!(source.pullup(-1), None);
}

#[test]
fn reserved_read_commit_keeps_storage_and_consumed_prefix() {
    let mut buffer = Buffer::new();
    buffer.append(b"old-live").expect("initial append failed");
    buffer.drain(4);
    buffer
        .try_reserve_append(16)
        .expect("read reservation failed");
    let pointer = buffer.storage.as_ptr();
    let capacity = buffer.storage.capacity();
    buffer.fail_next_growth_for_test();
    buffer.append_reserved(b"\0new\xff");
    assert_eq!(buffer.as_bytes(), b"live\0new\xff");
    assert_eq!(buffer.storage.as_ptr(), pointer);
    assert_eq!(buffer.storage.capacity(), capacity);
    assert!(buffer.fail_next_growth);
}

#[test]
fn mutable_pullup_uses_the_same_range_rules_and_changes_live_bytes() {
    let mut buffer = Buffer::new();
    buffer.append(b"xxdata").expect("initial append failed");
    buffer.drain(2);
    assert!(buffer.pullup_mut(0).is_none());
    assert!(buffer.pullup_mut(5).is_none());
    buffer.pullup_mut(-1).expect("missing mutable view")[0] = b'D';
    assert_eq!(buffer.as_bytes(), b"Data");
}

#[test]
fn append_buffer_transfers_storage_to_empty_destination() {
    let mut source = Buffer::new();
    source.append(b"xxSRC").expect("source append failed");
    source.drain(2);
    let source_pointer = source.storage.as_ptr();
    let source_capacity = source.storage.capacity();
    let source_front = source.front;

    let mut destination = Buffer::new();
    destination.append(&[]).expect("empty reservation failed");
    destination
        .append_buffer(&mut source)
        .expect("storage transfer failed");

    assert_eq!(logical_bytes(&destination), b"SRC");
    assert_eq!(destination.storage.as_ptr(), source_pointer);
    assert_eq!(destination.storage.capacity(), source_capacity);
    assert_eq!(destination.front, source_front);
    assert_eq!(source.len(), 0);
    assert_eq!(source.front, 0);
}

#[test]
fn append_buffer_growth_failure_preserves_both_logical_buffers() {
    let mut destination = Buffer::new();
    destination
        .append(b"DST")
        .expect("destination append failed");
    destination.storage.shrink_to_fit();
    assert_eq!(destination.storage.capacity(), destination.storage.len());

    let mut source = Buffer::new();
    source.append(b"xxSRC").expect("source append failed");
    source.drain(2);
    let destination_before = logical_bytes(&destination).to_vec();
    let source_before = logical_bytes(&source).to_vec();

    destination.fail_next_growth_for_test();
    assert!(destination.append_buffer(&mut source).is_err());
    assert_eq!(logical_bytes(&destination), destination_before);
    assert_eq!(logical_bytes(&source), source_before);
}

#[test]
fn variadic_append_preserves_c_binary_and_typed_formatting() {
    let mut buffer = Buffer::new();
    let empty_result = unsafe {
        append_printf(
            &raw mut buffer,
            b"%s\0".as_ptr().cast(),
            b"\0".as_ptr().cast::<c_char>(),
        )
    };
    assert_eq!(empty_result, 0);
    assert_eq!(buffer.len(), 0);
    assert!(buffer.storage.capacity() >= 64);

    let binary_result = unsafe {
        append_printf(
            &raw mut buffer,
            b"%s%c%s%c\0".as_ptr().cast(),
            b"A\0".as_ptr().cast::<c_char>(),
            0 as c_int,
            b"B\0".as_ptr().cast::<c_char>(),
            0xff as c_int,
        )
    };
    assert_eq!(binary_result, 4);
    assert_eq!(logical_bytes(&buffer), &[b'A', 0, b'B', 0xff]);

    let mixed_result = unsafe {
        append_printf(
            &raw mut buffer,
            b"%s:%d:%u:%lld\0".as_ptr().cast(),
            b"txt\0".as_ptr().cast::<c_char>(),
            -2 as c_int,
            3 as c_uint,
            4 as c_longlong,
        )
    };
    assert_eq!(mixed_result, 10);
    assert_eq!(
        logical_bytes(&buffer),
        &[
            b'A', 0, b'B', 0xff, b't', b'x', b't', b':', b'-', b'2', b':', b'3', b':', b'4'
        ]
    );
}

#[test]
fn variadic_append_replays_after_growth_and_exposes_percent_n_effects() {
    const OUTPUT_LENGTH: usize = 127;

    let mut buffer = Buffer::new();
    buffer.storage = Vec::with_capacity(128);
    buffer.append(&[b'P'; 64]).expect("prefix append failed");
    assert_eq!(buffer.storage.capacity() - buffer.storage.len(), 64);

    let mut payload = [b'x' as i8; OUTPUT_LENGTH + 1];
    payload[OUTPUT_LENGTH] = 0;
    let result = unsafe {
        append_printf(
            &raw mut buffer,
            b"%s%hhn\0".as_ptr().cast(),
            payload.as_ptr(),
            payload.as_mut_ptr(),
        )
    };

    assert_eq!(result, OUTPUT_LENGTH as c_int);
    assert_eq!(payload[0] as u8, OUTPUT_LENGTH as u8);
    assert_eq!(buffer.len(), 64 + OUTPUT_LENGTH);
    assert_eq!(logical_bytes(&buffer)[64], OUTPUT_LENGTH as u8);
    assert_eq!(logical_bytes(&buffer)[buffer.len() - 1], b'x');
}

#[test]
fn variadic_append_failures_preserve_logical_bytes_at_both_growth_stages() {
    let mut initial = Buffer::new();
    let mut initial_side_effect = -77 as c_int;
    initial.fail_next_growth_for_test();
    let initial_result = unsafe {
        append_printf(
            &raw mut initial,
            b"before%n-after\0".as_ptr().cast(),
            &raw mut initial_side_effect,
        )
    };
    assert_eq!(initial_result, -1);
    assert_eq!(initial_side_effect, -77);
    assert_eq!(initial.len(), 0);
    assert_eq!(initial.storage.capacity(), 0);

    const OUTPUT_LENGTH: usize = 127;
    let mut growth = Buffer::new();
    growth.storage = Vec::with_capacity(128);
    growth.append(&[b'P'; 64]).expect("prefix append failed");
    let before = logical_bytes(&growth).to_vec();
    let mut payload = [b'x' as i8; OUTPUT_LENGTH + 1];
    payload[OUTPUT_LENGTH] = 0;
    growth.fail_next_growth_for_test();
    let growth_result = unsafe {
        append_printf(
            &raw mut growth,
            b"%s%hhn\0".as_ptr().cast(),
            payload.as_ptr(),
            payload.as_mut_ptr(),
        )
    };
    assert_eq!(growth_result, -1);
    assert_eq!(payload[0] as u8, OUTPUT_LENGTH as u8);
    assert_eq!(logical_bytes(&growth), before);
}

#[test]
fn variadic_conversion_error_preserves_existing_bytes_and_libc_errno() {
    const LINUX_EILSEQ: c_int = 84;

    let mut buffer = Buffer::new();
    buffer.append(b"seed").expect("seed append failed");
    unsafe { *crate::platform::libc_bindings::__errno_location() = 0 };

    let result =
        unsafe { append_printf(&raw mut buffer, b"%lc\0".as_ptr().cast(), 0xd800 as c_uint) };

    assert_eq!(result, -1);
    assert_eq!(
        unsafe { *crate::platform::libc_bindings::__errno_location() },
        LINUX_EILSEQ
    );
    assert_eq!(logical_bytes(&buffer), b"seed");
}
