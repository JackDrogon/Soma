use super::*;

pub(super) unsafe fn server_client_use_key_table(client: *mut Client, name: Option<&[u8]>) {
    let name = match name {
        Some(name) => BString::from(name),
        None => server_client_get_key_table(client),
    };
    let key_table = KeyTableRef::lookup(&name, true).expect("created key table should exist");
    (&mut *client).set_key_table(key_table);
    let key_table = (&*client)
        .key_table_ref()
        .expect("key table was just assigned");
    let mut activity_time = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    if gettimeofday(&raw mut activity_time, NULL) != 0 {
        crate::fatal!(nix::errno::Errno::last(), "gettimeofday failed");
    }
    key_table
        .table()
        .set_activity_time(activity_time);
}

/// Sets a named key table, or the client's default table when `name` is null.
pub unsafe fn server_client_set_key_table(client: *mut Client, name: *const ::core::ffi::c_char) {
    let name = (!name.is_null()).then(|| c_bytes!(name));
    server_client_use_key_table(client, name);
}
pub(super) unsafe fn server_client_key_table_activity_diff(client: &Client) -> u64 {
    let key_table = client
        .key_table_ref()
        .expect("active client has a key table");
    let key_table_activity = key_table
        .table()
        .activity_time();
    let mut seconds = client
        .activity_time
        .tv_sec
        - key_table_activity.tv_sec;
    let mut microseconds = client
        .activity_time
        .tv_usec
        - key_table_activity.tv_usec;
    if microseconds < 0 {
        seconds -= 1;
        microseconds += 1_000_000;
    }
    // Wraps like C: a negative activity delta is a u64 multiply modulo 2^64.
    let seconds = seconds as u64;
    let milliseconds = microseconds as u64 / 1_000;
    seconds.wrapping_mul(1_000) + milliseconds
}
/// The client's default key table: its session's `key-table` option, or `root`.
pub unsafe fn server_client_get_key_table(client: *mut Client) -> BString {
    let client = &*client;
    let Some(session) = client.session_key() else {
        return BString::from("root");
    };
    let core = client
        .core_handle
        .expect("attached client has no core owner");
    let name = option_string(core.state(), OptionOwner::Session(session), b"key-table");
    if name.is_empty() {
        return BString::from("root");
    }
    name
}
pub(super) unsafe fn server_client_is_default_key_table(client: *mut Client, table: &KeyTable) -> bool {
    let name = server_client_get_key_table(client);
    table.name() == name.as_slice()
}
