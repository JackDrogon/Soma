use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::Duration;

use core::ffi::{c_int, c_short, c_void};

use super::*;
use crate::libc_bindings::EINVAL;
use crate::runtime::event;

#[derive(Default)]
struct CallbackRecord {
    calls: usize,
    masks: Vec<c_short>,
}

unsafe extern "C" fn record_callback(_: c_int, mask: c_short, argument: *mut c_void) {
    let record = unsafe { &mut *argument.cast::<CallbackRecord>() };
    record.calls += 1;
    record.masks.push(mask);
}

fn socketpair() -> io::Result<(UnixStream, UnixStream)> {
    let (reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    writer.set_nonblocking(true)?;
    Ok((reader, writer))
}

#[test]
fn shared_identity_is_reused_and_stale_handles_are_rejected() -> io::Result<()> {
    let host = EventHost::new()?;
    let mut first = event::ZERO;
    // SAFETY: no callback or descriptor is registered for this identity-only event.
    unsafe { host.initialize(
        &mut first,
        -1,
        0,
        None,
        std::ptr::null_mut(),
    ) }?;
    let stale = first;
    host.release(&mut first);

    let mut second = event::ZERO;
    // SAFETY: no callback or descriptor is registered for this identity-only event.
    unsafe { host.initialize(
        &mut second,
        -1,
        0,
        None,
        std::ptr::null_mut(),
    ) }?;
    assert_eq!(second.token.slot, stale.token.slot);
    assert_eq!(second.token.generation, stale.token.generation + 1);
    assert!(!host.initialized(&stale));
    assert!(host.initialized(&second));
    host.release(&mut second);
    assert_eq!(host.live_counts(), (0, 0, 0));
    Ok(())
}

#[test]
fn real_nonblocking_socket_readiness_dispatches_synchronously() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, mut writer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let mut watched = event::ZERO;
    // SAFETY: the nonblocking reader and callback record outlive release below.
    unsafe { host.initialize(
        &mut watched,
        reader.as_raw_fd(),
        EV_READ,
        Some(record_callback),
        (&raw mut record).cast(),
    ) }?;
    host.arm(&watched, None)?;
    writer.write_all(b"ready")?;

    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(record.calls, 1);
    assert_eq!(record.masks, [EV_READ]);
    assert_eq!(host.pending(&watched, EV_READ), 0);
    assert!(host.initialized(&watched));

    host.release(&mut watched);
    Ok(())
}

#[test]
fn canceled_and_rearmed_virtual_deadlines_do_not_deliver_old_generation() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let mut record = CallbackRecord::default();
    let mut timer = event::ZERO;
    // SAFETY: the callback record outlives the timer and its explicit release.
    unsafe { host.initialize(
        &mut timer,
        -1,
        EV_TIMEOUT,
        Some(record_callback),
        (&raw mut record).cast(),
    ) }?;
    host.arm(&timer, Some(Duration::from_secs(10)))?;
    host.advance_for_test(Duration::from_secs(5));
    host.arm(&timer, Some(Duration::from_secs(10)))?;
    host.advance_for_test(Duration::from_secs(5));
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    assert_eq!(record.calls, 0);
    host.advance_for_test(Duration::from_secs(5));
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(record.calls, 1);

    host.release(&mut timer);
    Ok(())
}

#[test]
fn try_io_clears_only_after_a_real_would_block() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, mut writer) = socketpair()?;
    let mut watched = event::ZERO;
    // SAFETY: the nonblocking reader remains open through release; no callback is installed.
    unsafe { host.initialize(
        &mut watched,
        reader.as_raw_fd(),
        EV_READ | EV_WRITE | EV_PERSIST,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.arm(&watched, None)?;
    writer.write_all(b"x")?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);

    let mut closure_calls = 0;
    let mut byte = [0; 1];
    assert_eq!(
        host.try_io(&watched, IoDirection::Read, |fd| {
            closure_calls += 1;
            let mut reader = fd;
            reader.read(&mut byte)
        })?,
        1
    );
    assert_eq!(byte, [b'x']);
    assert_eq!(
        host.try_io(&watched, IoDirection::Read, |fd| {
            closure_calls += 1;
            let mut reader = fd;
            reader.read(&mut byte)
        })
        .expect_err("empty socket read did not return WouldBlock")
        .kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(closure_calls, 2);
    assert_eq!(
        host.try_io(&watched, IoDirection::Read, |_| {
            closure_calls += 1;
            Ok(0)
        })
        .expect_err("read readiness was not cleared")
        .kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(closure_calls, 2, "closure ran without cached readiness");

    let mut write_calls = 0;
    host.try_io(&watched, IoDirection::Write, |fd| {
        write_calls += 1;
        let mut stream = fd;
        stream.write(b"y")
    })?;
    assert_eq!(write_calls, 1, "clearing read also cleared write readiness");

    host.release(&mut watched);
    Ok(())
}

struct OrderedCallback {
    trace: *mut Vec<char>,
    name: char,
    masks: *mut Vec<(char, c_short)>,
}

unsafe extern "C" fn ordered_callback(_: c_int, mask: c_short, argument: *mut c_void) {
    let callback = unsafe { &mut *argument.cast::<OrderedCallback>() };
    unsafe {
        (*callback.trace).push(callback.name);
        (*callback.masks).push((callback.name, mask));
    }
}

unsafe fn initialize_ordered(
    host: &EventHost,
    owner: &mut event,
    fd: c_int,
    interests: c_short,
    callback: &mut OrderedCallback,
) -> io::Result<()> {
    // SAFETY: forwarded callback state and descriptor lifetime are the caller's contract.
    unsafe { host.initialize(
        owner,
        fd,
        interests,
        Some(ordered_callback),
        (callback as *mut OrderedCallback).cast(),
    ) }
}

#[test]
fn same_fd_watchers_follow_native_head_insertion_and_merge_directions() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, mut writer) = socketpair()?;
    let mut trace = Vec::new();
    let mut masks = Vec::new();
    let mut a = event::ZERO;
    let mut b = event::ZERO;
    let mut c = event::ZERO;
    let mut a_cb = OrderedCallback { trace: &raw mut trace, name: 'A', masks: &raw mut masks };
    let mut b_cb = OrderedCallback { trace: &raw mut trace, name: 'B', masks: &raw mut masks };
    let mut c_cb = OrderedCallback { trace: &raw mut trace, name: 'C', masks: &raw mut masks };
    for (owner, callback) in [(&mut a, &mut a_cb), (&mut b, &mut b_cb)] {
        // SAFETY: each callback state and the nonblocking reader outlive explicit release.
        unsafe { initialize_ordered(
            &host,
            owner,
            reader.as_raw_fd(),
            EV_READ | EV_PERSIST,
            callback,
        ) }?;
        host.arm(owner, None)?;
    }
    writer.write_all(b"x")?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['B', 'A']);

    trace.clear();
    // SAFETY: callback state and the nonblocking reader outlive explicit release.
    unsafe { initialize_ordered(
        &host,
        &mut c,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        &mut c_cb,
    ) }?;
    host.arm(&c, None)?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['C', 'B', 'A']);

    trace.clear();
    host.arm(&b, None)?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['C', 'B', 'A'], "pending rearm moved B");

    trace.clear();
    host.disarm(&b)?;
    host.arm(&b, None)?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['B', 'C', 'A']);
    assert_eq!(host.live_counts().1, 1, "same FD had multiple registrations");

    host.release(&mut a);
    host.release(&mut b);
    host.release(&mut c);

    let (reader, mut writer) = socketpair()?;
    trace.clear();
    masks.clear();
    let mut read_event = event::ZERO;
    let mut write_event = event::ZERO;
    let mut both_event = event::ZERO;
    let mut read_cb = OrderedCallback { trace: &raw mut trace, name: 'R', masks: &raw mut masks };
    let mut write_cb = OrderedCallback { trace: &raw mut trace, name: 'W', masks: &raw mut masks };
    let mut both_cb = OrderedCallback { trace: &raw mut trace, name: 'B', masks: &raw mut masks };
    for (owner, interests, callback) in [
        (&mut read_event, EV_READ | EV_PERSIST, &mut read_cb),
        (&mut write_event, EV_WRITE | EV_PERSIST, &mut write_cb),
        (&mut both_event, EV_READ | EV_WRITE | EV_PERSIST, &mut both_cb),
    ] {
        // SAFETY: each callback state and the nonblocking reader outlive explicit release.
        unsafe { initialize_ordered(&host, owner, reader.as_raw_fd(), interests, callback) }?;
        host.arm(owner, None)?;
    }
    writer.write_all(b"x")?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['B', 'W', 'R']);
    assert_eq!(masks, [('B', EV_READ | EV_WRITE), ('W', EV_WRITE), ('R', EV_READ)]);
    for owner in [&mut read_event, &mut write_event, &mut both_event] {
        host.release(owner);
    }
    Ok(())
}

struct HeldRearmState {
    host: *const EventHost,
    owner: *const event,
    trace: *mut Vec<char>,
    masks: *mut Vec<(char, c_short)>,
    trigger: c_short,
    timeout: Option<Duration>,
    rearms: usize,
}

unsafe extern "C" fn rearm_held_a(_: c_int, mask: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<HeldRearmState>() };
    unsafe {
        (*state.trace).push('A');
        (*state.masks).push(('A', mask));
    }
    if state.rearms != 0 || mask & state.trigger == 0 {
        return;
    }

    state.rearms += 1;
    let host = unsafe { &*state.host };
    let owner = unsafe { &*state.owner };
    host.arm(owner, state.timeout).expect("held A rearm failed");
}

#[test]
fn held_binding_callback_rearm_moves_subscriber_to_native_head() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, mut writer) = socketpair()?;
    let mut trace = Vec::new();
    let mut masks = Vec::new();
    let mut a = event::ZERO;
    let mut b = event::ZERO;
    let mut a_state = HeldRearmState {
        host: &raw const host,
        owner: std::ptr::null(),
        trace: &raw mut trace,
        masks: &raw mut masks,
        trigger: EV_READ,
        timeout: None,
        rearms: 0,
    };
    let mut b_callback = OrderedCallback {
        trace: &raw mut trace,
        name: 'B',
        masks: &raw mut masks,
    };
    // SAFETY: A's callback state and the nonblocking reader outlive both dispatch turns.
    unsafe { host.initialize(
        &mut a,
        reader.as_raw_fd(),
        EV_READ,
        Some(rearm_held_a),
        (&raw mut a_state).cast(),
    ) }?;
    a_state.owner = &raw const a;
    host.arm(&a, None)?;
    // SAFETY: B's callback state and the nonblocking reader outlive explicit release.
    unsafe { initialize_ordered(
        &host,
        &mut b,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        &mut b_callback,
    ) }?;
    host.arm(&b, None)?;
    writer.write_all(b"x")?;

    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['B', 'A']);
    assert_eq!(masks, [('B', EV_READ), ('A', EV_READ)]);

    trace.clear();
    masks.clear();
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['A', 'B']);
    assert_eq!(masks, [('A', EV_READ), ('B', EV_READ)]);
    assert_eq!(a_state.rearms, 1);

    host.release(&mut a);
    host.release(&mut b);
    Ok(())
}

#[test]
fn held_binding_timer_expiry_rearm_moves_subscriber_to_native_head() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, mut writer) = socketpair()?;
    let mut trace = Vec::new();
    let mut masks = Vec::new();
    let mut a = event::ZERO;
    let mut b = event::ZERO;
    let mut a_state = HeldRearmState {
        host: &raw const host,
        owner: std::ptr::null(),
        trace: &raw mut trace,
        masks: &raw mut masks,
        trigger: EV_TIMEOUT,
        timeout: Some(Duration::from_secs(3600)),
        rearms: 0,
    };
    let mut b_callback = OrderedCallback {
        trace: &raw mut trace,
        name: 'B',
        masks: &raw mut masks,
    };
    // SAFETY: A's callback state and the nonblocking reader outlive expiry and I/O dispatch.
    unsafe { host.initialize(
        &mut a,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        Some(rearm_held_a),
        (&raw mut a_state).cast(),
    ) }?;
    a_state.owner = &raw const a;
    host.arm(&a, Some(Duration::from_millis(10)))?;
    // SAFETY: B's callback state and the nonblocking reader outlive explicit release.
    unsafe { initialize_ordered(
        &host,
        &mut b,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        &mut b_callback,
    ) }?;
    host.arm(&b, None)?;

    host.advance_for_test(Duration::from_millis(10));
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['A']);
    assert_eq!(masks, [('A', EV_TIMEOUT)]);
    assert_eq!(a_state.rearms, 1);

    trace.clear();
    masks.clear();
    writer.write_all(b"x")?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['A', 'B']);
    assert_eq!(masks, [('A', EV_READ), ('B', EV_READ)]);

    host.release(&mut a);
    host.release(&mut b);
    Ok(())
}

struct DeleteState {
    host: *const EventHost,
    victim: *const event,
    trace: *mut Vec<char>,
}

unsafe extern "C" fn delete_victim(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<DeleteState>() };
    unsafe { (*state.trace).push('K') };
    let host = unsafe { &*state.host };
    let victim = unsafe { &*state.victim };
    host.disarm(victim).expect("killer failed to disarm victim");
}

#[test]
fn manual_activation_precedes_ready_and_can_cancel_queued_victim() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, mut writer) = socketpair()?;
    let mut trace = Vec::new();
    let mut masks = Vec::new();
    let mut manual = event::ZERO;
    let mut ready = event::ZERO;
    let mut manual_cb = OrderedCallback { trace: &raw mut trace, name: 'M', masks: &raw mut masks };
    let mut ready_cb = OrderedCallback { trace: &raw mut trace, name: 'F', masks: &raw mut masks };
    // SAFETY: callback states outlive dispatch and explicit release.
    unsafe { initialize_ordered(&host, &mut manual, -1, 0, &mut manual_cb) }?;
    // SAFETY: callback state and the nonblocking reader outlive explicit release.
    unsafe { initialize_ordered(
        &host,
        &mut ready,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        &mut ready_cb,
    ) }?;
    host.arm(&ready, None)?;
    host.activate(&manual, EV_TIMEOUT, 1)?;
    writer.write_all(b"x")?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['M', 'F']);

    host.release(&mut manual);
    host.release(&mut ready);

    trace.clear();
    let mut killer = event::ZERO;
    let mut victim = event::ZERO;
    let mut victim_cb = OrderedCallback { trace: &raw mut trace, name: 'V', masks: &raw mut masks };
    // SAFETY: callback state and the nonblocking reader outlive explicit release.
    unsafe { initialize_ordered(
        &host,
        &mut victim,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        &mut victim_cb,
    ) }?;
    host.arm(&victim, None)?;
    let mut delete = DeleteState {
        host: &raw const host,
        victim: &raw const victim,
        trace: &raw mut trace,
    };
    // SAFETY: delete state and its referenced host/event/trace outlive dispatch.
    unsafe { host.initialize(
        &mut killer,
        -1,
        0,
        Some(delete_victim),
        (&raw mut delete).cast(),
    ) }?;
    host.activate(&killer, EV_TIMEOUT, 1)?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['K']);
    assert_eq!(host.pending(&victim, EV_READ), 0);

    for owner in [&mut killer, &mut victim] {
        host.release(owner);
    }
    Ok(())
}

struct SignalRearmState {
    host: *const EventHost,
    owner: *const event,
    trace: *mut Vec<char>,
    calls: usize,
    delete_first: bool,
}

unsafe extern "C" fn signal_rearm(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<SignalRearmState>() };
    state.calls += 1;
    unsafe { (*state.trace).push('S') };
    if state.calls != 1 {
        return;
    }
    let host = unsafe { &*state.host };
    let owner = unsafe { &*state.owner };
    if state.delete_first {
        host.disarm(owner).expect("signal delete failed");
    }
    host.arm(owner, None).expect("signal add failed");
}

#[test]
fn activation_merging_counting_and_rearm_match_native_sequences() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let mut trace = Vec::new();
    let mut masks = Vec::new();
    let mut normal = event::ZERO;
    let mut marker = event::ZERO;
    let mut normal_cb = OrderedCallback { trace: &raw mut trace, name: 'N', masks: &raw mut masks };
    let mut marker_cb = OrderedCallback { trace: &raw mut trace, name: 'M', masks: &raw mut masks };
    // SAFETY: callback states outlive every activation and explicit release.
    unsafe { initialize_ordered(&host, &mut normal, -1, 0, &mut normal_cb) }?;
    // SAFETY: callback states outlive every activation and explicit release.
    unsafe { initialize_ordered(&host, &mut marker, -1, 0, &mut marker_cb) }?;
    host.activate(&normal, EV_READ, 1)?;
    host.activate(&marker, EV_TIMEOUT, 1)?;
    host.activate(&normal, EV_WRITE, 7)?;
    host.activate(&normal, EV_TIMEOUT, 2)?;
    assert_eq!(host.pending(&normal, EV_READ | EV_WRITE | EV_TIMEOUT), 7);
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(trace, ['N', 'M']);
    assert_eq!(masks[0], ('N', 7));

    for delete_first in [false, true] {
        trace.clear();
        masks.clear();
        let mut signal = event::ZERO;
        let mut signal_state = SignalRearmState {
            host: &raw const host,
            owner: std::ptr::null(),
            trace: &raw mut trace,
            calls: 0,
            delete_first,
        };
        // SAFETY: counted callback state and all referenced values outlive release.
        unsafe { host.initialize(
            &mut signal,
            10,
            EV_SIGNAL | EV_PERSIST,
            Some(signal_rearm),
            (&raw mut signal_state).cast(),
        ) }?;
        signal_state.owner = &raw const signal;
        host.arm(&signal, None)?;
        host.activate(&signal, EV_SIGNAL, 3)?;
        host.activate(&marker, EV_TIMEOUT, 1)?;
        host.activate(&signal, EV_READ, 1)?;
        host.event_loop(WaitMode::NonBlock)?;
        assert_eq!(
            trace,
            if delete_first { vec!['S', 'M'] } else { vec!['S', 'S', 'S', 'M'] }
        );
        assert_eq!(signal_state.calls, if delete_first { 1 } else { 3 });
        assert_eq!(host.pending(&signal, EV_SIGNAL), EV_SIGNAL);
        host.release(&mut signal);
    }

    trace.clear();
    host.activate(&normal, EV_READ, 1)?;
    host.activate(&marker, EV_TIMEOUT, 1)?;
    host.arm(&normal, None)?;
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(trace, ['N', 'M'], "NULL rearm canceled queued read");

    trace.clear();
    host.activate(&normal, EV_READ, 1)?;
    host.activate(&marker, EV_TIMEOUT, 1)?;
    host.arm(&normal, Some(Duration::from_secs(3600)))?;
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(trace, ['N', 'M'], "timeout rearm canceled queued read");

    trace.clear();
    host.activate(&normal, EV_TIMEOUT, 1)?;
    host.activate(&marker, EV_TIMEOUT, 1)?;
    host.arm(&normal, Some(Duration::from_secs(3600)))?;
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(trace, ['M'], "timeout rearm retained queued timeout");
    assert_eq!(host.pending(&normal, EV_TIMEOUT), EV_TIMEOUT);

    host.release(&mut normal);
    host.release(&mut marker);
    Ok(())
}

struct TurnState {
    host: *const EventHost,
    owner: *const event,
    trace: *mut Vec<char>,
    calls: usize,
}

unsafe extern "C" fn once_callback(_: c_int, _: c_short, argument: *mut c_void) {
    unsafe { (*argument.cast::<Vec<char>>()).push('O') };
}

unsafe extern "C" fn turn_timer(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<TurnState>() };
    state.calls += 1;
    unsafe { (*state.trace).push('S') };
    if state.calls == 1 {
        let host = unsafe { &*state.host };
        let owner = unsafe { &*state.owner };
        host.arm(owner, Some(Duration::ZERO)).expect("zero rearm failed");
        // SAFETY: the trace pointer remains valid through same-turn one-shot dispatch.
        unsafe { host.schedule_once(
            -1,
            EV_TIMEOUT,
            Some(once_callback),
            state.trace.cast(),
            None,
        ) }
        .expect("immediate once failed");
    }
}

#[test]
fn immediate_once_runs_later_same_turn_while_zero_rearm_waits_next_turn() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let mut trace = Vec::new();
    let mut timer = event::ZERO;
    let mut state = TurnState {
        host: &raw const host,
        owner: std::ptr::null(),
        trace: &raw mut trace,
        calls: 0,
    };
    // SAFETY: turn state and all referenced values outlive timer release.
    unsafe { host.initialize(
        &mut timer,
        -1,
        EV_TIMEOUT,
        Some(turn_timer),
        (&raw mut state).cast(),
    ) }?;
    state.owner = &raw const timer;
    host.arm(&timer, Some(Duration::ZERO))?;
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(trace, ['S', 'O']);
    assert_eq!(host.pending(&timer, EV_TIMEOUT), EV_TIMEOUT);
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(trace, ['S', 'O', 'S']);
    assert_eq!(host.live_counts().0, 1, "one-shot owner was retained");
    host.release(&mut timer);
    Ok(())
}

struct SelfFreeState {
    host: *const EventHost,
    owner: *mut event,
    calls: usize,
}

unsafe extern "C" fn self_free(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<SelfFreeState>() };
    state.calls += 1;
    unsafe { (&*state.host).release(&mut *state.owner) };
}

struct RecursiveState {
    host: *const EventHost,
    rejected: bool,
}

unsafe extern "C" fn recursive_loop(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<RecursiveState>() };
    state.rejected = unsafe { (&*state.host).event_loop(WaitMode::NonBlock).is_err() };
}

#[test]
fn callbacks_may_self_free_and_recursive_loop_is_rejected() -> io::Result<()> {
    let host = EventHost::new()?;
    let mut owner = event::ZERO;
    let mut state = SelfFreeState { host: &raw const host, owner: &raw mut owner, calls: 0 };
    // SAFETY: self-free state and owner remain valid through the callback that releases it.
    unsafe { host.initialize(&mut owner, -1, 0, Some(self_free), (&raw mut state).cast()) }?;
    host.activate(&owner, EV_TIMEOUT, 1)?;
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(state.calls, 1);
    assert_eq!(owner.token, event::ZERO.token);
    assert_eq!(host.live_counts(), (0, 0, 0));

    let mut released_record = CallbackRecord::default();
    let mut released = event::ZERO;
    // SAFETY: callback storage outlives cancellation and no dispatch follows release.
    unsafe { host.initialize(
        &mut released,
        -1,
        0,
        Some(record_callback),
        (&raw mut released_record).cast(),
    ) }?;
    host.activate(&released, EV_TIMEOUT, 1)?;
    host.release(&mut released);
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    assert_eq!(released_record.calls, 0, "released owner callback was delivered");

    let mut recursive = event::ZERO;
    let mut recursive_state = RecursiveState { host: &raw const host, rejected: false };
    // SAFETY: recursive-loop state and host outlive synchronous dispatch.
    unsafe { host.initialize(
        &mut recursive,
        -1,
        0,
        Some(recursive_loop),
        (&raw mut recursive_state).cast(),
    ) }?;
    host.activate(&recursive, EV_TIMEOUT, 1)?;
    host.event_loop(WaitMode::NonBlock)?;
    assert!(recursive_state.rejected);
    host.release(&mut recursive);
    Ok(())
}

struct IoCallbackState {
    host: *const EventHost,
    owner: *const event,
    byte: u8,
    result: Option<io::Result<usize>>,
}

unsafe extern "C" fn read_in_callback(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<IoCallbackState>() };
    let host = unsafe { &*state.host };
    let owner = unsafe { &*state.owner };
    let mut byte = [0];
    state.result = Some(host.try_io(owner, IoDirection::Read, |fd| {
        let mut stream = fd;
        let result = stream.read(&mut byte);
        state.byte = byte[0];
        result
    }));
}

#[test]
fn nonpersistent_callback_retains_real_io_boundary_until_return() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, mut writer) = socketpair()?;
    let mut watched = event::ZERO;
    let mut state = IoCallbackState {
        host: &raw const host,
        owner: std::ptr::null(),
        byte: 0,
        result: None,
    };
    // SAFETY: the reader and callback state outlive synchronous dispatch and release.
    unsafe { host.initialize(
        &mut watched,
        reader.as_raw_fd(),
        EV_READ,
        Some(read_in_callback),
        (&raw mut state).cast(),
    ) }?;
    state.owner = &raw const watched;
    host.arm(&watched, None)?;
    writer.write_all(b"q")?;
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(state.result.take().expect("callback did not run")?, 1);
    assert_eq!(state.byte, b'q');
    assert_eq!(host.pending(&watched, EV_READ), 0);
    assert_eq!(host.live_counts().1, 0);
    host.release(&mut watched);
    Ok(())
}

#[test]
fn wait_batch_recollects_bytes_written_between_pre_poll_and_yield() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, mut writer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let mut watched = event::ZERO;
    // SAFETY: the nonblocking reader and callback record outlive explicit release.
    unsafe { host.initialize(
        &mut watched,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        Some(record_callback),
        (&raw mut record).cast(),
    ) }?;
    host.arm(&watched, None)?;
    host.set_before_yield_for_test(move || writer.write_all(b"late").expect("late write failed"));
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(record.calls, 1);
    host.release(&mut watched);
    Ok(())
}

#[test]
fn disarm_keeps_initialization_and_failures_roll_back() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, _writer) = socketpair()?;
    let mut watched = event::ZERO;
    // SAFETY: the nonblocking reader outlives every arm and explicit release.
    unsafe { host.initialize(
        &mut watched,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.arm(&watched, None)?;
    host.fail_next_capacity_for_test();
    let error = host
        .arm(&watched, Some(Duration::from_secs(1)))
        .expect_err("capacity injection did not fail");
    assert_eq!(error.raw_os_error(), Some(crate::libc_bindings::ENOMEM));
    assert_eq!(host.pending(&watched, EV_READ), EV_READ);
    assert_eq!(host.pending(&watched, EV_TIMEOUT), 0);

    host.exhaust_revision_for_test(&watched);
    assert!(host.arm(&watched, None).is_err(), "revision overflow was accepted");
    assert_eq!(host.pending(&watched, EV_READ), EV_READ);
    host.disarm(&watched)?;
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), 0);
    assert_eq!(host.live_counts(), (1, 0, 0));

    host.release(&mut watched);

    let mut disarmed = event::ZERO;
    // SAFETY: the nonblocking reader outlives disarm and explicit release.
    unsafe { host.initialize(
        &mut disarmed,
        reader.as_raw_fd(),
        EV_READ,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.arm(&disarmed, None)?;
    host.disarm(&disarmed)?;
    assert!(host.initialized(&disarmed));
    assert_eq!(host.pending(&disarmed, EV_READ | EV_TIMEOUT), 0);
    assert_eq!(host.live_counts(), (1, 0, 0));

    let mut failed = event::ZERO;
    host.fail_next_capacity_for_test();
    assert_eq!(
        // SAFETY: no callback or descriptor is registered for this allocation-failure probe.
        unsafe { host.initialize(&mut failed, -1, 0, None, std::ptr::null_mut()) }
            .expect_err("new slot injection did not fail")
            .raw_os_error(),
        Some(crate::libc_bindings::ENOMEM)
    );
    assert_eq!(failed.token, event::ZERO.token);

    host.release(&mut disarmed);
    Ok(())
}

#[test]
fn fd_registration_error_is_exact_and_does_not_commit_pending_state() -> io::Result<()> {
    let host = EventHost::new()?;
    let file = std::fs::File::open("Cargo.toml")?;
    let mut watched = event::ZERO;
    // SAFETY: the file remains open through the rejected arm and explicit release.
    unsafe { host.initialize(
        &mut watched,
        file.as_raw_fd(),
        EV_READ,
        None,
        std::ptr::null_mut(),
    ) }?;
    let error = host.arm(&watched, None).expect_err("regular file registered with epoll");
    assert_eq!(error.raw_os_error(), Some(1));
    assert_eq!(host.pending(&watched, EV_READ), 0);
    assert_eq!(host.live_counts(), (1, 0, 0));
    host.release(&mut watched);
    Ok(())
}

#[test]
fn blocking_mode_uses_the_concentrated_timer_wait() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let mut record = CallbackRecord::default();
    let mut timer = event::ZERO;
    // SAFETY: the callback record outlives timer dispatch and explicit release.
    unsafe { host.initialize(
        &mut timer,
        -1,
        EV_TIMEOUT,
        Some(record_callback),
        (&raw mut record).cast(),
    ) }?;
    host.arm(&timer, Some(Duration::from_secs(1)))?;
    assert_eq!(host.event_loop(WaitMode::Block)?, LoopOutcome::Dispatched);
    assert_eq!(record.calls, 1);
    assert_eq!(record.masks, [EV_TIMEOUT]);
    host.release(&mut timer);
    Ok(())
}

struct ResetState {
    host: *const EventHost,
    owner: *mut event,
    next: *mut CallbackRecord,
    calls: usize,
}

unsafe extern "C" fn reset_event(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<ResetState>() };
    state.calls += 1;
    let host = unsafe { &*state.host };
    let owner = unsafe { &mut *state.owner };
    host.disarm(owner).expect("callback delete failed");
    // SAFETY: the replacement callback record remains valid through the next dispatch.
    unsafe { host.initialize(
        owner,
        -1,
        0,
        Some(record_callback),
        state.next.cast(),
    ) }
    .expect("callback set failed");
    host.arm(owner, None).expect("callback add failed");
}

#[test]
fn callback_can_delete_set_and_add_same_event() -> io::Result<()> {
    let host = EventHost::new()?;
    let mut next = CallbackRecord::default();
    let mut watched = event::ZERO;
    let mut reset = ResetState {
        host: &raw const host,
        owner: &raw mut watched,
        next: &raw mut next,
        calls: 0,
    };
    // SAFETY: reset state and replacement record outlive both synchronous dispatches.
    unsafe { host.initialize(
        &mut watched,
        -1,
        0,
        Some(reset_event),
        (&raw mut reset).cast(),
    ) }?;
    let token = watched.token;
    host.activate(&watched, EV_TIMEOUT, 1)?;
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(reset.calls, 1);
    assert_eq!(watched.token, token);

    host.activate(&watched, EV_READ, 1)?;
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(reset.calls, 1, "old callback survived set");
    assert_eq!(next.calls, 1);
    assert_eq!(next.masks, [EV_READ]);
    host.release(&mut watched);
    Ok(())
}

#[test]
fn exact_fd_reuse_runs_in_private_process() {
    let executable = std::env::current_exe().expect("missing unit-test executable");
    let status = Command::new("/usr/bin/prlimit")
        .args([
            "--core=0",
            "--",
            "/usr/bin/timeout",
            "--signal=TERM",
            "--kill-after=1s",
            "5s",
        ])
        .arg(executable)
        .args([
            "--exact",
            "runtime::reactor::tests::exact_fd_reuse_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("SOMA_WP4_FD_REUSE_CHILD", "1")
        .status()
        .expect("failed to launch FD reuse child");
    assert!(status.success(), "FD reuse child failed: {status}");
}

#[test]
fn exact_fd_reuse_child() -> io::Result<()> {
    if std::env::var_os("SOMA_WP4_FD_REUSE_CHILD").is_none() {
        return Ok(());
    }

    use crate::libc_bindings::{F_GETFL, close, dup2, fcntl};

    let host = EventHost::new()?;
    let (old_reader, mut old_writer) = socketpair()?;
    let reused_fd = old_reader.as_raw_fd();
    let mut old_record = CallbackRecord::default();
    let mut old_event = event::ZERO;
    // SAFETY: old reader and callback record outlive gateway and explicit release.
    unsafe { host.initialize(
        &mut old_event,
        reused_fd,
        EV_READ | EV_PERSIST,
        Some(record_callback),
        (&raw mut old_record).cast(),
    ) }?;
    host.arm(&old_event, None)?;
    old_writer.write_all(b"stale")?;
    host.before_fd_change(reused_fd)?;
    assert_ne!(unsafe { fcntl(reused_fd, F_GETFL) }, -1, "host closed borrowed FD");
    drop(old_reader);
    drop(old_writer);

    let (new_reader, mut new_writer) = socketpair()?;
    let duplicated = new_reader.as_raw_fd() != reused_fd;
    if duplicated {
        assert_eq!(unsafe { dup2(new_reader.as_raw_fd(), reused_fd) }, reused_fd);
    }
    let mut new_record = CallbackRecord::default();
    let mut new_event = event::ZERO;
    // SAFETY: reused descriptor and callback record remain valid through dispatch and gateway.
    unsafe { host.initialize(
        &mut new_event,
        reused_fd,
        EV_READ,
        Some(record_callback),
        (&raw mut new_record).cast(),
    ) }?;
    host.arm(&new_event, None)?;
    new_writer.write_all(b"fresh")?;
    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(old_record.calls, 0, "stale owner received reused FD readiness");
    assert_eq!(new_record.calls, 1);

    host.before_fd_change(reused_fd)?;
    assert_ne!(unsafe { fcntl(reused_fd, F_GETFL) }, -1, "unregister closed reused FD");
    host.release(&mut old_event);
    host.release(&mut new_event);
    if duplicated {
        assert_eq!(unsafe { close(reused_fd) }, 0);
    }
    Ok(())
}

#[test]
fn expired_timers_dispatch_by_deadline_not_slot_order() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let mut trace = Vec::new();
    let mut masks = Vec::new();
    let mut later = event::ZERO;
    let mut earlier = event::ZERO;
    let mut later_callback = OrderedCallback {
        trace: &raw mut trace,
        name: 'L',
        masks: &raw mut masks,
    };
    let mut earlier_callback = OrderedCallback {
        trace: &raw mut trace,
        name: 'E',
        masks: &raw mut masks,
    };
    // SAFETY: callback state outlives timer dispatch and explicit release.
    unsafe { initialize_ordered(&host, &mut later, -1, EV_TIMEOUT, &mut later_callback) }?;
    host.arm(&later, Some(Duration::from_secs(20)))?;
    // SAFETY: callback state outlives timer dispatch and explicit release.
    unsafe { initialize_ordered(
        &host,
        &mut earlier,
        -1,
        EV_TIMEOUT,
        &mut earlier_callback,
    ) }?;
    host.arm(&earlier, Some(Duration::from_secs(10)))?;

    host.advance_for_test(Duration::from_secs(20));
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['E', 'L']);
    assert_eq!(masks, [('E', EV_TIMEOUT), ('L', EV_TIMEOUT)]);

    host.release(&mut later);
    host.release(&mut earlier);
    Ok(())
}

#[test]
fn readable_fd_with_expired_timeout_dispatches_timeout_only() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, mut writer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let mut watched = event::ZERO;
    // SAFETY: the reader and callback record outlive dispatch and explicit release.
    unsafe { host.initialize(
        &mut watched,
        reader.as_raw_fd(),
        EV_READ,
        Some(record_callback),
        (&raw mut record).cast(),
    ) }?;
    host.arm(&watched, Some(Duration::ZERO))?;
    writer.write_all(b"ready")?;

    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(record.calls, 1);
    assert_eq!(record.masks, [EV_TIMEOUT]);
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), 0);

    host.release(&mut watched);
    Ok(())
}

#[test]
fn persistent_zero_interval_timer_is_not_rescheduled() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let mut record = CallbackRecord::default();
    let mut timer = event::ZERO;
    // SAFETY: the callback record outlives both loop turns and explicit release.
    unsafe { host.initialize(
        &mut timer,
        -1,
        EV_PERSIST,
        Some(record_callback),
        (&raw mut record).cast(),
    ) }?;
    host.arm(&timer, Some(Duration::ZERO))?;

    let first_outcome = host.event_loop(WaitMode::NonBlock)?;
    let first_calls = record.calls;
    let first_pending = host.pending(&timer, EV_TIMEOUT);
    let second_outcome = host.event_loop(WaitMode::NonBlock)?;
    let second_calls = record.calls;
    let second_pending = host.pending(&timer, EV_TIMEOUT);
    assert_eq!(
        (
            first_outcome,
            first_calls,
            first_pending,
            second_outcome,
            second_calls,
            second_pending,
        ),
        (
            LoopOutcome::Dispatched,
            1,
            0,
            LoopOutcome::Idle,
            1,
            0,
        )
    );
    assert_eq!(record.masks, [EV_TIMEOUT]);

    host.release(&mut timer);
    Ok(())
}

#[test]
fn timeout_rearm_cancels_entire_mixed_activation() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, _writer) = socketpair()?;
    let mut trace = Vec::new();
    let mut masks = Vec::new();
    let mut primary = event::ZERO;
    let mut marker = event::ZERO;
    let mut primary_callback = OrderedCallback {
        trace: &raw mut trace,
        name: 'P',
        masks: &raw mut masks,
    };
    let mut marker_callback = OrderedCallback {
        trace: &raw mut trace,
        name: 'M',
        masks: &raw mut masks,
    };
    // SAFETY: callback state and reader outlive queued cancellation and release.
    unsafe { initialize_ordered(
        &host,
        &mut primary,
        reader.as_raw_fd(),
        EV_READ,
        &mut primary_callback,
    ) }?;
    // SAFETY: marker callback state outlives dispatch and release.
    unsafe { initialize_ordered(&host, &mut marker, -1, 0, &mut marker_callback) }?;
    host.activate(&primary, EV_READ | EV_TIMEOUT, 1)?;
    host.activate(&marker, EV_TIMEOUT, 1)?;
    host.arm(&primary, Some(Duration::from_secs(3600)))?;

    let pending_before = host.pending(&primary, EV_READ | EV_TIMEOUT);
    host.event_loop(WaitMode::NonBlock)?;
    let pending_after = host.pending(&primary, EV_READ | EV_TIMEOUT);
    assert_eq!(
        (pending_before, trace.as_slice(), masks.as_slice(), pending_after),
        (
            EV_TIMEOUT,
            ['M'].as_slice(),
            [('M', EV_TIMEOUT)].as_slice(),
            EV_TIMEOUT,
        )
    );

    host.release(&mut primary);
    host.release(&mut marker);
    Ok(())
}

struct PendingInsideSignalState {
    host: *const EventHost,
    owner: *const event,
    observations: Vec<(c_short, c_short, c_short)>,
}

unsafe extern "C" fn pending_inside_signal(
    _: c_int,
    mask: c_short,
    argument: *mut c_void,
) {
    let state = unsafe { &mut *argument.cast::<PendingInsideSignalState>() };
    let host = unsafe { &*state.host };
    let owner = unsafe { &*state.owner };
    state.observations.push((
        mask,
        host.pending(owner, EV_READ),
        host.pending(owner, EV_SIGNAL),
    ));
}

#[test]
fn signal_callback_pending_excludes_inflight_only_bits() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let mut signal = event::ZERO;
    let mut state = PendingInsideSignalState {
        host: &raw const host,
        owner: std::ptr::null(),
        observations: Vec::new(),
    };
    // SAFETY: counted callback state and referenced owner outlive explicit release.
    unsafe { host.initialize(
        &mut signal,
        10,
        EV_SIGNAL | EV_PERSIST,
        Some(pending_inside_signal),
        (&raw mut state).cast(),
    ) }?;
    state.owner = &raw const signal;
    host.arm(&signal, None)?;
    host.activate(&signal, EV_SIGNAL | EV_READ, 2)?;

    host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(
        state.observations,
        [
            (EV_SIGNAL | EV_READ, 0, EV_SIGNAL),
            (EV_SIGNAL | EV_READ, 0, EV_SIGNAL),
        ]
    );
    assert_eq!(host.pending(&signal, EV_READ), 0);
    assert_eq!(host.pending(&signal, EV_SIGNAL), EV_SIGNAL);

    host.release(&mut signal);
    Ok(())
}

#[test]
fn fd_change_does_not_cancel_same_numbered_signal() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let signum = 10;
    let mut record = CallbackRecord::default();
    let mut signal = event::ZERO;
    // SAFETY: signal callback record remains valid through counted dispatch and release.
    unsafe { host.initialize(
        &mut signal,
        signum,
        EV_SIGNAL | EV_PERSIST,
        Some(record_callback),
        (&raw mut record).cast(),
    ) }?;
    host.arm(&signal, None)?;
    host.activate(&signal, EV_SIGNAL, 2)?;
    assert_eq!(host.live_counts().1, 0, "signal created an I/O registration");

    host.before_fd_change(signum)?;
    let pending_after_gateway = host.pending(&signal, EV_SIGNAL);
    let loop_outcome = host.event_loop(WaitMode::NonBlock)?;
    assert_eq!(
        (pending_after_gateway, loop_outcome, record.calls, record.masks),
        (
            EV_SIGNAL,
            LoopOutcome::Dispatched,
            2,
            vec![EV_SIGNAL, EV_SIGNAL],
        )
    );
    assert_eq!(host.pending(&signal, EV_SIGNAL), EV_SIGNAL);

    host.release(&mut signal);
    Ok(())
}

#[test]
fn persistent_interval_metadata_survives_disarm_and_null_rearm() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, mut writer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let mut watched = event::ZERO;
    // SAFETY: the reader and callback record outlive disarm, dispatch, and release.
    unsafe { host.initialize(
        &mut watched,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        Some(record_callback),
        (&raw mut record).cast(),
    ) }?;
    host.arm(&watched, Some(Duration::from_secs(30)))?;
    host.disarm(&watched)?;
    host.arm(&watched, None)?;
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), EV_READ);

    writer.write_all(b"interval")?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(record.masks, [EV_READ]);
    assert_eq!(
        host.pending(&watched, EV_READ | EV_TIMEOUT),
        EV_READ | EV_TIMEOUT,
        "I/O dispatch did not restart the retained interval"
    );

    host.release(&mut watched);
    Ok(())
}

struct PersistentPendingState {
    host: *const EventHost,
    owner: *const event,
    observations: Vec<(c_short, c_short)>,
}

unsafe extern "C" fn record_persistent_pending(
    _: c_int,
    mask: c_short,
    argument: *mut c_void,
) {
    let state = unsafe { &mut *argument.cast::<PersistentPendingState>() };
    let host = unsafe { &*state.host };
    let owner = unsafe { &*state.owner };
    state
        .observations
        .push((mask, host.pending(owner, EV_READ | EV_TIMEOUT)));
}

#[test]
fn disarmed_persistent_manual_activation_recreates_fd_and_interval() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, _writer) = socketpair()?;
    let mut watched = event::ZERO;
    let mut state = PersistentPendingState {
        host: &raw const host,
        owner: std::ptr::null(),
        observations: Vec::new(),
    };
    // SAFETY: the reader and callback state outlive both dispatches and explicit release.
    unsafe {
        host.initialize(
            &mut watched,
            reader.as_raw_fd(),
            EV_READ | EV_PERSIST,
            Some(record_persistent_pending),
            (&raw mut state).cast(),
        )
    }?;
    state.owner = &raw const watched;
    host.arm(&watched, Some(Duration::from_secs(30)))?;
    host.disarm(&watched)?;
    assert!(host.initialized(&watched));
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), 0);
    assert_eq!(host.live_counts(), (1, 0, 0));

    host.advance_for_test(Duration::from_secs(5));
    host.activate(&watched, EV_READ, 1)?;
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), EV_READ);
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(state.observations, [(EV_READ, EV_READ | EV_TIMEOUT)]);
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), EV_READ | EV_TIMEOUT);
    assert_eq!(host.live_counts(), (1, 1, 0));

    host.advance_for_test(Duration::from_secs(29));
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    host.advance_for_test(Duration::from_secs(1));
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(
        state.observations,
        [
            (EV_READ, EV_READ | EV_TIMEOUT),
            (EV_TIMEOUT, EV_READ | EV_TIMEOUT),
        ]
    );

    host.release(&mut watched);
    Ok(())
}

#[test]
fn disarmed_persistent_manual_activation_joins_shared_fd_at_head() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, mut writer) = socketpair()?;
    let mut trace = Vec::new();
    let mut masks = Vec::new();
    let mut watched = event::ZERO;
    let mut keeper = event::ZERO;
    let mut watched_callback = OrderedCallback {
        trace: &raw mut trace,
        name: 'A',
        masks: &raw mut masks,
    };
    let mut keeper_callback = OrderedCallback {
        trace: &raw mut trace,
        name: 'B',
        masks: &raw mut masks,
    };
    // SAFETY: callback state and the nonblocking reader outlive both dispatch turns.
    unsafe {
        initialize_ordered(
            &host,
            &mut watched,
            reader.as_raw_fd(),
            EV_READ | EV_PERSIST,
            &mut watched_callback,
        )
    }?;
    host.arm(&watched, Some(Duration::from_secs(3600)))?;
    // SAFETY: callback state and the nonblocking reader outlive explicit release.
    unsafe {
        initialize_ordered(
            &host,
            &mut keeper,
            reader.as_raw_fd(),
            EV_READ | EV_PERSIST,
            &mut keeper_callback,
        )
    }?;
    host.arm(&keeper, None)?;
    host.disarm(&watched)?;
    assert_eq!(host.live_counts().1, 1, "keeper registration disappeared");

    host.activate(&watched, EV_READ, 1)?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['A']);
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), EV_READ | EV_TIMEOUT);
    assert_eq!(host.live_counts().1, 1, "same FD gained a second registration");

    trace.clear();
    masks.clear();
    writer.write_all(b"shared")?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(trace, ['A', 'B'], "restored subscriber was not inserted at head");
    assert_eq!(masks, [('A', EV_READ), ('B', EV_READ)]);

    host.release(&mut watched);
    host.release(&mut keeper);
    Ok(())
}

#[test]
fn disarmed_persistent_auto_rearm_failure_delivers_current_activation() -> io::Result<()> {
    for shared_registration in [false, true] {
        assert_auto_rearm_failure_errno(shared_registration, None, ENOMEM)?;
    }
    Ok(())
}

#[test]
fn auto_rearm_failure_does_not_overwrite_callback_errno_change() -> io::Result<()> {
    assert_auto_rearm_failure_errno(false, Some(EINVAL), EINVAL)
}

struct AutoRearmFailureState {
    host: *const EventHost,
    owner: *const event,
    observations: Vec<(c_short, c_short, c_int)>,
    callback_errno: Option<c_int>,
}

unsafe extern "C" fn record_auto_rearm_failure(
    _: c_int,
    mask: c_short,
    argument: *mut c_void,
) {
    let state = unsafe { &mut *argument.cast::<AutoRearmFailureState>() };
    let callback_errno = unsafe { *crate::libc_bindings::__errno_location() };
    let host = unsafe { &*state.host };
    let owner = unsafe { &*state.owner };
    state.observations.push((
        mask,
        host.pending(owner, EV_READ | EV_TIMEOUT),
        callback_errno,
    ));
    if let Some(errno) = state.callback_errno {
        unsafe { *crate::libc_bindings::__errno_location() = errno };
    }
}

fn assert_auto_rearm_failure_errno(
    shared_registration: bool,
    callback_errno: Option<c_int>,
    expected_loop_errno: c_int,
) -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, _writer) = socketpair()?;
    let mut watched = event::ZERO;
    let mut state = AutoRearmFailureState {
        host: &raw const host,
        owner: std::ptr::null(),
        observations: Vec::new(),
        callback_errno,
    };
    // SAFETY: the reader and callback state outlive failed preparation and release.
    unsafe {
        host.initialize(
            &mut watched,
            reader.as_raw_fd(),
            EV_READ | EV_PERSIST,
            Some(record_auto_rearm_failure),
            (&raw mut state).cast(),
        )
    }?;
    state.owner = &raw const watched;
    host.arm(&watched, Some(Duration::from_secs(3600)))?;

    let mut keeper = event::ZERO;
    if shared_registration {
        // SAFETY: the borrowed reader outlives the keeper's explicit release.
        unsafe {
            host.initialize(
                &mut keeper,
                reader.as_raw_fd(),
                EV_READ | EV_PERSIST,
                None,
                std::ptr::null_mut(),
            )
        }?;
        host.arm(&keeper, None)?;
    }
    host.disarm(&watched)?;
    let revision_before_failure = host
        .core
        .borrow()
        .event(watched.token)
        .expect("watched event disappeared")
        .revision;
    host.activate(&watched, EV_READ, 1)?;
    host.fail_next_capacity_for_test();
    unsafe { *crate::libc_bindings::__errno_location() = 0 };

    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    let first_loop_errno = unsafe { *crate::libc_bindings::__errno_location() };
    assert_eq!(state.observations, [(EV_READ, 0, ENOMEM)]);
    assert_eq!(first_loop_errno, expected_loop_errno);
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), 0);
    assert_eq!(
        host.core
            .borrow()
            .event(watched.token)
            .expect("watched event disappeared")
            .revision,
        revision_before_failure
    );
    assert_eq!(
        host.live_counts(),
        if shared_registration { (2, 1, 0) } else { (1, 0, 0) }
    );

    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    assert_eq!(
        state.observations,
        [(EV_READ, 0, ENOMEM)],
        "activation was retried"
    );

    host.fail_next_capacity_for_test();
    let error = host
        .arm(&watched, None)
        .expect_err("explicit arm failure was suppressed");
    assert_eq!(error.raw_os_error(), Some(ENOMEM));
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), 0);
    assert_eq!(
        host.core
            .borrow()
            .event(watched.token)
            .expect("watched event disappeared")
            .revision,
        revision_before_failure
    );

    host.release(&mut watched);
    if shared_registration {
        host.release(&mut keeper);
    }
    Ok(())
}

#[test]
fn zero_persistent_io_timeout_leaves_no_pending_source() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, mut writer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let mut watched = event::ZERO;
    // SAFETY: the reader and callback record outlive timeout dispatch and release.
    unsafe { host.initialize(
        &mut watched,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        Some(record_callback),
        (&raw mut record).cast(),
    ) }?;
    host.arm(&watched, Some(Duration::ZERO))?;
    writer.write_all(b"ready")?;

    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(record.masks, [EV_TIMEOUT]);
    assert_eq!(host.pending(&watched, EV_READ | EV_TIMEOUT), 0);
    assert_eq!(host.live_counts().1, 0);

    host.release(&mut watched);
    Ok(())
}

struct InflightTimeoutRearmState {
    host: *const EventHost,
    owner: *const event,
    masks: Vec<c_short>,
}

unsafe extern "C" fn rearm_timeout_during_counted_signal(
    _: c_int,
    mask: c_short,
    argument: *mut c_void,
) {
    let state = unsafe { &mut *argument.cast::<InflightTimeoutRearmState>() };
    state.masks.push(mask);
    if state.masks.len() == 1 {
        let host = unsafe { &*state.host };
        let owner = unsafe { &*state.owner };
        host.arm(owner, Some(Duration::from_secs(60)))
            .expect("inflight timeout rearm failed");
    }
}

#[test]
fn inflight_signal_timeout_rearm_preserves_mask_and_remaining_calls() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let mut signal = event::ZERO;
    let mut state = InflightTimeoutRearmState {
        host: &raw const host,
        owner: std::ptr::null(),
        masks: Vec::new(),
    };
    // SAFETY: counted callback state and referenced owner outlive all three invocations.
    unsafe { host.initialize(
        &mut signal,
        10,
        EV_SIGNAL | EV_PERSIST,
        Some(rearm_timeout_during_counted_signal),
        (&raw mut state).cast(),
    ) }?;
    state.owner = &raw const signal;
    host.arm(&signal, None)?;
    let delivered_mask = EV_SIGNAL | EV_READ | EV_TIMEOUT;
    host.activate(&signal, delivered_mask, 3)?;

    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(state.masks, [delivered_mask; 3]);
    assert_eq!(
        host.pending(&signal, EV_SIGNAL | EV_TIMEOUT),
        EV_SIGNAL | EV_TIMEOUT
    );

    host.release(&mut signal);
    Ok(())
}

#[test]
fn first_fd_subscriber_capacity_failure_rolls_back_and_keeps_fd_open() -> io::Result<()> {
    use crate::libc_bindings::{F_GETFL, fcntl};

    let host = EventHost::new()?;
    let (reader, _writer) = socketpair()?;
    let fd = reader.as_raw_fd();
    let mut watched = event::ZERO;
    // SAFETY: the borrowed reader stays open through failed/successful arm and release.
    unsafe { host.initialize(
        &mut watched,
        fd,
        EV_READ,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.fail_next_capacity_for_test();

    let error = host
        .arm(&watched, None)
        .expect_err("first subscriber capacity failure was not injected");
    assert_eq!(error.raw_os_error(), Some(crate::libc_bindings::ENOMEM));
    assert_eq!(host.pending(&watched, EV_READ), 0);
    assert_eq!(host.live_counts(), (1, 0, 0));
    assert_ne!(unsafe { fcntl(fd, F_GETFL) }, -1, "failed arm closed borrowed FD");

    host.arm(&watched, None)?;
    assert_eq!(host.live_counts(), (1, 1, 0));
    host.release(&mut watched);
    assert_ne!(unsafe { fcntl(fd, F_GETFL) }, -1, "release closed borrowed FD");
    Ok(())
}

#[test]
fn fd_gateway_at_max_revision_cleans_io_but_preserves_same_numbered_signal() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, _writer) = socketpair()?;
    let fd = reader.as_raw_fd();
    let mut io_event = event::ZERO;
    let mut signal_record = CallbackRecord::default();
    let mut signal = event::ZERO;
    // SAFETY: the reader remains open through the FD gateway; no callback is installed.
    unsafe { host.initialize(
        &mut io_event,
        fd,
        EV_READ | EV_PERSIST,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.arm(&io_event, Some(Duration::from_secs(60)))?;
    // SAFETY: signal callback storage outlives counted dispatch and release.
    unsafe { host.initialize(
        &mut signal,
        fd,
        EV_SIGNAL | EV_PERSIST,
        Some(record_callback),
        (&raw mut signal_record).cast(),
    ) }?;
    host.arm(&signal, None)?;
    host.activate(&signal, EV_SIGNAL, 2)?;
    host.exhaust_revision_for_test(&io_event);

    host.before_fd_change(fd)?;
    assert_eq!(host.pending(&io_event, EV_READ | EV_TIMEOUT), 0);
    assert_eq!(host.pending(&signal, EV_SIGNAL), EV_SIGNAL);
    assert_eq!(host.live_counts().1, 0);
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(signal_record.calls, 2);

    host.release(&mut io_event);
    host.release(&mut signal);
    Ok(())
}

struct CallbackFdReuseState {
    host: *const EventHost,
    old_event: *mut event,
    new_event: *mut event,
    replacement_fd: RawFd,
    reused_fd: RawFd,
    new_record: *mut CallbackRecord,
    calls: usize,
}

unsafe extern "C" fn gateway_and_reuse_fd_in_callback(
    _: c_int,
    _: c_short,
    argument: *mut c_void,
) {
    use crate::libc_bindings::dup2;

    let state = unsafe { &mut *argument.cast::<CallbackFdReuseState>() };
    state.calls += 1;
    let host = unsafe { &*state.host };
    host.before_fd_change(state.reused_fd)
        .expect("callback gateway failed");
    assert_eq!(
        unsafe { dup2(state.replacement_fd, state.reused_fd) },
        state.reused_fd,
        "callback exact-FD overwrite failed"
    );
    let old_event = unsafe { &mut *state.old_event };
    host.release(old_event);
    let new_event = unsafe { &mut *state.new_event };
    // SAFETY: replacement descriptor and callback record outlive the new dispatch.
    unsafe { host.initialize(
        new_event,
        state.reused_fd,
        EV_READ,
        Some(record_callback),
        state.new_record.cast(),
    ) }
    .expect("callback replacement initialize failed");
    host.arm(new_event, None)
        .expect("callback replacement arm failed");
}

#[test]
fn callback_exact_fd_reuse_runs_in_private_process() {
    let executable = std::env::current_exe().expect("missing unit-test executable");
    let status = Command::new("/usr/bin/prlimit")
        .args([
            "--core=0",
            "--",
            "/usr/bin/timeout",
            "--signal=TERM",
            "--kill-after=1s",
            "5s",
        ])
        .arg(executable)
        .args([
            "--exact",
            "runtime::reactor::tests::callback_exact_fd_reuse_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("SOMA_WP4_CALLBACK_FD_REUSE_CHILD", "1")
        .status()
        .expect("failed to launch callback FD reuse child");
    assert!(status.success(), "callback FD reuse child failed: {status}");
}

#[test]
fn callback_exact_fd_reuse_child() -> io::Result<()> {
    use crate::libc_bindings::{F_GETFL, fcntl};

    if std::env::var_os("SOMA_WP4_CALLBACK_FD_REUSE_CHILD").is_none() {
        return Ok(());
    }

    let host = EventHost::new()?;
    let (old_reader, mut old_writer) = socketpair()?;
    let (replacement_reader, mut replacement_writer) = socketpair()?;
    let reused_fd = old_reader.as_raw_fd();
    assert_ne!(replacement_reader.as_raw_fd(), reused_fd);
    let mut old_event = event::ZERO;
    let mut new_event = event::ZERO;
    let mut new_record = CallbackRecord::default();
    let mut state = CallbackFdReuseState {
        host: &raw const host,
        old_event: &raw mut old_event,
        new_event: &raw mut new_event,
        replacement_fd: replacement_reader.as_raw_fd(),
        reused_fd,
        new_record: &raw mut new_record,
        calls: 0,
    };
    // SAFETY: callback state and old descriptor remain valid until the callback gateways them.
    unsafe { host.initialize(
        &mut old_event,
        reused_fd,
        EV_READ,
        Some(gateway_and_reuse_fd_in_callback),
        (&raw mut state).cast(),
    ) }?;
    host.arm(&old_event, None)?;
    old_writer.write_all(b"old")?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(state.calls, 1);
    assert_eq!(host.live_counts(), (1, 1, 0));
    assert_ne!(unsafe { fcntl(reused_fd, F_GETFL) }, -1);

    replacement_writer.write_all(b"new")?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(new_record.calls, 1);
    assert_eq!(new_record.masks, [EV_READ]);

    host.before_fd_change(reused_fd)?;
    host.release(&mut new_event);
    Ok(())
}

#[test]
fn blocking_with_unimplemented_signal_and_other_sources_is_unsupported() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let (reader, _writer) = socketpair()?;
    let mut signal = event::ZERO;
    let mut watched = event::ZERO;
    let mut timer = event::ZERO;
    // SAFETY: logical signal has no callback; its subscription ends at release.
    unsafe { host.initialize(
        &mut signal,
        10,
        EV_SIGNAL | EV_PERSIST,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.arm(&signal, None)?;
    // SAFETY: the reader remains open through explicit release; no callback is installed.
    unsafe { host.initialize(
        &mut watched,
        reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.arm(&watched, None)?;
    // SAFETY: no callback or descriptor is attached to this bounded timer.
    unsafe { host.initialize(
        &mut timer,
        -1,
        EV_TIMEOUT,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.arm(&timer, Some(Duration::from_secs(60)))?;

    let error = host
        .event_loop(WaitMode::Block)
        .expect_err("Block waited despite an unimplemented signal source");
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert_eq!(host.pending(&signal, EV_SIGNAL), EV_SIGNAL);
    assert_eq!(host.pending(&watched, EV_READ), EV_READ);
    assert_eq!(host.pending(&timer, EV_TIMEOUT), EV_TIMEOUT);

    host.release(&mut signal);
    host.release(&mut watched);
    host.release(&mut timer);
    Ok(())
}

#[test]
fn release_and_shutdown_clear_host_state_without_closing_borrowed_fds() -> io::Result<()> {
    use crate::libc_bindings::{F_GETFL, fcntl};

    let host = EventHost::new_paused_for_test()?;
    let (first_reader, _first_writer) = socketpair()?;
    let (second_reader, _second_writer) = socketpair()?;
    let mut first = event::ZERO;
    let mut second = event::ZERO;
    // SAFETY: the first reader remains open through release and host shutdown.
    unsafe { host.initialize(
        &mut first,
        first_reader.as_raw_fd(),
        EV_READ,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.arm(&first, None)?;
    host.activate(&first, EV_READ, 1)?;
    // SAFETY: the second reader remains open through host shutdown.
    unsafe { host.initialize(
        &mut second,
        second_reader.as_raw_fd(),
        EV_READ | EV_PERSIST,
        None,
        std::ptr::null_mut(),
    ) }?;
    host.arm(&second, Some(Duration::from_secs(60)))?;
    assert_eq!(host.live_counts(), (2, 2, 1));

    host.release(&mut first);
    assert_eq!(host.live_counts(), (1, 1, 0));
    host.shutdown_for_test();
    assert_eq!(host.live_counts(), (0, 0, 0));
    assert!(!host.initialized(&second));
    assert_ne!(unsafe { fcntl(first_reader.as_raw_fd(), F_GETFL) }, -1);
    assert_ne!(unsafe { fcntl(second_reader.as_raw_fd(), F_GETFL) }, -1);
    Ok(())
}

#[test]
fn event_initialization_reserves_normal_queue_and_scan_capacity() -> io::Result<()> {
    let host = EventHost::new_paused_for_test()?;
    let mut records = [CallbackRecord::default(), CallbackRecord::default()];
    let mut timers = [event::ZERO, event::ZERO];
    for (owner, record) in timers.iter_mut().zip(records.iter_mut()) {
        // SAFETY: each callback record outlives timer dispatch and host shutdown.
        unsafe { host.initialize(
            owner,
            -1,
            EV_TIMEOUT,
            Some(record_callback),
            (record as *mut CallbackRecord).cast(),
        ) }?;
        host.arm(owner, Some(Duration::from_secs(1)))?;
    }
    let capacities = host.queue_capacities_for_test();
    assert!(capacities.0 >= 2 && capacities.1 >= 2 && capacities.2 >= 2);

    host.advance_for_test(Duration::from_secs(1));
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(host.queue_capacities_for_test(), capacities);
    assert_eq!(records[0].calls + records[1].calls, 2);

    host.shutdown_for_test();
    Ok(())
}
