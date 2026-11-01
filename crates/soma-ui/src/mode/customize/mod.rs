mod customize_environment;
/// Owned row snapshots and the scopes used to revalidate deferred edits.
pub mod customize_item;
/// Installed customize state, row construction and resource previews from C `window-customize.c`.
pub mod customize_mode_state;
/// Option inheritance lookup and snapshot preparation for customize rows and edits.
pub mod customize_options;
/// Non-owning option and environment store identities with scoped access and revalidation.
pub mod customize_owner;
mod customize_presentation;
/// Customize mode metadata and view teardown, resize and maintenance callbacks.
pub mod lifecycle;
/// Owned option and array display values that outlive their source store borrows.
pub mod option_snapshot;
mod scope_owner;
