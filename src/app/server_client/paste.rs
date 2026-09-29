use super::*;

pub(super) const PASTE_TIME_LIMIT_SECONDS: i64 = 5;

pub(super) fn server_client_is_bracket_paste(client: &mut Client, key: Key) -> bool {
    if key.base() == Key::PASTE_START {
        client
            .flags
            .insert(ClientFlags::BRACKET_PASTING);
        client.paste_time = current_time();
        crate::log_debug!("{}: bracket paste on", LogBytes(client.name()));
        return false;
    }
    if key.base() == Key::PASTE_END {
        client
            .flags
            .remove(ClientFlags::BRACKET_PASTING);
        crate::log_debug!("{}: bracket paste off", LogBytes(client.name()));
        return false;
    }
    client
        .flags
        .intersects(ClientFlags::BRACKET_PASTING)
}
pub(super) unsafe fn server_client_is_assume_paste(client: &mut Client) -> bool {
    if client
        .flags
        .intersects(ClientFlags::BRACKET_PASTING)
    {
        return false;
    }
    let core = client
        .core_handle
        .expect("attached client has no core owner");
    let owner = OptionOwner::Session(
        client
            .session_key()
            .expect("attached client has no session key"),
    );
    let threshold = option_number(core.state(), owner, b"assume-paste-time");
    if threshold == 0 {
        return false;
    }
    if client
        .tty
        .term()
        .has(TtyCode::TTYC_ENBP)
    {
        return false;
    }
    let mut seconds = client
        .activity_time
        .tv_sec
        - client
            .last_activity_time
            .tv_sec;
    let mut microseconds = client
        .activity_time
        .tv_usec
        - client
            .last_activity_time
            .tv_usec;
    if microseconds < 0 {
        seconds -= 1;
        microseconds += 1_000_000;
    }
    if seconds == 0 && microseconds < threshold * 1_000 {
        if client
            .flags
            .intersects(ClientFlags::ASSUME_PASTING)
        {
            return true;
        }
        client
            .flags
            .insert(ClientFlags::ASSUME_PASTING);
        client.paste_time = current_time();
        crate::log_debug!("{}: assume paste on", LogBytes(client.name()));
        return false;
    }
    if client
        .flags
        .intersects(ClientFlags::ASSUME_PASTING)
    {
        client
            .flags
            .remove(ClientFlags::ASSUME_PASTING);
        crate::log_debug!("{}: assume paste off", LogBytes(client.name()));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bracket_paste_delimiters_toggle_the_client_state() {
        let _core = crate::app::core::test_core();
        let mut client = Client::empty();

        assert!(!server_client_is_bracket_paste(&mut client, Key::PASTE_START));
        assert!(server_client_is_bracket_paste(&mut client, Key::from_char('x')));
        assert!(!server_client_is_bracket_paste(&mut client, Key::PASTE_END));
        assert!(
            !client
                .flags
                .contains(ClientFlags::BRACKET_PASTING)
        );
    }
}
