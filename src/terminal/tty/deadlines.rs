use super::*;

fn deadline_order_index(kind: DeadlineKind) -> usize {
    match kind {
        DeadlineKind::TtyKey => 0,
        DeadlineKind::TtyStart => 1,
        DeadlineKind::TtyClipboard => 2,
        DeadlineKind::TtyBlock => 3,
        _ => unreachable!("non-TTY deadline used by TTY owner"),
    }
}

/// Builds the owner for the TTY's current registered resource epoch.
/// The TTY must have completed resource registration. All production arm and
/// disarm paths run after `server_client_open` installs the resource and epoch.
impl Tty {
    /// Builds the owner for this TTY's current registered resource epoch.
    fn deadline_owner(&self) -> DeadlineOwner {
        let native = &*self.native;
        let resource = native
            .resource
            .expect("TTY deadline operation before resource registration");
        let source = native
            .source
            .expect("TTY deadline operation before epoch registration");
        DeadlineOwner::Tty {
            resource,
            epoch: source.epoch(),
        }
    }

    /// Returns one rank allocated once and retained across disarm and epoch changes.
    /// The TTY client and its role-local core must still be alive, and this call
    /// must not overlap another access to the role's deadline table.
    fn deadline_order(
        &mut self,
        core: crate::app::core::CoreHandle,
        kind: DeadlineKind,
    ) -> DeadlineDispatchOrder {
        let native = &mut *self.native;
        let orders = if let Some(orders) = native.deadline_orders {
            orders
        } else {
            let orders = [(); 4].map(|()| {
                // SAFETY: this role-local TTY access does not overlap another deadline-table access.
                unsafe { core.allocate_deadline_order() }
                    .unwrap_or_else(|_| crate::fatalx!("TTY deadline order allocation failed"))
            });
            native.deadline_orders = Some(orders);
            orders
        };
        orders[deadline_order_index(kind)]
    }
}

/// Removes every deadline belonging to the TTY's current epoch.
///
/// # Safety
///
/// The TTY must belong to a live client. An unregistered TTY has no owner and
/// is therefore a no-op; registered owners are removed synchronously.
pub(super) unsafe fn tty_remove_deadline_owner(tty: *mut Tty) {
    let terminal = &*tty;
    let native = &*terminal.native;
    let (Some(resource), Some(source)) = (native.resource, native.source) else {
        return;
    };
    (&*tty)
        .core()
        .remove_deadline_owner(DeadlineOwner::Tty {
            resource,
            epoch: source.epoch(),
        });
}

/// Arms or replaces one TTY deadline immediately through the client core.
///
/// # Safety
///
/// `tty` must belong to a live, resource-registered client on the role thread,
/// with no overlapping access to the core deadline table.
pub(crate) unsafe fn tty_arm_deadline(tty: *mut Tty, kind: DeadlineKind, delay: std::time::Duration) {
    let core = (&*tty).core();
    let owner = (&*tty).deadline_owner();
    let order = (&mut *tty).deadline_order(core, kind);
    core.try_arm(owner, kind, order, Instant::now() + delay)
        .unwrap_or_else(|_| crate::fatalx!("TTY deadline registration failed"));
}

/// Disarms one TTY deadline without retiring the remaining owner deadlines.
///
/// # Safety
///
/// The invariants from [`tty_arm_deadline`] apply.
pub(crate) unsafe fn tty_cancel_deadline(tty: *mut Tty, kind: DeadlineKind) {
    let core = (&*tty).core();
    core.disarm((&*tty).deadline_owner(), kind);
}

pub(crate) unsafe fn tty_handle_deadline(tty: *mut Tty, due: DueDeadline) {
    match due.kind {
        DeadlineKind::TtyKey => {
            let terminal = &mut *tty;
            terminal
                .native
                .key_expired = true;
            while tty_keys_next(tty) {}
            let terminal = &mut *tty;
            terminal
                .native
                .key_expired = false;
        }
        DeadlineKind::TtyStart => tty_start_timer_expired(tty),
        // The clipboard reply did not come: stop waiting for it.
        DeadlineKind::TtyClipboard => (*tty).flags &= !TtyFlags::OSC52_QUERY,
        DeadlineKind::TtyBlock => tty_block_timer_expired(tty),
        _ => unreachable!("non-TTY deadline dispatched to TTY owner"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::identity::IoEpoch;
    use crate::terminal::tty::tests::Fixture;

    #[test]
    fn callback_rearm_and_cancel_are_immediate() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = unsafe { Fixture::new() };
        let owner = fixture.owner();
        let handle = fixture.handle();

        unsafe {
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyBlock, std::time::Duration::from_secs(1));
            assert!(handle.is_armed(owner, DeadlineKind::TtyBlock));
            assert!(handle.disarm(owner, DeadlineKind::TtyBlock));
            let revision = handle
                .try_arm(owner, DeadlineKind::TtyBlock, DeadlineDispatchOrder::new(99).unwrap(), Instant::now())
                .unwrap();
            assert!(handle.disarm(owner, DeadlineKind::TtyBlock));
            fixture
                .tty_mut()
                .discarded = 300;
            tty_handle_deadline(
                fixture.tty_ptr(),
                DueDeadline {
                    owner,
                    kind: DeadlineKind::TtyBlock,
                    revision,
                },
            );
            assert!(handle.is_armed(owner, DeadlineKind::TtyBlock));
            tty_cancel_deadline(fixture.tty_ptr(), DeadlineKind::TtyBlock);
            assert!(!handle.is_armed(owner, DeadlineKind::TtyBlock));
        }
    }

    #[test]
    fn stop_resume_and_free_retire_each_epoch_owner() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = unsafe { Fixture::new() };
        let first_owner = fixture.owner();
        let handle = fixture.handle();

        unsafe {
            fixture
                .tty_mut()
                .flags |= TtyFlags::STARTED;
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyKey, std::time::Duration::from_secs(1));
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyClipboard, std::time::Duration::from_secs(1));
            tty_stop_tty(fixture.tty_ptr());
            assert!(!handle.is_armed(first_owner, DeadlineKind::TtyKey));
            assert!(!handle.is_armed(first_owner, DeadlineKind::TtyClipboard));

            let resource = fixture
                .tty()
                .native
                .resource
                .unwrap();
            fixture
                .tty_mut()
                .native
                .source = Some(ResourceEpoch::new(
                resource,
                IoEpoch::INITIAL
                    .checked_next()
                    .unwrap(),
            ));
            let resumed_owner = fixture.owner();
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyKey, std::time::Duration::from_secs(1));
            assert!(handle.is_armed(resumed_owner, DeadlineKind::TtyKey));
            assert!(!handle.is_armed(first_owner, DeadlineKind::TtyKey));
            tty_free(fixture.tty_ptr());
            assert!(!handle.is_armed(resumed_owner, DeadlineKind::TtyKey));
        }
    }

    #[test]
    #[should_panic(expected = "TTY deadline operation before resource registration")]
    fn arm_before_resource_registration_is_not_silently_discarded() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = unsafe { Fixture::new() };
        fixture
            .tty_mut()
            .native
            .resource = None;
        unsafe {
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyKey, std::time::Duration::from_secs(1));
        }
    }
}
