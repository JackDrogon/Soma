use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use crate::app::driver::RoleDriver;
use crate::kernel::identity::{IoEpoch, ResourceId};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::{ModelLink, NativeEndpoint};

pub(crate) fn resource(slot: u32) -> ResourceId {
    ResourceId::new(slot, 1).expect("test resource identity is valid")
}

pub(crate) fn source(slot: u32, epoch: u64) -> ResourceEpoch {
    ResourceEpoch::new(resource(slot), IoEpoch::new(epoch).expect("test epoch is nonzero"))
}

type EndpointEdit<'a> = &'a mut (dyn FnMut(&mut NativeEndpoint) + 'a);

/// Emits an already-collected snapshot under the proof parser's stable prefix.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn emit_native_resource_proof(
    case: &'static str,
    phase: &'static str,
    snapshot: crate::runtime::census::NativeResourceSnapshot,
) {
    println!("native-resource-proof case={case} phase={phase} {}", snapshot.fields());
}

/// Arms only the current thread's probe trace for an owner integration fixture.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn with_resource_probe_trace(name: &str, run: impl FnOnce(&std::path::Path)) {
    let path = super::probe::imp::tests::arm_test_trace(name);
    run(&path);
    super::probe::imp::tests::disarm_test_trace();
    std::fs::remove_file(path).unwrap();
}

/// A role-owned endpoint with the same nonblocking descriptor setup as production creation.
pub(crate) fn pending_endpoint(fd: OwnedFd, read_enabled: bool, write_enabled: bool) -> Box<NativeEndpoint> {
    Box::new(NativeEndpoint::create(fd, ModelLink::Role, read_enabled, write_enabled))
}

/// Read fixture bytes through a real peer and the ordinary endpoint service, without routing owner callbacks.
pub(crate) async fn receive_input(
    driver: &mut RoleDriver,
    mut with_endpoint: impl FnMut(EndpointEdit<'_>),
    peer: &mut UnixStream,
    bytes: &[u8],
) {
    let mut expected_length = bytes.len();
    with_endpoint(&mut |endpoint| {
        expected_length += endpoint
            .ingress()
            .len()
    });
    peer.write_all(bytes)
        .expect("fixture input");
    with_endpoint(&mut |endpoint| {
        let mut io = driver.io_context();
        let (resources, ready) = io
            .io()
            .resources_and_endpoint_ready();
        endpoint.open(resources, ready);
    });
    for _ in 0..16 {
        let mut received = 0;
        with_endpoint(&mut |endpoint| {
            received = endpoint
                .ingress()
                .len()
        });
        if received == expected_length {
            return;
        }
        tokio::time::timeout(Duration::from_millis(250), driver.wait_for_progress())
            .await
            .expect("fixture endpoint made no progress")
            .expect("fixture endpoint progress");
        driver.dispatch_endpoint_turn(|_, source| {
            with_endpoint(&mut |endpoint| {
                if endpoint.is_source(source) {
                    let _ = endpoint.service();
                }
            });
        });
    }
    with_endpoint(&mut |endpoint| {
        assert_eq!(
            endpoint
                .ingress()
                .len(),
            expected_length,
            "fixture input was not read"
        );
    });
}
