use std::cell::Cell;

/// Issues role-local command-list groups independently of command execution.
pub struct ListGroupIssuer {
    next: Cell<u32>,
}

impl ListGroupIssuer {
    /// Starts the role-local command-list serial at one, matching `cmd_list_new()`.
    pub fn new() -> Self {
        Self {
            next: Cell::new(1),
        }
    }

    /// Consumes the next group serial, wrapping like tmux's `u_int` counter.
    pub(crate) fn take(&self) -> u32 {
        let group = self
            .next
            .get();
        // A long-lived server can exhaust the u32 list-group serial.
        self.next
            .set(group.wrapping_add(1));
        group
    }
}

impl Default for ListGroupIssuer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::ListGroupIssuer;

    #[test]
    fn starts_at_one() {
        let groups = ListGroupIssuer::new();
        assert_eq!(groups.take(), 1);
        assert_eq!(groups.take(), 2);
    }

    #[test]
    fn wraps_after_u32_max() {
        let groups = ListGroupIssuer::new();
        groups
            .next
            .set(u32::MAX);
        assert_eq!(groups.take(), u32::MAX);
        assert_eq!(groups.take(), 0);
        assert_eq!(groups.take(), 1);
    }
}
