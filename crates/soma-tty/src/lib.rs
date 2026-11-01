//! Terminal output and capabilities for attached clients.

#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Alternate-character-set mappings for terminal line drawing and UTF-8 fallback.
pub mod acs;
pub mod client_terminal;
/// Native terminal transport, mode setup and restoration machinery.
pub mod driver;
/// Named terminal features and their capability, flag and discovery rules.
pub mod features;
pub mod keys;
/// Client capability snapshots, terminal overrides and parameter expansion.
pub mod term;
/// Identities for terminal descriptions in the role's diagnostic list.
pub mod term_id;
/// Owned decoded input passed from terminal decoding to client routing.
pub mod terminal_key_input;
/// Role-owned terminal registrations, debug log and shared parameter variables.
pub mod tty_state;

pub mod client_tty;
#[cfg(test)]
mod test_fixtures;
