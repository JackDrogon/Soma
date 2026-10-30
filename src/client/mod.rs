pub mod file;
pub use file::{FileDriverEvent, FileEventReceiver, FileEventSender, file_event_channel};
pub mod sort;

mod client;
mod client_appearance;
mod client_borrow;
mod client_keys;
mod client_messages;
mod client_pins;
mod client_registry;
pub mod client_state;
mod client_targets;
mod client_tty_events;
mod client_view;
mod exit_reply;
mod input;
mod key_event;
mod lifecycle;
pub mod queue_admission;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    pub use super::client::test_hooks::{
        acknowledge_redraw, empty, flags_mut, has_stdout, identify_name, input_last_activity_time,
        input_set_click_deadline_order, input_set_repeat_deadline_order, mark_dead, pause_age_mut, peer_sender,
        replace_stdin, replace_stdout, session_mut, set_fd, set_peer, set_registry_identity, set_theme,
        set_theme_colour, set_theme_colours, take_peer, teardown_started, term_features, theme_colours,
        touch_activity,
    };
    pub use super::client_registry::test_hooks::{insert_client, pin_client, unpin_client};
}

pub use crate::kernel::key_event::KeyEvent;
pub use client::Client;
pub use client::ClientOutput;
pub use client_appearance::ClientAppearance;
pub use client_borrow::{ClientBorrow, ClientBorrowInit};
pub use client_keys::ClientKeys;
pub use client_messages::{
    ClientIdentify, IdentifiedClient, InstalledTerminal, finish_identified_client, install_identified_terminal,
    redraw_resized_client, resume_client,
};
pub use client_pins::ClientPins;
pub use client_registry::ClientRegistry;
pub use client_targets::ClientTargets;
pub use client_tty_events::ClientTtyEvents;
pub use client_view::ClientSendFailed;
pub use client_view::server_client_get_cwd;
pub use client_view::{ClientView, remove_key_table};
pub use exit_reply::{DetachMode, ExitReply};
pub use key_event::from_terminal;
pub use key_event::{KEYC_CLICK_TIMEOUT, KEYC_MOUSE_BUTTON_SHIFT, KEYC_MOUSE_LOCATION_SHIFT};
pub use lifecycle::{create_client, create_client_from_fd};
