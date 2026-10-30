/// Arms only the current thread's probe trace for an owner integration fixture.
#[cfg(soma_internal_resource_probe)]
pub fn with_resource_probe_trace(name: &str, run: impl FnOnce(&std::path::Path)) {
    let path = super::recorder::imp::trace_fixture::arm_test_trace(name);
    run(&path);
    super::recorder::imp::trace_fixture::disarm_test_trace();
    std::fs::remove_file(path).unwrap();
}
