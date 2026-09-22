use std::fs::OpenOptions;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use super::{ImmediateControlOutput, control_create_write_target};
use crate::runtime::io::ModelLink;
use crate::runtime::witness::live_counts;

#[test]
fn immediate_outputs_do_not_enter_the_pollable_endpoint_path() {
    let null: OwnedFd = OpenOptions::new()
        .write(true)
        .open("/dev/null")
        .expect("failed to open /dev/null")
        .into();
    let baseline = live_counts().descriptors;
    let (endpoint, immediate) = unsafe { control_create_write_target(null, ModelLink::Role) };
    assert!(endpoint.is_null());
    assert!(!immediate.is_null());
    // No endpoint and no resource root holds this descriptor, so the immediate
    // output is the only thing that can report it.
    assert_eq!(live_counts().descriptors, baseline + 1);
    unsafe {
        drop(Box::<ImmediateControlOutput>::from_raw(immediate.cast()));
    }
    assert_eq!(live_counts().descriptors, baseline);

    let (stream, _peer) = UnixStream::pair().expect("failed to create pollable control output");
    let (endpoint, immediate) =
        unsafe { control_create_write_target(stream.into(), ModelLink::Role) };
    assert!(!endpoint.is_null());
    assert!(immediate.is_null());
    unsafe {
        drop(Box::from_raw(endpoint.get()));
    }
}
