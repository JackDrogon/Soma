/// Owned layout JSON values, typed field access and byte-preserving serialization from tmux's `json.c`.
pub mod node;
/// Tokenization and depth-limited parsing of the restricted layout JSON format from tmux's `json.c`.
pub mod parser;

const PARSE_DEPTH_MAX: usize = 200;
