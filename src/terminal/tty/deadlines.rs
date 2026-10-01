use super::*;

/// Dispatch ranks retained across disarm and terminal epoch changes.
#[derive(Default)]
pub(super) struct TtyDeadlines {
    orders: Option<[DeadlineDispatchOrder; 4]>,
}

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
impl TtyDeadlines {
    /// Builds the owner for this TTY's current registered resource epoch.
    pub(super) fn owner(native: &TtyNative) -> DeadlineOwner {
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
    pub(super) fn order(
        &mut self,
        core: &crate::app::core::CoreState,
        kind: DeadlineKind,
    ) -> DeadlineDispatchOrder {
        let orders = if let Some(orders) = self.orders {
            orders
        } else {
            let orders = [(); 4].map(|()| {
                core.allocate_deadline_order()
                    .unwrap_or_else(|_| crate::fatalx!("TTY deadline order allocation failed"))
            });
            self.orders = Some(orders);
            orders
        };
        orders[deadline_order_index(kind)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::identity::IoEpoch;
    use crate::terminal::tty::tests::Fixture;

    mod clipboard_timeout {
        use super::*;

        /// Given an outstanding clipboard and size query, when the clipboard deadline expires, then only it ends.
        #[test]
        fn expiration_keeps_other_queries_pending() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Fixture::new();
            fixture.with_registered_tty(|tty| {
                tty.flags
                    .insert(TtyFlags::OSC52_QUERY | TtyFlags::WINSIZE_QUERY)
            });
            let owner = fixture.owner();
            let revision = fixture
                .core()
                .try_arm(
                    owner,
                    DeadlineKind::TtyClipboard,
                    DeadlineDispatchOrder::new(99).unwrap(),
                    Instant::now(),
                )
                .unwrap();
            let due = DueDeadline {
                owner,
                kind: DeadlineKind::TtyClipboard,
                revision,
            };
            // When
            TtyClient::new(
                fixture.core(),
                fixture
                    .tty()
                    .client_key(),
            )
            .handle_deadline(due);
            // Then
            let flags = fixture.with_registered_tty(|tty| tty.flags);
            assert!(!flags.contains(TtyFlags::OSC52_QUERY), "clipboard wait ended");
            assert!(flags.contains(TtyFlags::WINSIZE_QUERY), "size wait remains");
        }
    }

    #[test]
    fn callback_rearm_and_cancel_are_immediate() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = Fixture::new();
        let owner = fixture.owner();
        fixture.with_tty(|core, tty| tty.arm_deadline(core, DeadlineKind::TtyBlock, Duration::from_secs(1)));
        assert!(
            fixture
                .core()
                .is_armed(owner, DeadlineKind::TtyBlock),
            "initial block deadline"
        );
        assert!(
            fixture
                .core()
                .disarm(owner, DeadlineKind::TtyBlock),
            "initial disarm"
        );
        let revision = fixture
            .core()
            .try_arm(owner, DeadlineKind::TtyBlock, DeadlineDispatchOrder::new(99).unwrap(), Instant::now())
            .unwrap();
        assert!(
            fixture
                .core()
                .disarm(owner, DeadlineKind::TtyBlock),
            "due block deadline disarm"
        );
        fixture.with_registered_tty(|tty| {
            tty.output
                .queue(&[0; 300], true);
        });
        TtyClient::new(
            fixture.core(),
            fixture
                .tty()
                .client_key(),
        )
        .handle_deadline(DueDeadline {
            owner,
            kind: DeadlineKind::TtyBlock,
            revision,
        });
        assert!(
            fixture
                .core()
                .is_armed(owner, DeadlineKind::TtyBlock),
            "callback rearm"
        );
        fixture.with_tty(|core, tty| tty.cancel_deadline(core, DeadlineKind::TtyBlock));
        assert!(
            !fixture
                .core()
                .is_armed(owner, DeadlineKind::TtyBlock),
            "callback cancel"
        );
    }

    #[test]
    fn stop_resume_and_free_retire_each_epoch_owner() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = Fixture::new();
        let first_owner = fixture.owner();
        fixture.with_tty(|core, tty| {
            tty.flags
                .insert(TtyFlags::STARTED);
            tty.arm_deadline(core, DeadlineKind::TtyKey, Duration::from_secs(1));
            tty.arm_deadline(core, DeadlineKind::TtyClipboard, Duration::from_secs(1));
            tty.stop(core, false, ClientFlags::empty());
        });
        assert!(
            !fixture
                .core()
                .is_armed(first_owner, DeadlineKind::TtyKey),
            "stopped key deadline"
        );
        assert!(
            !fixture
                .core()
                .is_armed(first_owner, DeadlineKind::TtyClipboard),
            "stopped clipboard deadline"
        );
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
        fixture.with_tty(|core, tty| tty.arm_deadline(core, DeadlineKind::TtyKey, Duration::from_secs(1)));
        assert!(
            fixture
                .core()
                .is_armed(resumed_owner, DeadlineKind::TtyKey),
            "resumed key deadline"
        );
        assert!(
            !fixture
                .core()
                .is_armed(first_owner, DeadlineKind::TtyKey),
            "retired epoch deadline"
        );
        fixture.with_tty(|core, tty| {
            tty.retire_deadlines(core);
            tty.request_close(core, false, ClientFlags::empty(), false);
        });
        assert!(
            !fixture
                .core()
                .is_armed(resumed_owner, DeadlineKind::TtyKey),
            "freed epoch deadline"
        );
    }

    #[test]
    #[should_panic(expected = "TTY deadline operation before resource registration")]
    fn arm_before_resource_registration_is_not_silently_discarded() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = Fixture::new();
        fixture
            .tty_mut()
            .native
            .resource = None;
        fixture.with_tty(|core, tty| tty.arm_deadline(core, DeadlineKind::TtyKey, Duration::from_secs(1)));
    }
}
