/// Why a parser took nothing from the start of the input.
/// Represents upstream reply-parser failure (`-1`) or partial-input (`1`) without consuming bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unparsed {
    /// Not this kind of sequence, or a malformed one: the next parser tries.
    NoMatch,
    /// This kind of sequence may still arrive with more input.
    Partial,
}

/// A complete sequence of `size` bytes at the start of the input, and what
/// it said.
/// Owns its decoded value, which may borrow the input; `size` excludes any unconsumed suffix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parsed<T> {
    pub size: usize,
    pub value: T,
}

/// A complete decoded prefix or a non-consuming partial/malformed result.
/// Replaces upstream parsers' result codes and out-parameters; borrowed values remain tied to the input.
pub(crate) type ParseResult<T> = std::result::Result<Parsed<T>, Unparsed>;
