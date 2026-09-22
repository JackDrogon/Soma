use super::{append_control_output_bytes, control_wait_exit_line, new_control_output_message};
use crate::runtime::buffer::Buffer;

#[test]
fn output_encoding_preserves_binary_bytes_and_octal_escaping() {
    let mut message = new_control_output_message(7, 0, false);
    append_control_output_bytes(&mut message, b"A\0\n\\\x1f \x7f\xff");

    assert_eq!(message, b"%output %7 A\\000\\012\\134\\037 \x7f\xff");
}

#[test]
fn extended_output_accumulates_chunks_under_one_header() {
    let mut message = new_control_output_message(42, 1234, true);
    append_control_output_bytes(&mut message, b"first");
    append_control_output_bytes(&mut message, b"\nsecond");

    assert_eq!(message, b"%extended-output %42 1234 : first\\012second");
}

#[test]
fn wait_exit_lines_preserve_split_non_utf8_and_stop_on_empty_line() {
    let mut buffer = Buffer::new();
    buffer.append(b"\xffsplit").unwrap();
    assert!(!control_wait_exit_line(&mut buffer).unwrap());
    assert_eq!(buffer.as_bytes(), b"\xffsplit");

    buffer.append(b"\nnext\n").unwrap();
    assert!(!control_wait_exit_line(&mut buffer).unwrap());
    assert_eq!(buffer.len(), 0);

    buffer.append(b"\nremaining").unwrap();
    assert!(control_wait_exit_line(&mut buffer).unwrap());
    assert_eq!(buffer.as_bytes(), b"remaining");
}
