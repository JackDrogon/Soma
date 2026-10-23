/// The part of `message` that a C string exposes: everything before the first
/// NUL byte.
///
/// `xvasprintf` produced a C string, so every sink that took its result already
/// ended the message here. Sinks that keep that contract apply this rule
/// explicitly instead of relying on a later `CStr` conversion.
pub fn c_string_bytes(message: &[u8]) -> &[u8] {
    match message
        .iter()
        .position(|&byte| byte == 0)
    {
        Some(end) => &message[..end],
        None => message,
    }
}
