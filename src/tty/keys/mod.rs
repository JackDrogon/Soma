//! Decoding terminal keys, mouse reports and query replies.

mod key_trie;
mod parse_result;
mod tables;
mod tty_keys;

pub use key_trie::KeyTrie;
pub use key_trie::tty_keys_build;
pub use tty_keys::{DecodedTerminalStep, ReplyAction, TerminalSequenceCommit, TtyKeys, tty_keys_colours};
