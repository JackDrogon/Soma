use super::*;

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
    assert_line(
        &mut any,
        evbuffer_eol_style::EVBUFFER_EOL_ANY,
        Some(b"a"),
    );
    any.append(b"\nb").expect("ANY fragment 2 failed");
    assert_line(
        &mut any,
        evbuffer_eol_style::EVBUFFER_EOL_ANY,
        Some(b""),
    );
    assert_line(&mut any, evbuffer_eol_style::EVBUFFER_EOL_ANY, None);
    assert_eq!(logical_bytes(&any), b"b");

    let mut crlf = Buffer::new();
    crlf.append(b"a\r").expect("CRLF fragment 1 failed");
    assert_line(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, None);
    crlf.append(b"\nb\nrest").expect("CRLF fragment 2 failed");
    assert_line(
        &mut crlf,
        evbuffer_eol_style::EVBUFFER_EOL_CRLF,
        Some(b"a"),
    );
    assert_line(
        &mut crlf,
        evbuffer_eol_style::EVBUFFER_EOL_CRLF,
        Some(b"b"),
    );
    assert_line(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, None);
    assert_eq!(logical_bytes(&crlf), b"rest");

    let mut strict = Buffer::new();
    strict
        .append(b"a\r")
        .expect("STRICT fragment 1 failed");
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
    assert_line(
        &mut lf,
        evbuffer_eol_style::EVBUFFER_EOL_LF,
        Some(b"a\r"),
    );
    assert_line(
        &mut lf,
        evbuffer_eol_style::EVBUFFER_EOL_LF,
        Some(b"b"),
    );
    assert_line(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, None);
    assert_eq!(logical_bytes(&lf), b"rest");

    let mut nul = Buffer::new();
    nul.append(b"a").expect("NUL fragment 1 failed");
    assert_line(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, None);
    nul.append(&[0, b'b', 0, b'z'])
        .expect("NUL fragment 2 failed");
    assert_line(
        &mut nul,
        evbuffer_eol_style::EVBUFFER_EOL_NUL,
        Some(b"a"),
    );
    assert_line(
        &mut nul,
        evbuffer_eol_style::EVBUFFER_EOL_NUL,
        Some(b"b"),
    );
    assert_line(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, None);
    assert_eq!(logical_bytes(&nul), b"z");
}

#[test]
fn any_style_consumes_the_current_complete_cr_lf_run() {
    let mut buffer = Buffer::new();
    buffer
        .append(b"line\r\n\n\rrest\n")
        .expect("append failed");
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
    assert_eq!(unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) }, &[0xff, 0, 0x80]);
    assert_eq!(unsafe { *pointer.add(length) }, 0);
    unsafe { crate::libc_bindings::free(pointer.cast()) };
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
    buffer
        .append(&[b'a'; 64])
        .expect("initial append failed");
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
    assert!(logical_bytes(&buffer)[..initial_len - CHURN_OPERATIONS]
        .iter()
        .all(|byte| *byte == b'a'));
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
