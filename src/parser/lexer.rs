//! Bytes to tokens, as tmux's `yylex` read them.
//!
//! A word is read whole here: its quotes removed and its escapes, `~` and `$NAME` expanded, so the grammar
//! sees only finished words. Lines are counted as they are read, continuations and quoted newlines included.

use std::cell::RefCell;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::mem;
use std::simd::{cmp::SimdPartialEq, u8x64};

use bstr::BString;
use smallvec::SmallVec;

use super::parse_tree::ParseArgument;
use crate::kernel::environment::Environment;
use crate::kernel::error::CommandError;
use crate::language::{ArgString, ArgValue};
use crate::platform::account;
use crate::platform::bytes::c_string_bytes;
use crate::platform::log::LogBytes;
use crate::text::utf8::Utf8Char;

/// A token of the command language; word payloads are appended to the grammar's pending stack.
#[derive(PartialEq, Eq)]
pub(super) enum Token {
    /// A newline, or the end of input the first time it is read.
    Newline,
    Semicolon,
    OpenBrace,
    CloseBrace,
    /// The end of input, read after its newline.
    End,
    /// What the lexer rejected: it matches no rule of the grammar.
    Error,
    Hidden,
    If,
    Else,
    Elif,
    Endif,
    /// A `#{}` format right after a `%` keyword.
    Format,
    Word,
    /// A `NAME=value` word.
    Assignment,
}

impl Token {
    /// A lexed word: an assignment when it is `NAME=value` with a valid variable name.
    fn word(word: &[u8]) -> Self {
        if is_assignment(word) {
            Token::Assignment
        } else {
            Token::Word
        }
    }
}

/// The lexer could not read a token: with the diagnostic it reports, or silently, leaving the parser's syntax
/// error as the diagnostic.
pub(super) struct Rejected(Option<CommandError>);

impl Rejected {
    /// Transfers the optional lexical diagnostic to the grammar.
    pub(crate) fn into_inner(self) -> Option<CommandError> {
        self.0
    }
}

/// Character input specialized once per parse, including its C boundary semantics.
pub trait CharacterSource {
    /// Buffers use signed chars (0xff is EOF), and their data view ends at the end of the whole input.
    const BUFFER: bool;

    /// The whole buffer's size for arena reservation; files grow as they are read.
    fn buffer_length(&self) -> Option<usize>;
    /// Data already available without I/O; buffer EOF markers are stops in the classified masks.
    fn plain_bytes(&self) -> &[u8];
    /// The absolute position of `plain_bytes`, unless push-back or end-of-file hides that data.
    fn plain_position(&self) -> Option<usize>;
    /// Consumes only classified data bytes; markers and refills remain on the byte path.
    fn consume(&mut self, length: usize);
    /// Reads one character across source boundaries; `None` uses that source's C EOF/error semantics.
    fn next_character(&mut self) -> Option<u8>;
    /// Returns a character to the source with its ungetc semantics; pushing EOF has no effect.
    fn push_back(&mut self, character: Option<u8>);
}

/// A config file read the way the lexer read a `FILE` with `getc`/`ungetc`.
///
/// Bytes come out as unsigned values, unlike a buffer's signed `char`s, so a
/// 0xff byte in a file is data rather than `EOF`. End of file sticks until a
/// character is pushed back; a read error is reported as `EOF` but not kept,
/// so the next read tries again. Pushed-back characters come out first, last
/// in first out, whatever the file held at that position.
pub struct FileInput {
    reader: BufReader<File>,
    /// Bytes consumed from the reader, excluding the independent ungetc stack.
    position: usize,
    pushed_back: Vec<u8>,
    at_end: bool,
}

impl FileInput {
    /// Takes ownership of a config file, buffering reads while preserving `getc`/`ungetc` EOF semantics.
    pub(super) fn new(file: File) -> Self {
        Self::from_reader(BufReader::new(file))
    }

    /// Reads through `reader`, whose capacity decides where refills split the input.
    pub(super) fn from_reader(reader: BufReader<File>) -> Self {
        FileInput {
            reader,
            position: 0,
            pushed_back: Vec::new(),
            at_end: false,
        }
    }
}

impl CharacterSource for FileInput {
    const BUFFER: bool = false;

    fn buffer_length(&self) -> Option<usize> {
        None
    }

    /// Exposes buffered bytes only while no pushed-back character or sticky EOF must be handled first.
    fn plain_bytes(&self) -> &[u8] {
        if self
            .pushed_back
            .is_empty()
            && !self.at_end
        {
            self.reader
                .buffer()
        } else {
            &[]
        }
    }

    /// Identifies the buffered stream position, or `None` while ungetc/EOF hides the plain-byte path.
    fn plain_position(&self) -> Option<usize> {
        if self
            .pushed_back
            .is_empty()
            && !self.at_end
        {
            Some(self.position)
        } else {
            None
        }
    }

    fn consume(&mut self, length: usize) {
        self.reader
            .consume(length);
        self.position += length;
    }

    /// The next byte, or end of input, with `getc`'s read-error behaviour.
    fn next_character(&mut self) -> Option<u8> {
        if let Some(byte) = self
            .pushed_back
            .pop()
        {
            return Some(byte);
        }
        if self.at_end {
            return None;
        }
        match self
            .reader
            .fill_buf()
        {
            Ok([]) => {
                self.at_end = true;
                None
            }
            Ok([byte, ..]) => {
                let byte = *byte;
                self.reader
                    .consume(1);
                self.position += 1;
                Some(byte)
            }
            Err(_) => None,
        }
    }

    /// Returns a byte to the input; end of input is not pushed back.
    fn push_back(&mut self, character: Option<u8>) {
        let Some(byte) = character else { return };
        self.pushed_back
            .push(byte);
        self.at_end = false;
    }
}

/// Where the lexer reads from, with C's `getc`/`ungetc` contract at non-data boundaries.
pub enum Source<'a> {
    File(FileInput),
    Buffer(BufferInput<'a>),
}

impl<'a> Source<'a> {
    /// Borrows an in-memory command source; signed C-char `0xff` remains a non-sticky EOF marker.
    pub fn buffer(bytes: &'a [u8]) -> Self {
        Source::Buffer(BufferInput::new(bytes))
    }

    /// Owns a config file source, where every byte including `0xff` is data rather than buffer EOF.
    pub fn file(file: File) -> Self {
        Source::File(FileInput::new(file))
    }
}

/// Bytes read as C's signed `char`, so 0xff reads as non-sticky `EOF`.
pub struct BufferInput<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> BufferInput<'a> {
    /// Borrows the complete input and starts before its first byte, preserving signed-char EOF semantics.
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            offset: 0,
        }
    }
}

impl CharacterSource for BufferInput<'_> {
    const BUFFER: bool = true;

    /// Supplies the full borrowed buffer length for arena reservation, independent of the read offset.
    fn buffer_length(&self) -> Option<usize> {
        Some(
            self.bytes
                .len(),
        )
    }

    /// Data already available without I/O; buffer EOF markers are stops in the classified masks.
    fn plain_bytes(&self) -> &[u8] {
        &self.bytes[self.offset..]
    }

    /// The stream position of `plain_bytes`, unless pushed-back or end-of-file state hides that data.
    fn plain_position(&self) -> Option<usize> {
        Some(self.offset)
    }

    /// Consumes only classified data bytes; markers and refills remain on the byte path.
    fn consume(&mut self, length: usize) {
        self.offset += length;
    }

    /// The next byte, or end of input.
    fn next_character(&mut self) -> Option<u8> {
        let &byte = self
            .bytes
            .get(self.offset)?;
        self.offset += 1;
        (byte != 0xff).then_some(byte)
    }

    /// Returns `character` to the input. A buffer steps back over whatever
    /// byte was there, but not before its start or for end of input.
    fn push_back(&mut self, character: Option<u8>) {
        if self.offset > 0 && character.is_some() {
            self.offset -= 1;
        }
    }
}

/// Quoting state of the word the lexer is reading.
#[derive(Clone, Copy, PartialEq, Eq)]
enum QuoteState {
    Start,
    None,
    DoubleQuotes,
    SingleQuotes,
}

impl QuoteState {
    /// A quote opens/closes its own kind only; the other quote is literal inside an open quoted part.
    fn toggled(self, byte: u8) -> Option<Self> {
        match (byte, self) {
            (b'\'', Self::None) => Some(Self::SingleQuotes),
            (b'\'', Self::SingleQuotes) => Some(Self::None),
            (b'"', Self::None) => Some(Self::DoubleQuotes),
            (b'"', Self::DoubleQuotes) => Some(Self::None),
            _ => None,
        }
    }
}

/// The longest variable or user name after `$` or `~`: C's 1024-byte buffer
/// less the terminator and one spare byte.
const NAME_LIMIT: usize = 1024 - 2;

/// Lexer scan context selecting which bytes stop a bulk word, comment, or blank run.
#[derive(Clone, Copy)]
enum ByteClass {
    WordUnquoted,
    WordDoubleQuoted,
    WordSingleQuoted,
    CommentPlain,
    Blanks,
}

/// Up to 64 bytes from stream position `start`, one bit per byte in each mask.
///
/// Shared equalities are paid for once per block, not once per short word or blank run.
#[derive(Default)]
struct ByteBlock {
    start: usize,
    /// How many bytes were available; every stop mask has its bits from here on set.
    length: usize,
    stops: [u64; 5],
    nul: u64,
    equals: u64,
}

impl ByteBlock {
    /// Classifies up to 64 available bytes into stop/NUL/assignment masks at an absolute stream position.
    /// Pads partial blocks and marks out-of-range lanes plus signed-buffer EOF bytes as scan boundaries.
    fn classify<S: CharacterSource>(bytes: &[u8], start: usize) -> Self {
        let length = bytes
            .len()
            .min(64);
        // A partial load is a masked load, which targets without one expand into a branch per lane;
        // only the input's last block pays for the padded copy.
        let data = match bytes.first_chunk::<64>() {
            Some(chunk) => u8x64::from_array(*chunk),
            None => {
                let mut padded = [0; 64];
                padded[..length].copy_from_slice(bytes);
                u8x64::from_array(padded)
            }
        };
        let blanks = data.simd_eq(u8x64::splat(b' ')) | data.simd_eq(u8x64::splat(b'\t'));
        let comment = data.simd_eq(u8x64::splat(b'\n')) | data.simd_eq(u8x64::splat(b'\\'));
        let single_quote = data.simd_eq(u8x64::splat(b'\''));
        let double = comment
            | data.simd_eq(u8x64::splat(b'~'))
            | data.simd_eq(u8x64::splat(b'$'))
            | data.simd_eq(u8x64::splat(b'"'));
        let unquoted = double
            | single_quote
            | blanks
            | data.simd_eq(u8x64::splat(b'\r'))
            | data.simd_eq(u8x64::splat(b';'))
            | data.simd_eq(u8x64::splat(b'}'));
        let outside = if length == 64 { 0 } else { u64::MAX << length };
        let boundary = outside
            | if S::BUFFER {
                data.simd_eq(u8x64::splat(0xff))
                    .to_bitmask()
            } else {
                0
            };
        ByteBlock {
            start,
            length,
            stops: [unquoted, double, comment | single_quote, comment, !blanks]
                .map(|mask| mask.to_bitmask() | boundary),
            nul: data
                .simd_eq(u8x64::splat(0))
                .to_bitmask()
                & !outside,
            equals: data
                .simd_eq(u8x64::splat(b'='))
                .to_bitmask()
                & !outside,
        }
    }
    /// Where stream position `position` falls in the block, if it does.
    fn index(&self, position: usize) -> Option<usize> {
        let index = position.wrapping_sub(self.start);
        (index < self.length).then_some(index)
    }
}

/// The last classified block. Successive queries mostly land in it, so the common query is a
/// shift and a `trailing_zeros`; absolute reader positions survive refills, and ungetc bytes
/// never enter it.
#[derive(Default)]
struct BlockCache {
    block: ByteBlock,
}

impl BlockCache {
    /// How many plain bytes at the read position precede the first stop of `class`.
    #[inline]
    fn run_length<S: CharacterSource>(&mut self, source: &S, class: ByteClass) -> usize {
        // The run usually ends inside the cached block; keep that path free of classification
        // code so it inlines into every lexer loop.
        if let Some(position) = source.plain_position()
            && let Some(index) = self
                .block
                .index(position)
        {
            let length = (self
                .block
                .stops[class as usize]
                >> index)
                .trailing_zeros() as usize;
            if length
                < self
                    .block
                    .length
                    - index
            {
                return length;
            }
        }
        self.run_length_across(source, class)
    }

    /// A run that leaves the cached block, classifying each block it enters.
    #[inline(never)]
    fn run_length_across<S: CharacterSource>(&mut self, source: &S, class: ByteClass) -> usize {
        let Some(start) = source.plain_position() else {
            return 0;
        };
        let bytes = source.plain_bytes();
        let mut length = 0;
        while length < bytes.len() {
            let position = start + length;
            let index = match self
                .block
                .index(position)
            {
                Some(index) => index,
                None => {
                    // Start where the first uncached query lands, even when it is unaligned.
                    self.block = ByteBlock::classify::<S>(&bytes[length..], position);
                    0
                }
            };
            let available = self
                .block
                .length
                - index;
            let run = ((self
                .block
                .stops[class as usize]
                >> index)
                .trailing_zeros() as usize)
                .min(available);
            length += run;
            if run < available {
                break;
            }
        }
        length
    }

    /// The first NUL and the first `=` among the `length` plain bytes at the read position, as
    /// offsets that are `length` or more when absent; `None` unless the cached block holds them all.
    fn marks(&self, source: &impl CharacterSource, length: usize) -> Option<(usize, usize)> {
        let index = self
            .block
            .index(source.plain_position()?)?;
        if length
            > self
                .block
                .length
                - index
        {
            return None;
        }
        let nul = (self
            .block
            .nul
            >> index)
            .trailing_zeros() as usize;
        let equals = (self
            .block
            .equals
            >> index)
            .trailing_zeros() as usize;
        Some((nul, equals))
    }
}

/// Reads the tokens of one character source, counting its lines.
pub(super) struct Lexer<'a, S> {
    source: S,
    blocks: BlockCache,
    /// Reused while assembling words, keywords and formats; pending words own their bytes.
    scratch: Vec<u8>,
    /// Where `$NAME` and `~` find their values.
    environment: &'a RefCell<Environment>,
    /// The line being read.
    line: u32,
    /// The last token was a `%` keyword, so `#{` starts a format.
    condition: bool,
    /// The last token ended a line; the line count moves on at the next.
    end_of_line: bool,
    /// The end of input has been reported once as a final newline.
    end_of_file: bool,
    /// Backslashes read ahead and not yet handed out.
    escapes: u32,
}

impl<'a, S: CharacterSource> Lexer<'a, S> {
    /// Reads `source` from `line` on.
    pub(super) fn new(source: S, environment: &'a RefCell<Environment>, line: u32) -> Self {
        Lexer {
            source,
            blocks: BlockCache::default(),
            scratch: Vec::new(),
            environment,
            line,
            condition: false,
            end_of_line: false,
            end_of_file: false,
            escapes: 0,
        }
    }

    /// The line being read.
    pub(super) fn line(&self) -> u32 {
        self.line
    }

    /// The next token, appending exactly one payload for a word, assignment or format.
    pub(super) fn next_token(&mut self, words: &mut Vec<ParseArgument>) -> std::result::Result<Token, Rejected> {
        // Step 1: Advance a pending line and take the preceding keyword's format context.
        if self.end_of_line {
            self.line += 1;
        }
        self.end_of_line = false;
        let condition = mem::take(&mut self.condition);
        // Step 2: Skip blanks and comments, then read the next token.
        loop {
            self.skip_plain_run(ByteClass::Blanks);
            if let Some(token) = self.read_plain_word(words) {
                return token;
            }
            let Some(mut character) = self.read_continued_character() else {
                // The end of input is first reported as a newline.
                if self.end_of_file {
                    return Ok(Token::End);
                }
                self.end_of_file = true;
                return Ok(Token::Newline);
            };
            if character == b' ' || character == b'\t' {
                continue;
            }
            if character == b'\r' {
                let next = self.read_continued_character();
                if next == Some(b'\n') {
                    character = b'\n';
                } else {
                    self.source
                        .push_back(next);
                }
            }
            match character {
                b'\n' => {
                    self.end_of_line = true;
                    return Ok(Token::Newline);
                }
                b';' => return Ok(Token::Semicolon),
                b'{' => return Ok(Token::OpenBrace),
                b'}' => return Ok(Token::CloseBrace),
                b'#' => {
                    // A comment, unless it starts a `%if` format.
                    let mut next = self.read_continued_character();
                    if condition && next == Some(b'{') {
                        return self.read_format(words);
                    }
                    while next.is_some() && next != Some(b'\n') {
                        self.skip_plain_run(ByteClass::CommentPlain);
                        next = self.read_continued_character();
                    }
                    if next == Some(b'\n') {
                        self.line += 1;
                        return Ok(Token::Newline);
                    }
                }
                b'%' => return self.read_keyword(words),
                _ => {
                    return self.read_word(character, 0, words);
                }
            }
        }
    }

    /// Skips a run only when no backslashes read ahead still need to be handed out.
    fn skip_plain_run(&mut self, class: ByteClass) {
        if self.escapes != 0 {
            return;
        }
        let length = self
            .blocks
            .run_length(&self.source, class);
        self.source
            .consume(length);
    }

    /// Plain words own a copy of the source slice, without first copying through scratch.
    fn read_plain_word(
        &mut self,
        words: &mut Vec<ParseArgument>,
    ) -> Option<std::result::Result<Token, Rejected>> {
        if self.escapes != 0 {
            return None;
        }
        let length = self
            .blocks
            .run_length(&self.source, ByteClass::WordUnquoted);
        if length == 0 {
            return None;
        }
        let bytes = self
            .source
            .plain_bytes();
        let first = bytes[0];
        if matches!(first, b'{' | b'#' | b'%') {
            return None;
        }
        let delimiter = bytes
            .get(length)
            .copied();
        let finished =
            matches!(delimiter, Some(b' ' | b'\t' | b'\n' | b';' | b'}')) || (delimiter.is_none() && S::BUFFER);
        if !finished {
            // A marker must still be consumed as EOF, and a file-buffer end may hide more word bytes.
            // Keep the scanned prefix so a long fallback never reclassifies its earlier blocks.
            self.source
                .consume(1);
            return Some(self.read_word(first, length, words));
        }

        // A word crossing into the next block is rare; scan it instead of keeping older masks.
        let word = &bytes[..length];
        let (nul, equals) = match self
            .blocks
            .marks(&self.source, length)
        {
            Some(marks) => marks,
            None => {
                let find = |wanted| {
                    word.iter()
                        .position(|&byte| byte == wanted)
                        .unwrap_or(length)
                };
                (find(0), find(b'='))
            }
        };
        let cut = nul.min(length);
        let assignment = equals < cut && is_assignment_name(&word[..equals]);
        let word = append_word(words, bytes, cut);
        match delimiter {
            Some(b' ' | b'\t') => crate::log_debug!("yylex_token: end at WS"),
            Some(b'\n') => crate::log_debug!("yylex_token: end at EOL"),
            Some(byte) => crate::log_debug!("yylex_token: end at {}", LogBytes::new(&[byte])),
            None => crate::log_debug!("yylex_token: end at EOF"),
        }
        crate::log_debug!("yylex_token: {}", LogBytes::new(word));
        self.source
            .consume(length);
        Some(Ok(if assignment { Token::Assignment } else { Token::Word }))
    }

    /// The next character with line continuations removed: a newline after
    /// an odd run of backslashes is dropped with one of them, and still
    /// counts as a line.
    fn read_continued_character(&mut self) -> Option<u8> {
        if self.escapes != 0 {
            self.escapes -= 1;
            return Some(b'\\');
        }
        loop {
            let character = self
                .source
                .next_character();
            if character == Some(b'\\') {
                self.escapes += 1;
            } else if character == Some(b'\n') && self.escapes % 2 == 1 {
                self.line += 1;
                self.escapes -= 1;
            } else {
                if self.escapes != 0 {
                    self.source
                        .push_back(character);
                    self.escapes -= 1;
                    return Some(b'\\');
                }
                return character;
            }
        }
    }

    /// A `%` word, everything up to whitespace: a number, or a keyword after
    /// which `#{` starts a format.
    fn read_keyword(&mut self, words: &mut Vec<ParseArgument>) -> std::result::Result<Token, Rejected> {
        // Step 1: Assemble the keyword in the reusable token buffer.
        self.scratch
            .clear();
        self.scratch
            .push(b'%');
        let mut character = self.read_continued_character();
        while let Some(byte) = character {
            if is_delimiter(b" \t\n", byte) {
                break;
            }
            self.scratch
                .push(byte);
            character = self.read_continued_character();
        }
        self.source
            .push_back(character);
        let word = c_string_bytes(&self.scratch);
        crate::log_debug!("yylex_get_word: {}", LogBytes::new(word));

        // Step 2: Classify its NUL-cut bytes, keeping the keyword's format context.
        let is_number = word
            .iter()
            .all(|&byte| byte == b'%' || byte.is_ascii_digit());
        if is_number {
            append_word(words, &self.scratch, word.len());
            return Ok(Token::Word);
        }
        self.condition = true;
        match word {
            b"%hidden" => Ok(Token::Hidden),
            b"%if" => Ok(Token::If),
            b"%else" => Ok(Token::Else),
            b"%elif" => Ok(Token::Elif),
            b"%endif" => Ok(Token::Endif),
            _ => Err(Rejected(None)),
        }
    }

    /// The rest of a `#{` format, braces balanced; it may not span lines.
    fn read_format(&mut self, words: &mut Vec<ParseArgument>) -> std::result::Result<Token, Rejected> {
        // Step 1: Assemble a balanced format without crossing an uncontinued newline.
        self.scratch
            .clear();
        self.scratch
            .extend_from_slice(b"#{");
        let mut brackets = 1;
        loop {
            let mut character = self
                .read_continued_character()
                .ok_or(Rejected(None))?;
            if character == b'\n' {
                return Err(Rejected(None));
            }
            if character == b'#' {
                character = self
                    .read_continued_character()
                    .ok_or(Rejected(None))?;
                if character == b'\n' {
                    return Err(Rejected(None));
                }
                if character == b'{' {
                    brackets += 1;
                }
                self.scratch
                    .push(b'#');
            } else if character == b'}' {
                brackets -= 1;
                if brackets == 0 {
                    self.scratch
                        .push(b'}');
                    break;
                }
            }
            self.scratch
                .push(character);
        }
        // Step 2: Copy the C-string payload into its pending slot.
        let format = append_word(words, &self.scratch, c_string_bytes(&self.scratch).len());
        crate::log_debug!("yylex_format: {}", LogBytes::new(format));
        Ok(Token::Format)
    }

    /// One word starting with `first`, with its quotes removed and its
    /// escapes, `~` and `$` expanded. An unquoted blank, newline, `;` or `}`
    /// ends it; inside quotes a newline is kept and a following comment line
    /// is skipped.
    fn read_word(
        &mut self,
        first: u8,
        plain_prefix: usize,
        words: &mut Vec<ParseArgument>,
    ) -> std::result::Result<Token, Rejected> {
        // Step 1: Assemble the expanded word, keeping quote and continuation boundaries on the byte path.
        let mut state = QuoteState::None;
        // The state when the last character was taken: `~` expands only at
        // the start of the word or of a quoted part.
        let (mut character, mut last) = self.start_word(first, plain_prefix);
        loop {
            let Some(mut byte) = character else {
                crate::log_debug!("yylex_token: end at EOF");
                break;
            };
            if state == QuoteState::None && byte == b'\r' {
                byte = self.read_carriage_return();
                character = Some(byte);
            }
            if byte == b'\n' {
                if state == QuoteState::None {
                    crate::log_debug!("yylex_token: end at EOL");
                    break;
                }
                self.line += 1;
            }
            if state == QuoteState::None && matches!(byte, b' ' | b'\t') {
                crate::log_debug!("yylex_token: end at WS");
                break;
            }
            if state == QuoteState::None && matches!(byte, b';' | b'}') {
                crate::log_debug!("yylex_token: end at {}", LogBytes::new(&[byte]));
                break;
            }
            if byte == b'\n' {
                self.scratch
                    .push(b'\n');
                character = self.skip_quoted_line_start();
                continue;
            }
            // Step 2: expand boundary bytes or change quoting before consuming the next plain run.
            'next: {
                let unquoted_or_double = state != QuoteState::SingleQuotes;
                if byte == b'\\' && unquoted_or_double {
                    self.read_escape()?;
                } else if byte == b'~' && last != state && unquoted_or_double {
                    self.read_home()?;
                } else if byte == b'$' && unquoted_or_double {
                    self.read_variable()?;
                } else {
                    // A quote changes state but does not count as the last character taken.
                    if let Some(toggled) = state.toggled(byte) {
                        state = toggled;
                        break 'next;
                    }
                    self.scratch
                        .push(byte);
                }
                last = state;
            }
            if self.escapes == 0 {
                let class = match state {
                    QuoteState::DoubleQuotes => ByteClass::WordDoubleQuoted,
                    QuoteState::SingleQuotes => ByteClass::WordSingleQuoted,
                    _ => ByteClass::WordUnquoted,
                };
                let (blocks, source, scratch) = (&mut self.blocks, &mut self.source, &mut self.scratch);
                let length = blocks.run_length(source, class);
                if length != 0 {
                    let bytes = source.plain_bytes();
                    scratch.extend_from_slice(&bytes[..length]);
                    source.consume(length);
                    last = state;
                }
            }
            character = self.read_continued_character();
        }
        // Step 3: return the delimiter and emit only the bytes before the first NUL.
        Ok(self.finish_word(character, words))
    }

    /// Normalizes an unquoted CRLF to LF; a lone CR keeps its following character unread.
    fn read_carriage_return(&mut self) -> u8 {
        let next = self.read_continued_character();
        if next == Some(b'\n') {
            return b'\n';
        }
        self.source
            .push_back(next);
        b'\r'
    }

    /// Initializes a fallback word, retaining a classified prefix instead of scanning its bytes twice.
    /// `first` was consumed; the returned last-state distinguishes a prefix from a still-empty word.
    fn start_word(&mut self, first: u8, length: usize) -> (Option<u8>, QuoteState) {
        self.scratch
            .clear();
        if length == 0 {
            return (Some(first), QuoteState::Start);
        }
        self.scratch
            .push(first);
        self.scratch
            .extend_from_slice(
                &self
                    .source
                    .plain_bytes()[..length - 1],
            );
        self.source
            .consume(length - 1);
        (self.read_continued_character(), QuoteState::None)
    }

    /// Returns the word's delimiter to the source and emits/logs its NUL-cut expanded payload.
    fn finish_word(&mut self, delimiter: Option<u8>, words: &mut Vec<ParseArgument>) -> Token {
        self.source
            .push_back(delimiter);
        let bytes = c_string_bytes(&self.scratch);
        let token = Token::word(bytes);
        let word = append_word(words, &self.scratch, bytes.len());
        crate::log_debug!("yylex_token: {}", LogBytes::new(word));
        token
    }

    /// After a newline inside quotes: skips the next line's indent and, if it
    /// is a comment rather than a format, the line. Gives the character the
    /// word goes on with.
    fn skip_quoted_line_start(&mut self) -> Option<u8> {
        let mut character;
        loop {
            self.skip_plain_run(ByteClass::Blanks);
            character = self.read_continued_character();
            if !matches!(character, Some(b' ' | b'\t')) {
                break;
            }
        }
        if character != Some(b'#') {
            return character;
        }
        character = self.read_continued_character();
        if character.is_some_and(|byte| is_delimiter(b",#{}:", byte)) {
            self.source
                .push_back(character);
            return Some(b'#');
        }
        loop {
            self.skip_plain_run(ByteClass::CommentPlain);
            character = self.read_continued_character();
            if character == Some(b'\n') || character.is_none() {
                return character;
            }
        }
    }

    /// The character after a `\` in a word, appended to the token scratch.
    fn read_escape(&mut self) -> std::result::Result<(), Rejected> {
        let character = self
            .read_continued_character()
            .ok_or(Rejected(None))?;
        if (b'0'..=b'7').contains(&character) {
            // Octal: exactly three digits, at most \377.
            if character <= b'3'
                && let Some(second) = self.read_continued_character()
                && (b'0'..=b'7').contains(&second)
                && let Some(third) = self.read_continued_character()
                && (b'0'..=b'7').contains(&third)
            {
                let value = 64 * (character - b'0') + 8 * (second - b'0') + (third - b'0');
                self.scratch
                    .push(value);
                return Ok(());
            }
            return Err(Rejected(Some(CommandError::SyntaxOctalEscapeInvalid)));
        }
        let (kind, size) = match character {
            b'u' => (b'u', 4),
            b'U' => (b'U', 8),
            escaped => {
                self.scratch
                    .push(match escaped {
                        b'a' => 0x07,
                        b'b' => 0x08,
                        b'e' => 0x1b,
                        b'f' => 0x0c,
                        b's' => b' ',
                        b'v' => 0x0b,
                        b'r' => b'\r',
                        b'n' => b'\n',
                        b't' => b'\t',
                        other => other,
                    });
                return Ok(());
            }
        };

        // \uXXXX or \UXXXXXXXX: the code point, written as UTF-8.
        let invalid_argument = Rejected(Some(CommandError::SyntaxUnicodeEscapeInvalid {
            escape: kind,
        }));
        // C checked each digit with `isxdigit` (ASCII only in the locales tmux
        // runs in) and read them with `sscanf("%4x")`/`"%8x"`, which cannot
        // fail on such digits. Eight digits at most, so the value fits.
        let mut code_point: u32 = 0;
        for _ in 0..size {
            let character = self
                .read_continued_character()
                .ok_or(Rejected(None))?;
            if character == b'\n' {
                return Err(Rejected(None));
            }
            let Some(digit) = char::from(character).to_digit(16) else {
                return Err(invalid_argument);
            };
            code_point = code_point << 4 | digit;
        }
        let Some(character) = Utf8Char::from_codepoint(code_point) else {
            return Err(invalid_argument);
        };
        self.scratch
            .extend_from_slice(character.as_bytes());
        Ok(())
    }

    /// A `$NAME` or `${NAME}` in a word: the variable's value from the
    /// global environment is appended to the token scratch, or nothing if it is unset.
    /// A `$` not followed by a name stays as it is.
    fn read_variable(&mut self) -> std::result::Result<(), Rejected> {
        let first = self
            .read_continued_character()
            .ok_or(Rejected(None))?;
        let braced = first == b'{';
        let mut name = SmallVec::<[u8; 64]>::new();
        if !braced {
            if !is_variable_byte(first, true) {
                self.scratch
                    .push(b'$');
                self.source
                    .push_back(Some(first));
                return Ok(());
            }
            name.push(first);
        }
        loop {
            let character = self.read_continued_character();
            if braced && character == Some(b'}') {
                break;
            }
            let Some(byte) = character.filter(|&byte| is_variable_byte(byte, false)) else {
                if !braced {
                    self.source
                        .push_back(character);
                    break;
                }
                return Err(Rejected(Some(CommandError::SyntaxEnvironmentInvalid)));
            };
            if name.len() == NAME_LIMIT {
                return Err(Rejected(Some(CommandError::SyntaxEnvironmentTooLong)));
            }
            name.push(byte);
        }
        if let Some(value) = self.global_variable(&name) {
            crate::log_debug!("yylex_token_variable: {} -> {}", LogBytes::new(&name), LogBytes::new(&value));
            self.scratch
                .extend_from_slice(&value);
        }
        Ok(())
    }

    /// A `~` or `~user` at the start of a word: the home directory is
    /// appended to the token scratch. `~` alone takes `HOME` from the global
    /// environment, then the password entry.
    fn read_home(&mut self) -> std::result::Result<(), Rejected> {
        let mut name = SmallVec::<[u8; 64]>::new();
        while let Some(character) = self.read_continued_character() {
            if is_delimiter(b"/ \t\n\"'", character) {
                self.source
                    .push_back(Some(character));
                break;
            }
            if name.len() == NAME_LIMIT {
                return Err(Rejected(Some(CommandError::SyntaxUserTooLong)));
            }
            name.push(character);
        }
        let home = if name.is_empty() {
            self.global_variable(b"HOME")
        } else {
            None
        };
        let home = match home {
            Some(home) if !home.is_empty() => home,
            _ => {
                let home = if name.is_empty() {
                    account::user_home(rustix::process::getuid())
                } else {
                    account::user_home_by_name(&name)
                };
                home.ok_or(Rejected(None))?
            }
        };
        crate::log_debug!("yylex_token_tilde: ~{} -> {}", LogBytes::new(&name), LogBytes::new(&home));
        self.scratch
            .extend_from_slice(&home);
        Ok(())
    }

    /// The value of `name` in the global environment, if it is set.
    fn global_variable(&self, name: &[u8]) -> Option<BString> {
        let environment = self
            .environment
            .borrow();
        environment
            .find(name)?
            .value()
    }
}

/// Whether `byte` may appear in an environment variable name; the first
/// byte may not be a digit.
///
/// C asked `isdigit`/`isalnum`, which in the C locale and the UTF-8 locales
/// tmux requires hold for ASCII bytes only.
fn is_variable_byte(byte: u8, first: bool) -> bool {
    if first && byte.is_ascii_digit() {
        return false;
    }
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether `byte` ends a word delimited by `set`, as `strchr` on the
/// set's C string: its terminating NUL matches too.
fn is_delimiter(set: &[u8], byte: u8) -> bool {
    byte == 0 || set.contains(&byte)
}

/// Whether a word is `NAME=value` with a valid variable name.
fn is_assignment(word: &[u8]) -> bool {
    let Some(equals) = word
        .iter()
        .position(|&byte| byte == b'=')
    else {
        return false;
    };
    is_assignment_name(&word[..equals])
}

/// Accepts a nonempty ASCII environment name with a nondigit first byte, as `cmd-parse.y` does.
fn is_assignment_name(name: &[u8]) -> bool {
    let Some((&first, rest)) = name.split_first() else {
        return false;
    };
    is_variable_byte(first, true)
        && rest
            .iter()
            .all(|&byte| is_variable_byte(byte, false))
}

/// Constructs directly in the pending slot: returning a word first would reload its piecewise stores.
// Keep slot reservation in the lexer; only the window construction needs an opaque call boundary.
#[inline(always)]
fn append_word<'a>(words: &'a mut Vec<ParseArgument>, bytes: &[u8], length: usize) -> &'a mut ArgString {
    let slot = words.push_mut(ParseArgument::Value(ArgValue::String(ArgString::default())));
    let ParseArgument::Value(ArgValue::String(word)) = slot else {
        unreachable!("the appended slot is a string");
    };
    ArgString::from_window_into(bytes, length, word);
    word
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::error::{Error, Message};

    fn assert_word(lexer: &mut Lexer<'_, impl CharacterSource>, expected: &[u8], assignment: bool) {
        let mut words = Vec::new();
        match lexer.next_token(&mut words) {
            Ok(Token::Word) if !assignment => {}
            Ok(Token::Assignment) if assignment => {}
            _ => panic!("expected word {}, assignment {assignment}", expected.escape_ascii()),
        }
        assert_eq!(words.len(), 1);
        let ParseArgument::Value(ArgValue::String(word)) = &words[0] else {
            panic!("expected string payload");
        };
        assert_eq!(word.as_slice(), expected);
    }

    /// Given adjacent words, blanks and continuations, when punctuation is read, then only its byte is consumed.
    #[test]
    fn byte_tokens() {
        let core = crate::app::core::test_support::test_core();
        for (source, tokens) in [
            (b"a;tail".as_slice(), vec![(Token::Word, 17, b"a".as_slice()), (Token::Semicolon, 17, b"")]),
            (b"a}tail", vec![(Token::Word, 17, b"a".as_slice()), (Token::CloseBrace, 17, b"")]),
            (
                b" \t{ } ;\ntail",
                vec![
                    (Token::OpenBrace, 17, b""),
                    (Token::CloseBrace, 17, b""),
                    (Token::Semicolon, 17, b""),
                    (Token::Newline, 17, b""),
                ],
            ),
            (b"a\\\n;tail", vec![(Token::Word, 18, b"a"), (Token::Semicolon, 18, b"")]),
            (
                b"a\r\n;tail",
                vec![(Token::Word, 17, b"a"), (Token::Newline, 17, b""), (Token::Semicolon, 18, b"")],
            ),
            (b"\r;tail", vec![(Token::Word, 17, b"\r"), (Token::Semicolon, 17, b"")]),
            (b"\\; ;tail", vec![(Token::Word, 17, b";"), (Token::Semicolon, 17, b"")]),
        ] {
            let mut lexer = Lexer::new(
                BufferInput::new(source),
                core.mux_borrow()
                    .globals()
                    .global_environment(),
                17,
            );
            for (token, line, expected) in tokens {
                let mut words = Vec::new();
                assert!(
                    lexer
                        .next_token(&mut words)
                        .is_ok_and(|actual| actual == token),
                    "{}",
                    source.escape_ascii()
                );
                if token == Token::Word {
                    assert_eq!(words.len(), 1);
                    let ParseArgument::Value(ArgValue::String(word)) = &words[0] else {
                        panic!("expected string payload");
                    };
                    assert_eq!(word.as_slice(), expected);
                } else {
                    assert!(words.is_empty());
                }
                assert_eq!(lexer.line(), line);
            }
            let line = lexer.line() + u32::from(lexer.end_of_line);
            assert_word(&mut lexer, b"tail", false);
            assert_eq!(lexer.line(), line);
            assert!(
                lexer
                    .next_token(&mut Vec::new())
                    .is_ok_and(|token| token == Token::Newline)
            );
            assert!(
                lexer
                    .next_token(&mut Vec::new())
                    .is_ok_and(|token| token == Token::End)
            );
            assert_eq!(lexer.line(), line);
        }
    }

    /// Given assignments before and after a name, when tokenized, then assignment classification uses NUL-cut bytes.
    #[test]
    fn word_roles() {
        let core = crate::app::core::test_support::test_core();
        let mut lexer = Lexer::new(
            BufferInput::new(b"A=1 cmd B=2 C\0=3 D=4\0tail a'joined'"),
            core.mux_borrow()
                .globals()
                .global_environment(),
            17,
        );
        for (word, assignment) in [
            (b"A=1".as_slice(), true),
            (b"cmd", false),
            (b"B=2", true),
            (b"C", false),
            (b"D=4", true),
            (b"ajoined", false),
        ] {
            assert_word(&mut lexer, word, assignment);
            assert_eq!(lexer.line(), 17);
        }
    }

    fn oracle_class(index: usize) -> [bool; 256] {
        let (set, listed): (&[u8], bool) = match index {
            0 => (b" \t\n\r;}\\~$'\"", false),
            1 => (b"\n\\~$\"", false),
            2 => (b"\n\\'", false),
            3 => (b"\n\\", false),
            4 => (b" \t", true),
            _ => unreachable!(),
        };
        let mut table = [!listed; 256];
        for &byte in set {
            table[byte as usize] = listed;
        }
        table
    }

    fn oracle_run(bytes: &[u8], table: &[bool; 256], buffer: bool) -> usize {
        bytes
            .iter()
            .position(|&byte| !table[byte as usize] || (buffer && byte == 0xff))
            .unwrap_or(bytes.len())
    }

    /// Given words at inline and block edges, when terminated or joined, then bytes and delimiters stay intact.
    #[test]
    fn word_edges() {
        let core = crate::app::core::test_support::test_core();
        for length in [22, 23, 24, 62, 63, 64, 65, 127, 128, 4097] {
            let word = vec![b'x'; length];
            for suffix in [b"".as_slice(), b" ", b"\t", b"\n", b";", b"}"] {
                let contents = [word.as_slice(), suffix].concat();
                let mut lexer = Lexer::new(
                    BufferInput::new(&contents),
                    core.mux_borrow()
                        .globals()
                        .global_environment(),
                    17,
                );
                assert_word(&mut lexer, &word, false);
                assert_eq!(lexer.line(), 17);
                let expected = match suffix {
                    b";" => Token::Semicolon,
                    b"}" => Token::CloseBrace,
                    _ => Token::Newline,
                };
                assert!(
                    lexer
                        .next_token(&mut Vec::new())
                        .is_ok_and(|token| token == expected)
                );
                if matches!(suffix, b";" | b"}" | b"\n") {
                    assert!(
                        lexer
                            .next_token(&mut Vec::new())
                            .is_ok_and(|token| token == Token::Newline)
                    );
                }
                assert!(
                    lexer
                        .next_token(&mut Vec::new())
                        .is_ok_and(|token| token == Token::End)
                );
                assert_eq!(lexer.line(), if suffix == b"\n" { 18 } else { 17 });
            }
            for suffix in [b"'tail' ".as_slice(), b"\"tail\" ", b"\\\ntail ", b"\rtail "] {
                let contents = [word.as_slice(), suffix].concat();
                let expected =
                    [word.as_slice(), if suffix == b"\rtail " { b"\rtail" } else { b"tail" }].concat();
                let mut lexer = Lexer::new(
                    BufferInput::new(&contents),
                    core.mux_borrow()
                        .globals()
                        .global_environment(),
                    17,
                );
                assert_word(&mut lexer, &expected, false);
                assert_eq!(lexer.line(), if suffix == b"\\\ntail " { 18 } else { 17 });
            }
        }
    }

    /// Given plain runs at arbitrary positions, when skipped across blocks, then every class stops at its boundary.
    #[test]
    fn run_edges() {
        let core = crate::app::core::test_support::test_core();
        for (index, class) in [
            ByteClass::WordUnquoted,
            ByteClass::WordDoubleQuoted,
            ByteClass::WordSingleQuoted,
            ByteClass::CommentPlain,
            ByteClass::Blanks,
        ]
        .into_iter()
        .enumerate()
        {
            for length in [62, 63, 64, 65, 127, 128, 4097] {
                for prefix in [0, 1, 17, 63] {
                    let byte = if index == 4 { b' ' } else { b'x' };
                    let contents = [vec![b'?'; prefix], vec![byte; length], b"\nnext".to_vec()].concat();
                    let mut source = BufferInput::new(&contents);
                    source.consume(prefix);
                    let mut lexer = Lexer::new(
                        source,
                        core.mux_borrow()
                            .globals()
                            .global_environment(),
                        0,
                    );
                    lexer.skip_plain_run(class);
                    assert_eq!(
                        lexer
                            .source
                            .next_character(),
                        Some(b'\n')
                    );
                    assert_eq!(
                        lexer
                            .source
                            .next_character(),
                        Some(b'n')
                    );
                }
            }
        }
    }

    /// Given NUL and equals at block edges or byte zero, when lexed, then the NUL cut precedes assignment checks.
    #[test]
    fn nul_equals() {
        let core = crate::app::core::test_support::test_core();
        let mux = core.mux_borrow();
        for index in [0, 1, 62, 63, 64, 65, 127, 128] {
            for (nul, equals) in [(index, index + 1), (index + 1, index)] {
                let mut word = vec![b'A'; 131];
                word[nul] = 0;
                word[equals] = b'=';
                let contents = [word.as_slice(), b" tail\n"].concat();
                let mut lexer = Lexer::new(
                    BufferInput::new(&contents),
                    mux.globals()
                        .global_environment(),
                    9,
                );
                assert_word(&mut lexer, &word[..nul], equals > 0 && equals < nul);
                assert_word(&mut lexer, b"tail", false);
                assert_eq!(lexer.line(), 9);
            }
            let mut word = vec![b'A'; 131];
            word[index] = b'=';
            for suffix in [b" ".as_slice(), b"", b"'tail' "] {
                let contents = [word.as_slice(), suffix].concat();
                let expected = [word.as_slice(), if suffix == b"'tail' " { b"tail" } else { b"" }].concat();
                let mut lexer = Lexer::new(
                    BufferInput::new(&contents),
                    mux.globals()
                        .global_environment(),
                    0,
                );
                assert_word(&mut lexer, &expected, index != 0);
            }
        }
        for word in [b"1A=x".as_slice(), b"A-B=x", b"\x80=x", b"=x", b"A=x=y", b"A_1=x"] {
            let contents = [word, b" "].concat();
            let mut lexer = Lexer::new(
                BufferInput::new(&contents),
                mux.globals()
                    .global_environment(),
                0,
            );
            assert_word(&mut lexer, word, matches!(word, b"A=x=y" | b"A_1=x"));
        }
    }

    /// Given signed-char EOF markers, when read after or inside a word, then each marker is consumed without sticking.
    #[test]
    fn buffer_markers() {
        let core = crate::app::core::test_support::test_core();
        for length in [1, 62, 63, 64, 65, 127, 128] {
            let word = vec![b'x'; length];
            for separator in [b"".as_slice(), b" "] {
                let contents = [word.as_slice(), separator, b"\xfftail \xffafter"].concat();
                let mut lexer = Lexer::new(
                    BufferInput::new(&contents),
                    core.mux_borrow()
                        .globals()
                        .global_environment(),
                    17,
                );
                assert_word(&mut lexer, &word, false);
                if !separator.is_empty() {
                    assert!(
                        lexer
                            .next_token(&mut Vec::new())
                            .is_ok_and(|token| token == Token::Newline)
                    );
                }
                assert_word(&mut lexer, b"tail", false);
                let expected = if separator.is_empty() {
                    Token::Newline
                } else {
                    Token::End
                };
                assert!(
                    lexer
                        .next_token(&mut Vec::new())
                        .is_ok_and(|token| token == expected)
                );
                assert_word(&mut lexer, b"after", false);
                assert_eq!(lexer.line(), 17);
            }
        }
    }

    /// Given a read across offset 64, when pushed back, then a buffer rewinds the source byte rather than the supplied byte.
    #[test]
    fn buffer_push() {
        let core = crate::app::core::test_support::test_core();
        let contents = [vec![b'x'; 64], b";tail".to_vec()].concat();
        let mut lexer = Lexer::new(
            BufferInput::new(&contents),
            core.mux_borrow()
                .globals()
                .global_environment(),
            0,
        );
        lexer.skip_plain_run(ByteClass::WordUnquoted);
        assert_eq!(
            lexer
                .source
                .next_character(),
            Some(b';')
        );
        lexer
            .source
            .push_back(Some(b'?'));
        assert_eq!(
            lexer
                .source
                .next_character(),
            Some(b';')
        );
        lexer
            .source
            .push_back(Some(b';'));
        assert!(
            lexer
                .next_token(&mut Vec::new())
                .is_ok_and(|token| token == Token::Semicolon)
        );
        assert_word(&mut lexer, b"tail", false);
        let mut source = BufferInput::new(b"\xffx");
        assert_eq!(source.next_character(), None);
        source.push_back(None);
        assert_eq!(source.next_character(), Some(b'x'));
        source.push_back(Some(b'y'));
        assert_eq!(source.next_character(), Some(b'x'));
        assert_eq!(source.next_character(), None);
        source.push_back(None);
        assert_eq!(source.next_character(), None);
    }

    /// Given random byte strings containing every special byte, when queried for each class, then runs match the table walk.
    #[test]
    fn random_runs() {
        let classes = [
            ByteClass::WordUnquoted,
            ByteClass::WordDoubleQuoted,
            ByteClass::WordSingleQuoted,
            ByteClass::CommentPlain,
            ByteClass::Blanks,
        ];
        let mut seed = 0x8a5c_79d3_u32;
        for length in [0, 1, 22, 23, 24, 62, 63, 64, 65, 127, 128, 257, 4097] {
            let mut bytes = vec![0; length];
            for byte in &mut bytes {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                *byte = seed as u8;
            }
            bytes.extend_from_slice(b" \t\n\r;}\\~$'\"\0=\xff{#%");
            for (index, class) in classes
                .iter()
                .enumerate()
            {
                let table = oracle_class(index);
                let mut source = BufferInput::new(&bytes);
                let mut cache = BlockCache::default();
                for offset in 0..bytes.len() {
                    let actual = cache.run_length(&source, *class);
                    assert_eq!(
                        actual,
                        oracle_run(&bytes[offset..], &table, true),
                        "class {index}, offset {offset}"
                    );
                    let _ = source.next_character();
                }
            }
        }
    }

    /// [`FileInput`] keeps the `getc`/`ungetc` behaviour the lexer relied on.
    /// These cases come from a differential run against glibc's `FILE`.
    mod file_input {
        use super::*;
        use crate::app::core::test_support::test_core;
        use std::path::{Path, PathBuf};

        #[derive(Clone, Copy, Debug)]
        enum Step {
            Read,
            PushBack(Option<u8>),
        }

        fn scratch_file(case: &str, contents: &[u8]) -> PathBuf {
            let directory = Path::new(env!("SOMA_REPO_ROOT"))
                .join("_ref/tmp")
                .join(format!("cmd-parse-file-input-{case}-{}", std::process::id()));
            std::fs::create_dir_all(&directory).expect("failed to create scratch directory");
            let path = directory.join("input.conf");
            std::fs::write(&path, contents).expect("failed to write scratch file");
            path
        }

        /// What each read returned.
        fn reads(path: &Path, steps: &[Step]) -> Vec<Option<u8>> {
            let mut input = FileInput::new(File::open(path).expect("failed to open scratch file"));
            let mut reads = Vec::new();
            for step in steps {
                match *step {
                    Step::Read => reads.push(input.next_character()),
                    Step::PushBack(character) => input.push_back(character),
                }
            }
            reads
        }

        fn remove_scratch(path: &Path) {
            std::fs::remove_dir_all(
                path.parent()
                    .expect("scratch directory"),
            )
            .expect("failed to clean scratch directory");
        }

        fn compare_sources(environment: &RefCell<Environment>, contents: &[u8], input: FileInput, case: &str) {
            let mut buffer = Lexer::new(BufferInput::new(contents), environment, 17);
            let mut file = Lexer::new(input, environment, 17);
            for index in 0..contents.len() + 3 {
                let mut left = Vec::new();
                let mut right = Vec::new();
                let buffered = buffer.next_token(&mut left);
                let filed = file.next_token(&mut right);
                assert_eq!(buffer.line(), file.line(), "{case}, token {index}");
                match (buffered, filed) {
                    (Ok(buffered), Ok(filed)) => {
                        assert_eq!(
                            mem::discriminant(&buffered),
                            mem::discriminant(&filed),
                            "{case}, token {index}"
                        );
                        if matches!(buffered, Token::Word | Token::Assignment | Token::Format) {
                            assert_eq!(left.len(), 1);
                            assert_eq!(right.len(), 1);
                            let ParseArgument::Value(ArgValue::String(left)) = &left[0] else {
                                panic!("expected buffer string payload");
                            };
                            let ParseArgument::Value(ArgValue::String(right)) = &right[0] else {
                                panic!("expected file string payload");
                            };
                            assert_eq!(left.as_slice(), right.as_slice(), "{case}, token {index}");
                        } else {
                            assert!(left.is_empty() && right.is_empty());
                        }
                        if buffered == Token::End {
                            return;
                        }
                    }
                    (Err(Rejected(left)), Err(Rejected(right))) => {
                        let left = left.map(|error| Error::from(error).message());
                        let right = right.map(|error| Error::from(error).message());
                        assert_eq!(left, right, "{case}, token {index}");
                        return;
                    }
                    _ => panic!("{case}, token {index}: only one source rejected the token"),
                }
            }
            panic!("{case}: lexer did not reach end of input");
        }

        /// Given a byte corpus without 0xff, when read in different file chunks, then tokens and lines match buffers.
        #[test]
        fn sources_equal() {
            // Given
            let fixture = test_core();
            let core = &*fixture;
            let mux = core.mux_borrow();
            let globals = mux.globals();
            globals
                .global_environment()
                .borrow_mut()
                .set(b"VAR", b"value with spaces", false);
            globals
                .global_environment()
                .borrow_mut()
                .set(b"HOME", b"/lexer-home", false);
            let sources: &[&[u8]] = &[
                b"A=1 cmd B=2;next} \t{ }\na\\\n;tail\r\n\r;end",
                b" \talpha 'single \"nested\" ; } $VAR ~' \"double 'nested' ; }\" pre'part'\"part\"post; { }\n",
                br"A=value \000tail \101 \377 \u0041 \u00e9 \U0001F600 \n \t \s \q \\",
                b"$VAR ${VAR} $UNSET ${UNSET} $ $9 '$VAR' \"${VAR}\"\n",
                b"~/start \"~/double\" '~literal' prefix\"~/quoted\" \"part\"~/after a~b \"a~b\"\n",
                b"a\0hidden 'b\0hidden' \"c\0hidden\" A=value\0hidden \0tail\n",
                b"plain\rnext\r\n\"first\r\n \t# skipped \\\n continued\n \t#{kept}\n last\"\r\n'first\r\n \t# skipped\n \t#{kept}\n last'\r\n",
                b"%if #{==:#{VAR},value} yes %elif #{1} no %else maybe %endif\n%hidden A=x\n%123 %%\n",
                b"%if #{continued\\\nformat}\n",
                b"# comment without a final newline",
                b"\"unfinished quote",
                b"'unfinished quote",
                br"\400",
                br"\08x",
                br"\u004G",
                br"\UFFFFFFFF",
                b"\\u00\n1",
                b"\\U0000",
                b"\\",
                b"$",
                b"${bad-name}",
                b"%if #{unclosed",
                b"%if #{first\nsecond}",
                b"%if\0extra #{1}",
                b"%invalid",
                b"",
            ];
            let mut corpus: Vec<Vec<u8>> = sources
                .iter()
                .map(|source| source.to_vec())
                .collect();
            for count in 0..=6 {
                for (prefix, suffix) in [
                    (b"word".as_slice(), b"tail\n".as_slice()),
                    (b"# comment", b"continued\nnext\n"),
                    (b"'single", b"tail'\n"),
                    (b"\"double", b"tail\"\n"),
                    (b" \t", b" \tnext\n"),
                ] {
                    corpus.push([prefix, &vec![b'\\'; count], b"\n", suffix].concat());
                }
            }
            for length in [22, 23, 24, 4097, 8193] {
                let word = vec![b'x'; length];
                corpus.push([word.as_slice(), b" '", &word, b"' \"", &word, b"\" short\n"].concat());
            }
            for length in [62, 63, 64, 65, 127, 128] {
                let word = vec![b'A'; length];
                corpus.push([word.as_slice(), b"=x\0hidden;tail}\n", &word, b"'joined'\n"].concat());
                corpus.push([vec![b' '; length], b"#".to_vec(), word.clone(), b"\nnext\n".to_vec()].concat());
            }

            // When / Then
            for (index, contents) in corpus
                .iter()
                .enumerate()
            {
                let path = scratch_file(&format!("equivalence-{index}"), contents);
                for capacity in [Some(1), Some(2), Some(3), Some(7), None] {
                    let file = File::open(&path).expect("failed to open scratch file");
                    let reader = match capacity {
                        Some(capacity) => BufReader::with_capacity(capacity, file),
                        None => BufReader::new(file),
                    };
                    let input = FileInput {
                        reader,
                        position: 0,
                        pushed_back: Vec::new(),
                        at_end: false,
                    };
                    compare_sources(
                        globals.global_environment(),
                        contents,
                        input,
                        &format!("corpus {index}, capacity {capacity:?}"),
                    );
                }
                remove_scratch(&path);
            }
        }

        /// Every byte is a character of its own, 0xff included; a buffer's
        /// signed `char` turned that one into `EOF`.
        #[test]
        fn bytes_read_as_unsigned_characters() {
            let path = scratch_file("unsigned", b"\xff\x80a\0\r\n");
            assert_eq!(
                reads(&path, &[Step::Read; 7]),
                [Some(0xff), Some(0x80), Some(0x61), Some(0), Some(0x0d), Some(0x0a), None]
            );
            remove_scratch(&path);
        }

        /// Given 0xff in file words at block edges, when lexed, then it remains data across refills.
        #[test]
        fn file_markers() {
            let core = crate::app::core::test_support::test_core();
            for index in [0, 62, 63, 64, 65, 127, 128] {
                let word = [vec![b'x'; index], b"\xfftail".to_vec()].concat();
                let contents = [word.as_slice(), b" \xff\n"].concat();
                let path = scratch_file(&format!("marker-{index}"), &contents);
                for capacity in [1, 2, 3, 7, 64, 129, 8192] {
                    let mut input = FileInput::new(File::open(&path).expect("scratch file"));
                    input.reader = BufReader::with_capacity(capacity, File::open(&path).expect("scratch file"));
                    let mut lexer = Lexer::new(
                        input,
                        core.mux_borrow()
                            .globals()
                            .global_environment(),
                        0,
                    );
                    assert_word(&mut lexer, &word, false);
                    assert_word(&mut lexer, b"\xff", false);
                    assert!(
                        lexer
                            .next_token(&mut Vec::new())
                            .is_ok_and(|token| token == Token::Newline)
                    );
                }
                remove_scratch(&path);
            }
        }

        /// Given a cached run across a reader boundary, when foreign bytes are pushed, then LIFO bytes precede plain data.
        #[test]
        fn file_push() {
            let contents = [vec![b'x'; 64], b";tail".to_vec()].concat();
            let path = scratch_file("block-push", &contents);
            let core = crate::app::core::test_support::test_core();
            let mut input = FileInput::new(File::open(&path).expect("scratch file"));
            input.reader = BufReader::with_capacity(64, File::open(&path).expect("scratch file"));
            let mut lexer = Lexer::new(
                input,
                core.mux_borrow()
                    .globals()
                    .global_environment(),
                0,
            );
            assert_eq!(
                lexer
                    .source
                    .next_character(),
                Some(b'x')
            );
            lexer.skip_plain_run(ByteClass::WordUnquoted);
            assert_eq!(
                lexer
                    .source
                    .next_character(),
                Some(b';')
            );
            lexer
                .source
                .push_back(Some(b'z'));
            lexer
                .source
                .push_back(Some(b'y'));
            assert!(
                lexer
                    .source
                    .plain_bytes()
                    .is_empty()
            );
            assert_eq!(
                lexer
                    .source
                    .next_character(),
                Some(b'y')
            );
            assert!(
                lexer
                    .source
                    .plain_bytes()
                    .is_empty()
            );
            assert_eq!(
                lexer
                    .source
                    .next_character(),
                Some(b'z')
            );
            assert_eq!(
                lexer
                    .source
                    .plain_bytes(),
                b"tail"
            );
            assert_word(&mut lexer, b"tail", false);
            remove_scratch(&path);
        }

        /// Pushed-back characters come out last in first out, even ones the file
        /// never held there; end of input is ignored.
        #[test]
        fn push_back_is_a_stack_of_bytes() {
            let path = scratch_file("push-back", b"ab");
            let steps = [
                Step::Read,
                Step::PushBack(None),
                Step::PushBack(Some(b'x')),
                Step::PushBack(Some(0xff)),
                Step::PushBack(Some(0xfb)),
                Step::Read,
                Step::Read,
                Step::Read,
                Step::Read,
                Step::Read,
            ];
            assert_eq!(reads(&path, &steps), [Some(b'a'), Some(0xfb), Some(0xff), Some(b'x'), Some(b'b'), None]);
            remove_scratch(&path);
        }

        /// End of file stays until a character is pushed back past it.
        #[test]
        fn end_of_file_sticks_until_a_push_back() {
            let path = scratch_file("end", b"a");
            let steps = [Step::Read, Step::Read, Step::Read, Step::PushBack(Some(b'z')), Step::Read, Step::Read];
            assert_eq!(reads(&path, &steps), [Some(b'a'), None, None, Some(b'z'), None]);
            remove_scratch(&path);
        }

        /// A read error reads as `EOF`, the way `getc` reported it.
        #[test]
        fn a_read_error_reads_as_end_of_file() {
            let path = scratch_file("directory", b"");
            let directory = path
                .parent()
                .expect("scratch directory");
            let steps = [Step::Read, Step::PushBack(Some(b'q')), Step::Read, Step::Read];
            assert_eq!(reads(directory, &steps), [None, Some(b'q'), None]);
            remove_scratch(&path);
        }

        /// Given repeated read errors, when getc reports EOF, then it does not hide the reader's data position.
        #[test]
        fn read_errors_do_not_stick() {
            let path = scratch_file("non-sticky-error", b"");
            let directory = path
                .parent()
                .expect("scratch directory");
            let mut source = FileInput::new(File::open(directory).expect("scratch directory"));
            for _ in 0..2 {
                assert_eq!(source.next_character(), None);
                assert_eq!(source.plain_position(), Some(0));
                assert!(
                    source
                        .plain_bytes()
                        .is_empty()
                );
            }
            source.push_back(Some(b'q'));
            assert_eq!(source.plain_position(), None);
            assert_eq!(source.next_character(), Some(b'q'));
            assert_eq!(source.plain_position(), Some(0));
            remove_scratch(&path);
        }

        /// Reads past the reader's first block, so refills keep every byte.
        #[test]
        fn long_files_read_in_order() {
            let contents: Vec<u8> = (0..=255)
                .cycle()
                .take(20000)
                .collect();
            let path = scratch_file("long", &contents);
            let mut expected: Vec<Option<u8>> = contents
                .iter()
                .copied()
                .map(Some)
                .collect();
            expected.push(None);
            assert_eq!(reads(&path, &vec![Step::Read; contents.len() + 1]), expected);
            remove_scratch(&path);
        }

        /// Given NUL and equals produced by quotes, escapes or expansions across block edges,
        /// when buffer and file words are assembled, then only a valid name before the NUL cut assigns.
        #[test]
        fn assembled() {
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            globals
                .global_environment()
                .borrow_mut()
                .set(b"VAL", b"A=1", false);
            for prefix in [0, 62, 63, 64, 65, 127] {
                for (source, expected, assignment) in [
                    (b"'A\0=1'".as_slice(), b"A".as_slice(), false),
                    (b"\"A=1\0hidden\"", b"A=1", true),
                    (br"A\000=1", b"A", false),
                    (br"A\=1\000hidden", b"A=1", true),
                    (br"A\u0000=1", b"A", false),
                    (br"A\u003d1", b"A=1", true),
                    (b"\"$VAL\"", b"A=1", true),
                    (b"'1A'=x", b"1A=x", false),
                    (b"'A-B'=x", b"A-B=x", false),
                    (b"''=x", b"=x", false),
                ] {
                    let bytes = [vec![b' '; prefix], source.to_vec(), b" tail".to_vec()].concat();
                    let mut buffer = Lexer::new(BufferInput::new(&bytes), globals.global_environment(), 17);
                    assert_word(&mut buffer, expected, assignment);
                    assert_word(&mut buffer, b"tail", false);
                    let path = scratch_file("assembled", &bytes);
                    for capacity in [1, 3, 7, 64, 128] {
                        let file = File::open(&path).expect("scratch file");
                        let input = FileInput::from_reader(BufReader::with_capacity(capacity, file));
                        let mut lexer = Lexer::new(input, globals.global_environment(), 17);
                        assert_word(&mut lexer, expected, assignment);
                        assert_word(&mut lexer, b"tail", false);
                        assert_eq!(lexer.line(), 17);
                    }
                    remove_scratch(&path);
                }
            }
        }
    }

    /// The lexer's ASCII classes and hex reading, which replaced libc's
    /// `ctype` table and `sscanf`. These cases come from a differential run
    /// against glibc in the C and UTF-8 locales.
    mod lexer_character_classes {
        use super::*;
        use crate::app::core::test_support::test_core;

        #[test]
        fn variable_names_are_ascii_letters_digits_and_underscores() {
            for byte in *b"Az_" {
                assert!(is_variable_byte(byte, true), "{byte:#x}");
            }
            assert!(!is_variable_byte(b'7', true));
            assert!(is_variable_byte(b'7', false));
            for byte in [b'=', b'-', b'.', b'$', 0x80, 0xe9, 0xff] {
                assert!(!is_variable_byte(byte, false), "{byte:#x}");
            }
            assert!(is_assignment(b"A_1=x"));
            for word in [&b"1A=x"[..], b"=x", b"A-B=x", b"caf\xe9=x", b"NAME"] {
                assert!(!is_assignment(word), "{}", word.escape_ascii());
            }
        }

        /// The digits after `\u` or `\U`, read by the lexer; `Err` when it
        /// rejects them, with its diagnostic if it has one.
        fn unicode_escape(
            environment: &RefCell<Environment>,
            source: &[u8],
        ) -> std::result::Result<Vec<u8>, Vec<u8>> {
            let mut lexer = Lexer::new(BufferInput::new(source), environment, 0);
            match lexer.read_escape() {
                Ok(()) => Ok(lexer.scratch),
                Err(Rejected(None)) => Err(Vec::new()),
                Err(Rejected(Some(kind))) => Err(Error::from(kind).message()),
            }
        }

        /// Given a UTF-8 role locale, Unicode escapes keep glibc's extended encodings and invalid arguments.
        #[test]
        fn unicode_escapes_keep_locale_encoding_beyond_unicode() {
            // Given
            let _ctype = test_core();
            let mux = _ctype.mux_borrow();
            let cases: &[(&[u8], &[u8])] = &[
                (b"u0000", b"\0"),
                (b"u00e9", b"\xc3\xa9"),
                (b"u0301", b"\xcc\x81"),
                (b"u4e16", b"\xe4\xb8\x96"),
                (b"U0001F600", b"\xf0\x9f\x98\x80"),
                (b"U0010FFFF", b"\xf4\x8f\xbf\xbf"),
                (b"U00110000", b"\xf4\x90\x80\x80"),
                (b"U00200000", b"\xf8\x88\x80\x80\x80"),
                (b"U04000000", b"\xfc\x84\x80\x80\x80\x80"),
                (b"U7FFFFFFF", b"\xfd\xbf\xbf\xbf\xbf\xbf"),
            ];
            for &(source, expected) in cases {
                // When / Then
                assert_eq!(
                    unicode_escape(
                        mux.globals()
                            .global_environment(),
                        source
                    ),
                    Ok(expected.to_vec()),
                    "{source:?}"
                );
            }
            for source in [b"uD800".as_slice(), b"uDFFF", b"U0000D800", b"U80000000", b"UFFFFFFFF"] {
                // When / Then
                let kind = source[0];
                let expected = [b"invalid \\".as_slice(), &[kind], b" argument"].concat();
                assert_eq!(
                    unicode_escape(
                        mux.globals()
                            .global_environment(),
                        source
                    ),
                    Err(expected),
                    "{source:?}"
                );
                assert_eq!(
                    unicode_escape(
                        mux.globals()
                            .global_environment(),
                        b"u0041"
                    ),
                    Ok(b"A".to_vec()),
                    "after {source:?}"
                );
            }
        }

        #[test]
        fn unicode_escapes_take_hex_digits_in_either_case() {
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            assert_eq!(
                unicode_escape(
                    mux.globals()
                        .global_environment(),
                    b"u0041"
                ),
                Ok(b"A".to_vec())
            );
            assert_eq!(
                unicode_escape(
                    mux.globals()
                        .global_environment(),
                    b"u004a"
                ),
                Ok(b"J".to_vec())
            );
            assert_eq!(
                unicode_escape(
                    mux.globals()
                        .global_environment(),
                    b"U0000004B"
                ),
                Ok(b"K".to_vec())
            );
            assert_eq!(
                unicode_escape(
                    mux.globals()
                        .global_environment(),
                    b"u004G"
                ),
                Err(b"invalid \\u argument".to_vec())
            );
            assert_eq!(
                unicode_escape(
                    mux.globals()
                        .global_environment(),
                    b"U0000\xe941"
                ),
                Err(b"invalid \\U argument".to_vec())
            );
            // A newline or the end of input rejects the word silently.
            assert_eq!(
                unicode_escape(
                    mux.globals()
                        .global_environment(),
                    b"u00\n1"
                ),
                Err(Vec::new())
            );
            assert_eq!(
                unicode_escape(
                    mux.globals()
                        .global_environment(),
                    b"u00"
                ),
                Err(Vec::new())
            );
        }
    }
}
