/*****************************************************************************
 * Copyright 2018-2024,2025 Thomas E. Dickey                                 *
 * Copyright 1998-2016,2017 Free Software Foundation, Inc.                   *
 *                                                                           *
 * Permission is hereby granted, free of charge, to any person obtaining a   *
 * copy of this software and associated documentation files (the             *
 * "Software"), to deal in the Software without restriction, including       *
 * without limitation the rights to use, copy, modify, merge, publish,       *
 * distribute, distribute with modifications, sublicense, and/or sell        *
 * copies of the Software, and to permit persons to whom the Software is     *
 * furnished to do so, subject to the following conditions:                  *
 *                                                                           *
 * The above copyright notice and this permission notice shall be included   *
 * in all copies or substantial portions of the Software.                    *
 *                                                                           *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS   *
 * OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF                *
 * MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.    *
 * IN NO EVENT SHALL THE ABOVE COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,    *
 * DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR     *
 * OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR     *
 * THE USE OR OTHER DEALINGS IN THE SOFTWARE.                                *
 *                                                                           *
 * Except as contained in this notice, the name(s) of the above copyright    *
 * holders shall not be used in advertising or otherwise to promote the      *
 * sale, use or other dealings in this Software without prior written        *
 * authorization.                                                            *
 ****************************************************************************/

//! Typed Rust port of ncurses 6.6 terminfo parameter expansion.
//!
//! Derived from `ncurses/tinfo/lib_tparm.c` (`parse_format`,
//! `_nc_tparm_analyze`, and `tparam_internal`) in the fixed ncurses 6.6
//! source at `_ref/code/ncurses-6.6`. The stack size comes from that source's
//! `ncurses/term.priv.h`.

use std::cell::Cell;
use std::io::Write as _;

const PARAM_COUNT: usize = 9;
const STACK_SIZE: usize = 20;
const VARIABLE_COUNT: usize = 26;

/// Uppercase `%P`/`%g` variables shared by every terminal of one role.
///
/// # Examples
///
/// ```
/// use soma_terminfo::tparm::{Param, Variables, expand};
///
/// let variables = Variables::default();
/// assert_eq!(expand(&variables, b"%p1%PA", &[Param::Number(42)]), Some(Vec::new()));
/// assert_eq!(expand(&variables, b"%gA%d", &[]).as_deref(), Some(b"42".as_slice()));
/// ```
pub type Variables = Cell<[i32; VARIABLE_COUNT]>;

/// Caller-supplied numeric or borrowed byte-string parameter for one capability expansion.
/// The analyzed format determines each parameter's required kind; no C varargs cross this boundary.
///
/// # Examples
///
/// ```
/// use soma_terminfo::tparm::{Param, Variables, expand};
///
/// let params = [Param::Number(7), Param::String(b"raw\xff")];
/// let output = expand(&Variables::default(), b"%p1%d:%p2%s", &params);
/// assert_eq!(output.as_deref(), Some(b"7:raw\xff".as_slice()));
/// ```
#[derive(Clone, Copy, Debug)]
pub enum Param<'a> {
    /// A C-width integer for arithmetic, character, or numeric-format operations.
    Number(i32),
    /// Borrowed raw bytes for string operations; no UTF-8 conversion is performed.
    String(&'a [u8]),
}

/// Typed interpreter operand, owning a C-width integer or borrowing parameter bytes for this expansion.
#[derive(Clone, Copy)]
enum Value<'a> {
    Number(i32),
    String(&'a [u8]),
}

/// ncurses-style inferred parameter count, explicit `%p` extent and string-parameter bit mask.
/// Used to validate the caller's signature and select legacy implicit-stack initialization.
#[derive(Clone, Copy)]
struct Analysis {
    actual_count: usize,
    explicit_count: usize,
    string_mask: u16,
}

/// Fixed-capacity operand stack for one expansion, mirroring ncurses' twenty-entry tparm stack.
/// Overflow pushes are ignored; underflow or wrong-kind pops yield numeric zero or an empty string.
struct Stack<'a> {
    values: [Value<'a>; STACK_SIZE],
    used: usize,
}

impl<'a> Stack<'a> {
    /// Starts an empty operand stack with zero-initialized backing slots for legacy `%i` replacement.
    fn new() -> Self {
        Self {
            values: [Value::Number(0); STACK_SIZE],
            used: 0,
        }
    }

    /// Pushes a typed operand when capacity remains, silently ignoring overflow as fixed ncurses does.
    fn push(&mut self, value: Value<'a>) {
        if self.used < STACK_SIZE {
            self.values[self.used] = value;
            self.used += 1;
        }
    }

    /// Consumes the top operand as a number; underflow or a string operand produces zero.
    fn pop_number(&mut self) -> i32 {
        if self.used == 0 {
            return 0;
        }
        self.used -= 1;
        match self.values[self.used] {
            Value::Number(value) => value,
            Value::String(_) => 0,
        }
    }

    /// Consumes the top operand as borrowed bytes; underflow or a numeric operand produces an empty slice.
    fn pop_string(&mut self) -> &'a [u8] {
        if self.used == 0 {
            return &[];
        }
        self.used -= 1;
        match self.values[self.used] {
            Value::Number(_) => &[],
            Value::String(value) => value,
        }
    }

    fn replace(&mut self, index: usize, value: Value<'a>) {
        self.values[index] = value;
    }
}

/// Expands one terminfo capability, or `None` when `params` do not match what
/// it takes. The format ends at its first NUL.
///
/// ncurses hands back a C string, so the expansion ends at its first NUL too:
/// a `%c` of a nonzero multiple of 256 cuts it short there.
/// Successful interpretation updates the role-shared uppercase variables; lowercase variables
/// are fresh for each call. Rejected signatures leave shared variables unchanged.
///
/// # Examples
///
/// ```
/// use soma_terminfo::tparm::{Param, Variables, expand};
///
/// let variables = Variables::default();
/// let output = expand(&variables, b"\x1b[%i%p1%d;%p2%dH", &[Param::Number(0), Param::Number(4)]);
/// assert_eq!(output.as_deref(), Some(b"\x1b[1;5H".as_slice()));
/// assert_eq!(expand(&variables, b"%p1%s", &[Param::Number(4)]), None);
/// ```
pub fn expand(variables: &Variables, format: &[u8], params: &[Param<'_>]) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    expand_into(variables, format, params, &mut output)?;
    Some(output)
}

/// Replaces a caller-owned expansion buffer, retaining capacity even when a signature is rejected.
///
/// # Examples
///
/// ```
/// use soma_terminfo::tparm::{Param, Variables, expand_into};
///
/// let variables = Variables::default();
/// let mut output = Vec::with_capacity(64);
/// assert_eq!(expand_into(&variables, b"%p1%03d", &[Param::Number(7)], &mut output), Some(()));
/// assert_eq!(output, b"007");
/// let capacity = output.capacity();
/// assert_eq!(expand_into(&variables, b"%p1%s", &[Param::Number(7)], &mut output), None);
/// assert!(output.is_empty());
/// assert_eq!(output.capacity(), capacity);
/// ```
pub fn expand_into(
    variables: &Variables,
    format: &[u8],
    params: &[Param<'_>],
    output: &mut Vec<u8>,
) -> Option<()> {
    output.clear();
    let format = match format
        .iter()
        .position(|byte| *byte == 0)
    {
        Some(end) => &format[..end],
        None => format,
    };
    let analysis = analyze(format);
    if analysis.actual_count != params.len() || params.len() > PARAM_COUNT {
        return None;
    }

    let supplied_mask = params
        .iter()
        .enumerate()
        .fold(0_u16, |mask, (index, param)| match param {
            Param::Number(_) => mask,
            Param::String(_) => mask | (1 << index),
        });
    if supplied_mask != analysis.string_mask {
        return None;
    }

    let mut static_variables = variables.get();
    output.reserve(format.len() + 1);
    interpret(&mut static_variables, format, params, analysis, output);
    variables.set(static_variables);
    if let Some(end) = output
        .iter()
        .position(|byte| *byte == 0)
    {
        output.truncate(end);
    }
    Some(())
}

/// Infers parameter count and string kinds without evaluating the capability or changing variables.
/// Port of ncurses `_nc_tparm_analyze()`; combines explicit `%p` references with coarse legacy
/// stack consumption and follows the fixed analyzer's parameter-origin tracking rules.
fn analyze(format: &[u8]) -> Analysis {
    // Step 1: start below an empty stack so legacy operand consumption can infer implicit parameters.
    let mut string_mask = 0_u16;
    let mut explicit_count = 0_usize;
    let mut coarse_count = 0_usize;
    let mut level = -1_i32; // ncurses indexes the stack top below its first entry.
    let mut last_parameter = None;
    let mut index = 0_usize;

    while index < format.len() {
        // Step 2: literal bytes consume no operands; only percent operators affect parameter origins.
        if format[index] != b'%' {
            index += 1;
            continue;
        }
        index += 1;
        let parsed = ParsedFormat::parse(format, index);
        index = parsed.operator_index;
        match parsed.conversion {
            b'd' | b'o' | b'x' | b'X' | b'c' => {
                if last_parameter.is_none() {
                    coarse_bump(level, &mut coarse_count);
                }
                level -= 1;
                last_parameter = None;
            }
            b'l' | b's' => {
                if let Some(parameter) = last_parameter {
                    level -= 1;
                    string_mask |= 1_u16 << parameter;
                }
                coarse_bump(level, &mut coarse_count);
            }
            b'p' => {
                index = advance(index, 1, format.len());
                let parameter = byte_at(format, index);
                if parameter.is_ascii_digit() {
                    let parameter = usize::from(parameter - b'0');
                    level += 1;
                    last_parameter = parameter.checked_sub(1);
                    explicit_count = explicit_count.max(parameter);
                }
            }
            b'P' => index = advance(index, 1, format.len()),
            b'g' => {
                level += 1;
                index = advance(index, 1, format.len());
            }
            b'\'' => {
                level += 1;
                index = advance(index, 2, format.len());
                last_parameter = None;
            }
            b'{' => {
                level += 1;
                index = advance(index, 1, format.len());
                while byte_at(format, index).is_ascii_digit() {
                    index = advance(index, 1, format.len());
                }
            }
            b'+' | b'-' | b'*' | b'/' | b'm' | b'A' | b'O' | b'&' | b'|' | b'^' | b'=' | b'<' | b'>' => {
                coarse_bump(level, &mut coarse_count);
                level -= 1;
                last_parameter = None;
            }
            b'!' | b'~' => {
                coarse_bump(level, &mut coarse_count);
                last_parameter = None;
            }
            _ => {}
        }

        if index >= format.len() {
            break;
        }
        index += 1;
    }

    // Step 3: combine explicit references with the bounded coarse count without evaluating the format.
    Analysis {
        actual_count: explicit_count.max(coarse_count.min(PARAM_COUNT)),
        explicit_count,
        string_mask,
    }
}

/// Counts at most two implicit parameters when analysis consumes operands below the modeled stack.
fn coarse_bump(level: i32, count: &mut usize) {
    if level < 0 && *count < 2 {
        *count += 1;
    }
}

/// Evaluates a signature-validated capability into owned bytes and mutates uppercase variables in order.
/// Port of ncurses `tparam_internal()`; lowercase variables reset per call, legacy formats preload
/// the stack, and C-int arithmetic wraps. Malformed/unknown operations follow native tolerant rules;
/// final C-string truncation and committing shared variables are handled by `expand()`.
fn interpret(
    static_variables: &mut [i32; VARIABLE_COUNT],
    format: &[u8],
    params: &[Param<'_>],
    analysis: Analysis,
    output: &mut Vec<u8>,
) {
    let mut arguments = [Value::Number(0); PARAM_COUNT];
    for (slot, param) in arguments
        .iter_mut()
        .zip(params)
    {
        *slot = match param {
            Param::Number(value) => Value::Number(*value),
            Param::String(value) => Value::String(value),
        };
    }

    let mut stack = Stack::new();
    let termcap_compatibility = analysis.explicit_count == 0;
    if termcap_compatibility {
        for index in (0..analysis.actual_count).rev() {
            stack.push(arguments[index]);
        }
    }

    let mut dynamic_variables = [0_i32; VARIABLE_COUNT];
    let mut incremented_two = false;
    let mut index = 0_usize;

    while index < format.len() {
        if format[index] != b'%' {
            output.push(format[index]);
        } else {
            index += 1;
            let parsed = ParsedFormat::parse(format, index);
            index = parsed.operator_index;

            match parsed.conversion {
                b'%' => output.push(b'%'),
                b'd' | b'o' | b'x' | b'X' => {
                    parsed.append(output, Value::Number(stack.pop_number()));
                }
                b'c' => {
                    let value = stack.pop_number();
                    output.push(if value == 0 { 0x80 } else { value as u8 });
                }
                b'l' => {
                    let length = stack
                        .pop_string()
                        .len() as i32;
                    stack.push(Value::Number(length));
                }
                b's' => {
                    parsed.append(output, Value::String(stack.pop_string()));
                }
                b'p' => {
                    index = advance(index, 1, format.len());
                    let parameter = byte_at(format, index) as i32 - b'1' as i32;
                    if (0..PARAM_COUNT as i32).contains(&parameter) {
                        stack.push(arguments[parameter as usize]);
                    }
                }
                b'P' => {
                    index = advance(index, 1, format.len());
                    let variable = byte_at(format, index);
                    if variable.is_ascii_uppercase() {
                        static_variables[(variable - b'A') as usize] = stack.pop_number();
                    } else if variable.is_ascii_lowercase() {
                        dynamic_variables[(variable - b'a') as usize] = stack.pop_number();
                    }
                }
                b'g' => {
                    index = advance(index, 1, format.len());
                    let variable = byte_at(format, index);
                    if variable.is_ascii_uppercase() {
                        stack.push(Value::Number(static_variables[(variable - b'A') as usize]));
                    } else if variable.is_ascii_lowercase() {
                        stack.push(Value::Number(dynamic_variables[(variable - b'a') as usize]));
                    }
                }
                b'\'' => {
                    index = advance(index, 1, format.len());
                    stack.push(Value::Number(byte_at(format, index) as i32));
                    index = advance(index, 1, format.len());
                }
                // Wraps like C: the capability program computes in C `int`. Literals,
                // arithmetic and `%i` wrap on overflow the way fixed ncurses does.
                b'{' => {
                    let mut number = 0_i32;
                    index = advance(index, 1, format.len());
                    while let digit @ b'0'..=b'9' = byte_at(format, index) {
                        number = number
                            .wrapping_mul(10)
                            .wrapping_add((digit - b'0') as i32);
                        index = advance(index, 1, format.len());
                    }
                    stack.push(Value::Number(number));
                }
                b'+' => binary(&mut stack, i32::wrapping_add),
                b'-' => binary(&mut stack, i32::wrapping_sub),
                b'*' => binary(&mut stack, i32::wrapping_mul),
                b'/' => binary(&mut stack, |left, right| if right == 0 { 0 } else { left.wrapping_div(right) }),
                b'm' => binary(&mut stack, |left, right| if right == 0 { 0 } else { left.wrapping_rem(right) }),
                b'A' => binary(&mut stack, |left, right| i32::from(left != 0 && right != 0)),
                b'O' => binary(&mut stack, |left, right| i32::from(left != 0 || right != 0)),
                b'&' => binary(&mut stack, |left, right| left & right),
                b'|' => binary(&mut stack, |left, right| left | right),
                b'^' => binary(&mut stack, |left, right| left ^ right),
                b'=' => binary(&mut stack, |left, right| i32::from(left == right)),
                b'<' => binary(&mut stack, |left, right| i32::from(left < right)),
                b'>' => binary(&mut stack, |left, right| i32::from(left > right)),
                b'!' => {
                    let value = stack.pop_number();
                    stack.push(Value::Number(i32::from(value == 0)));
                }
                b'~' => {
                    let value = stack.pop_number();
                    stack.push(Value::Number(!value));
                }
                b'i' => {
                    if !incremented_two {
                        incremented_two = true;
                        for argument in &mut arguments[..2] {
                            if let Value::Number(value) = argument {
                                // C `int` arithmetic, as for the operators above.
                                *value = value.wrapping_add(1);
                            }
                        }
                        if termcap_compatibility {
                            stack.replace(0, arguments[0]);
                            stack.replace(1, arguments[1]);
                        }
                    }
                }
                b't' => {
                    if stack.pop_number() == 0 {
                        index = scan_conditional(format, advance(index, 1, format.len()), true);
                    }
                }
                b'e' => {
                    index = scan_conditional(format, advance(index, 1, format.len()), false);
                }
                _ => {}
            }
        }

        if index >= format.len() {
            break;
        }
        index += 1;
    }
}

/// Consumes right then left numeric operands and pushes `operation(left, right)` using stack fallback rules.
fn binary<'a>(stack: &mut Stack<'a>, operation: impl FnOnce(i32, i32) -> i32) {
    let right = stack.pop_number();
    let left = stack.pop_number();
    stack.push(Value::Number(operation(left, right)));
}

/// Skips a conditional branch to its matching end, or its top-level else when requested.
/// Nested `%?`/`%;` pairs are balanced; unterminated input returns the end index without emitting bytes.
fn scan_conditional(format: &[u8], mut index: usize, stop_at_else: bool) -> usize {
    let mut level = 0_usize;
    while index < format.len() {
        if format[index] == b'%' {
            index += 1;
            if index >= format.len() {
                break;
            }
            match format[index] {
                b'?' => level += 1,
                b';' if level > 0 => level -= 1,
                b';' => break,
                b'e' if stop_at_else && level == 0 => break,
                _ => {}
            }
        }
        index += 1;
    }
    index
}

/// Parsed tparm printf modifiers and the terminating operator's byte/index for one percent expression.
/// Invalid fields reset modifiers to defaults while preserving where interpretation resumes.
#[derive(Default)]
struct ParsedFormat {
    operator_index: usize,
    conversion: u8,
    alternate: bool,
    space: bool,
    left: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

impl ParsedFormat {
    /// Reads printf-like flags, width and precision starting just after `%`, stopping at the operator.
    /// Port of ncurses `parse_format()`; repeated dots or fields above 10,000 discard all modifiers,
    /// and a colon enables the minus flag. End of input supplies a zero operator without panicking.
    fn parse(input: &[u8], mut index: usize) -> Self {
        let mut parsed = Self::default();
        let mut allow_minus = false;
        let mut error = false;
        let mut value = 0;
        let mut digits = false;
        while index < input.len() {
            match input[index] {
                b'.' => {
                    error |= parsed
                        .precision
                        .is_some();
                    parsed.precision = Some(0);
                    value = 0;
                }
                b'#' => parsed.alternate = true,
                b' ' => parsed.space = true,
                b':' => allow_minus = true,
                b'-' if allow_minus => parsed.left = true,
                byte @ b'0'..=b'9' => {
                    if parsed
                        .precision
                        .is_none()
                        && !digits
                    {
                        parsed.zero = byte == b'0';
                        digits = true;
                    }
                    if !error {
                        value = value * 10 + usize::from(byte - b'0');
                        error = value > 10_000;
                    }
                    if parsed
                        .precision
                        .is_some()
                    {
                        parsed.precision = Some(value);
                    } else {
                        parsed.width = value;
                    }
                }
                _ => break,
            }
            index += 1;
        }
        // ncurses discards all flags and fields on a repeated dot or an oversized field.
        if error {
            parsed = Self::default();
        }
        parsed.operator_index = index;
        parsed.conversion = byte_at(input, index);
        parsed
    }

    /// Appends a formatted typed operand; string precision limits bytes before the first NUL.
    /// Numeric calls require one of the supported decimal/octal/hex conversion operators.
    fn append(&self, output: &mut Vec<u8>, value: Value<'_>) {
        match value {
            Value::Number(number) => self.append_number(output, number),
            Value::String(bytes) => {
                let end = bytes
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(bytes.len());
                let length = self
                    .precision
                    .unwrap_or(end)
                    .min(end);
                self.append_padded(output, b"", &bytes[..length], 0)
            }
        }
    }

    /// Appends a decimal, octal or hexadecimal C-width integer with printf sign/alternate/precision rules.
    /// The parsed conversion must be `d`, `o`, `x` or `X`; zero with precision zero suppresses its digits.
    // Integer conversion uses std's radix formatting, with printf's sign and precision rules.
    fn append_number(&self, output: &mut Vec<u8>, number: i32) {
        let mut storage = [0; 11]; // u32 needs at most eleven octal digits.
        let capacity = storage.len();
        let mut destination = storage.as_mut_slice();
        match self.conversion {
            b'd' => write!(destination, "{}", number.unsigned_abs()),
            b'o' => write!(destination, "{:o}", number as u32),
            b'x' => write!(destination, "{:x}", number as u32),
            b'X' => write!(destination, "{:X}", number as u32),
            _ => unreachable!(),
        }
        .expect("i32 conversion fits eleven bytes");
        let length = capacity - destination.len();
        let digits = if number == 0 && self.precision == Some(0) {
            &[][..]
        } else {
            &storage[..length]
        };
        let prefix: &[u8] = match self.conversion {
            b'd' if number < 0 => b"-",
            b'd' if self.space => b" ",
            b'x' if self.alternate && number != 0 => b"0x",
            b'X' if self.alternate && number != 0 => b"0X",
            _ => b"",
        };
        let mut zeroes = self
            .precision
            .unwrap_or(0)
            .saturating_sub(digits.len());
        // %#o ensures a leading zero, even when %.0o suppresses a zero value.
        if self.conversion == b'o' && self.alternate && !digits.starts_with(b"0") {
            zeroes = zeroes.max(1);
        }
        self.append_padded(output, prefix, digits, zeroes)
    }

    /// Appends prefix, precision zeroes and content with width padding in printf order.
    /// Left alignment uses trailing spaces; precision or string conversion suppresses width zero-padding.
    fn append_padded(&self, output: &mut Vec<u8>, prefix: &[u8], bytes: &[u8], zeroes: usize) {
        let length = prefix.len() + zeroes + bytes.len();
        let padding = self
            .width
            .saturating_sub(length);
        let zero_pad = self.zero
            && !self.left
            && self
                .precision
                .is_none()
            && self.conversion != b's';
        output.reserve(length + padding);
        if !self.left && !zero_pad {
            output.resize(output.len() + padding, b' ');
        }
        output.extend_from_slice(prefix);
        output.resize(output.len() + zeroes + if zero_pad { padding } else { 0 }, b'0');
        output.extend_from_slice(bytes);
        if self.left {
            output.resize(output.len() + padding, b' ');
        }
    }
}

/// Supplies a virtual NUL past the byte slice so incomplete capability operations use native fallback rules.
fn byte_at(input: &[u8], index: usize) -> u8 {
    input
        .get(index)
        .copied()
        .unwrap_or(0)
}

fn advance(index: usize, amount: usize, limit: usize) -> usize {
    (index + amount).min(limit)
}

#[cfg(test)]
mod tests {
    use crate::tparm::{Param, Variables, analyze, expand};

    mod parameter_origins {
        use super::*;

        /// Given a consumed or transformed number, when a string conversion follows, then its origin is forgotten.
        #[test]
        fn transformed_numbers_do_not_require_string_parameters() {
            // Given
            for (format, expected) in [
                (b"%p1%d%s".as_slice(), b"4".as_slice()),
                (b"%p1%'A'%s", b""),
                (b"%p1%{1}%+%s", b""),
                (b"%p1%!%s", b""),
                (b"%p1%~%s", b""),
            ] {
                let variables = Variables::default();
                // When
                let output = expand(&variables, format, &[Param::Number(4)]);
                // Then
                assert_eq!(output.as_deref(), Some(expected), "format {format:?}");
            }
        }

        /// Given explicit strings, implicit numbers and p0, when expanded, then native count and type rules remain.
        #[test]
        fn implicit_and_zero_parameter_origins_keep_native_validation() {
            // Given
            let variables = Variables::default();
            // When / Then
            assert_eq!(expand(&variables, b"%d", &[Param::Number(-1)]).as_deref(), Some(b"-1".as_slice()));
            assert_eq!(expand(&variables, b"%p0%s", &[]).as_deref(), Some(b"".as_slice()));
            assert_eq!(
                expand(&variables, b"%p1%l%d", &[Param::String(b"abc")]).as_deref(),
                Some(b"3".as_slice())
            );
            assert_eq!(
                expand(&variables, b"%p1%s%s", &[Param::String(b"abc"), Param::Number(0)]).as_deref(),
                Some(b"abc".as_slice())
            );
            assert!(expand(&variables, b"%p1%s", &[Param::Number(4)]).is_none(), "numeric string was accepted");
        }
    }

    mod expansion_growth {
        use super::*;

        /// Given repeated bounded fields, when expanded, then growth keeps padding and raw bytes intact.
        #[test]
        fn repeated_fields_preserve_the_format_limit_and_binary_suffix() {
            // Given
            let variables = Variables::default();
            let format = b"%p1%010000d%p1%010000d\xff";
            let mut expected = vec![b'0'; 9_999];
            expected.push(b'1');
            expected.extend_from_within(..);
            expected.push(0xff);
            // When
            let output = expand(&variables, format, &[Param::Number(1)]).unwrap();
            // Then
            assert_eq!(output, expected, "growth changed the bounded formatted fields");
            assert!(expand(&variables, format, &[]).is_none(), "missing parameters were accepted");
            assert!(
                expand(&variables, format, &[Param::String(b"1")]).is_none(),
                "wrong parameter type was accepted"
            );
        }
    }

    mod printf_bytes {
        use crate::tparm::tests::{Param, Variables, expand};

        const NUMBERS: [i32; 6] = [0, 1, -1, 42, i32::MIN, i32::MAX];
        const STRINGS: [&[u8]; 4] = [b"", b"a", b"abc", b"\x80\xffa"];

        fn cases() -> Vec<Vec<u8>> {
            let variables = Variables::default();
            let mut results = Vec::new();
            for flags in 0..16 {
                let flags: String = [('#', 1), (' ', 2), ('-', 4), ('0', 8)]
                    .into_iter()
                    .filter_map(|(flag, mask)| (flags & mask != 0).then_some(flag))
                    .collect();
                for width in ["", "8"] {
                    for precision in ["", ".0", ".5"] {
                        for conversion in ['d', 'o', 'x', 'X', 'c', 's'] {
                            let format = format!("%p1%:{flags}{width}{precision}{conversion}");
                            if conversion == 's' {
                                for value in STRINGS {
                                    results.push(
                                        expand(&variables, format.as_bytes(), &[Param::String(value)]).unwrap(),
                                    );
                                }
                            } else {
                                for value in NUMBERS {
                                    results.push(
                                        expand(&variables, format.as_bytes(), &[Param::Number(value)]).unwrap(),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            results
        }

        #[test]
        fn matches_recorded_snprintf_matrix() {
            use std::str;
            let indices: String = INDICES
                .split_whitespace()
                .collect();
            let actual = cases();
            assert_eq!(actual.len(), 3_264);
            assert_eq!(indices.len(), actual.len() * 3);
            for (case, (actual, index)) in actual
                .iter()
                .zip(
                    indices
                        .as_bytes()
                        .as_chunks::<3>()
                        .0,
                )
                .enumerate()
            {
                let index = usize::from_str_radix(str::from_utf8(index).unwrap(), 16).unwrap();
                assert_eq!(*actual, super::decode_hex(OUTPUTS[index]), "matrix case {case}");
            }
        }

        #[test]
        fn preserves_limits_and_byte_boundaries() {
            let variables = Variables::default();
            for format in [b"%p1%10001d".as_slice(), b"%p1%.10001d", b"%p1%8.1.2d"] {
                assert_eq!(expand(&variables, format, &[Param::Number(-42)]).unwrap(), b"-42");
            }
            let mut expected = vec![b'0'; 9_999];
            expected.push(b'1');
            assert_eq!(expand(&variables, b"%p1%010000d", &[Param::Number(1)]).unwrap(), expected);
            assert_eq!(expand(&variables, b"%p1%.10000d", &[Param::Number(1)]).unwrap(), expected);
            assert_eq!(expand(&variables, b"%p1%:1.1d", &[Param::Number(1)]).unwrap(), b"1");
            assert_eq!(expand(&variables, b"%p1%:8.2s", &[Param::String(b"a\0bc")]).unwrap(), b"       a");
            assert_eq!(expand(&variables, b"%p1%:.2s", &[Param::String(b"\x80\xffa")]).unwrap(), b"\x80\xff");
            assert_eq!(expand(&variables, b"%p1%:08.5c", &[Param::Number(256)]).unwrap(), b"");
        }

        // Recorded through expand on the snprintf implementation. Each row follows
        // cases(): 34 outputs, with three hex digits indexing raw-byte hex strings.
        const OUTPUTS: &[&str] = &[
            "30",
            "31",
            "2d31",
            "3432",
            "2d32313437343833363438",
            "32313437343833363437",
            "3337373737373737373737",
            "3532",
            "3230303030303030303030",
            "3137373737373737373737",
            "6666666666666666",
            "3261",
            "3830303030303030",
            "3766666666666666",
            "4646464646464646",
            "3241",
            "3746464646464646",
            "80",
            "01",
            "ff",
            "2a",
            "",
            "61",
            "616263",
            "80ff61",
            "3030303030",
            "3030303031",
            "2d3030303031",
            "3030303432",
            "3030303532",
            "3030303261",
            "3030303241",
            "2020202020202030",
            "2020202020202031",
            "2020202020202d31",
            "2020202020203432",
            "2020202020203532",
            "2020202020203261",
            "2020202020203241",
            "2020202020202020",
            "2020202020202061",
            "2020202020616263",
            "202020202080ff61",
            "2020203030303030",
            "2020203030303031",
            "20202d3030303031",
            "2020203030303432",
            "2020203030303532",
            "2020203030303261",
            "2020203030303241",
            "3031",
            "303337373737373737373737",
            "303532",
            "303230303030303030303030",
            "303137373737373737373737",
            "307831",
            "30786666666666666666",
            "30783261",
            "30783830303030303030",
            "30783766666666666666",
            "305831",
            "30584646464646464646",
            "30583241",
            "30583830303030303030",
            "30583746464646464646",
            "30783030303031",
            "30783030303261",
            "30583030303031",
            "30583030303241",
            "2020202020203031",
            "2020202020303532",
            "2020202020307831",
            "2020202030783261",
            "2020202020305831",
            "2020202030583241",
            "2030783030303031",
            "2030783030303261",
            "2030583030303031",
            "2030583030303241",
            "2030",
            "2031",
            "203432",
            "2032313437343833363437",
            "20",
            "203030303030",
            "203030303031",
            "203030303432",
            "3020202020202020",
            "3120202020202020",
            "2d31202020202020",
            "3432202020202020",
            "3532202020202020",
            "3261202020202020",
            "3241202020202020",
            "6120202020202020",
            "6162632020202020",
            "80ff612020202020",
            "3030303030202020",
            "3030303031202020",
            "2d30303030312020",
            "3030303432202020",
            "3030303532202020",
            "3030303261202020",
            "3030303241202020",
            "3031202020202020",
            "3035322020202020",
            "3078312020202020",
            "3078326120202020",
            "3058312020202020",
            "3058324120202020",
            "3078303030303120",
            "3078303030326120",
            "3058303030303120",
            "3058303030324120",
            "2030202020202020",
            "2031202020202020",
            "2034322020202020",
            "2030303030302020",
            "2030303030312020",
            "2030303034322020",
            "3030303030303030",
            "3030303030303031",
            "2d30303030303031",
            "3030303030303432",
            "3030303030303532",
            "3030303030303261",
            "3030303030303241",
            "3078303030303031",
            "3078303030303261",
            "3058303030303031",
            "3058303030303241",
            "2030303030303030",
            "2030303030303031",
            "2030303030303432",
        ];
        const INDICES: &str = "
00000100200300400500000100600700800900000100a00b00c00d00000100e00f00c010011012013014015013015016017018
01500100200300400501500100600700800901500100a00b00c00d01500100e00f00c010011012013014015013015015015015
01901a01b01c00400501901a00601d00800901901a00a01e00c00d01901a00e01f00c010011012013014015013015016017018
02002102202300400502002100602400800902002100a02500c00d02002100e02600c01001101201301401501302702802902a
02702102202300400502702100602400800902702100a02500c00d02702100e02600c010011012013014015013027027027027
02b02c02d02e00400502b02c00602f00800902b02c00a03000c00d02b02c00e03100c01001101201301401501302702802902a
00000100200300400500003203303403503600003703803903a03b00003c03d03e03f040011012013014015013015016017018
01500100200300400500003203303403503601503703803903a03b01503c03d03e03f040011012013014015013015015015015
01901a01b01c00400501901a03301d03503601904103804203a03b01904303d04403f040011012013014015013015016017018
02002102202300400502004503304603503602004703804803a03b02004903d04a03f04001101201301401501302702802902a
02702102202300400502004503304603503602704703804803a03b02704903d04a03f040011012013014015013027027027027
02b02c02d02e00400502b02c03302f03503602b04b03804c03a03b02b04d03d04e03f04001101201301401501302702802902a
04f05000205100405200000100600700800900000100a00b00c00d00000100e00f00c010011012013014015013015016017018
05305000205100405201500100600700800901500100a00b00c00d01500100e00f00c010011012013014015013015015015015
05405501b05600405201901a00601d00800901901a00a01e00c00d01901a00e01f00c010011012013014015013015016017018
02002102202300405202002100602400800902002100a02500c00d02002100e02600c01001101201301401501302702802902a
02702102202300405202702100602400800902702100a02500c00d02702100e02600c010011012013014015013027027027027
02b02c02d02e00405202b02c00602f00800902b02c00a03000c00d02b02c00e03100c01001101201301401501302702802902a
04f05000205100405200003203303403503600003703803903a03b00003c03d03e03f040011012013014015013015016017018
05305000205100405200003203303403503601503703803903a03b01503c03d03e03f040011012013014015013015015015015
05405501b05600405201901a03301d03503601904103804203a03b01904303d04403f040011012013014015013015016017018
02002102202300405202004503304603503602004703804803a03b02004903d04a03f04001101201301401501302702802902a
02702102202300405202004503304603503602704703804803a03b02704903d04a03f040011012013014015013027027027027
02b02c02d02e00405202b02c03302f03503602b04b03804c03a03b02b04d03d04e03f04001101201301401501302702802902a
00000100200300400500000100600700800900000100a00b00c00d00000100e00f00c010011012013014015013015016017018
01500100200300400501500100600700800901500100a00b00c00d01500100e00f00c010011012013014015013015015015015
01901a01b01c00400501901a00601d00800901901a00a01e00c00d01901a00e01f00c010011012013014015013015016017018
05705805905a00400505705800605b00800905705800a05c00c00d05705800e05d00c01001101201301401501302705e05f060
02705805905a00400502705800605b00800902705800a05c00c00d02705800e05d00c010011012013014015013027027027027
06106206306400400506106200606500800906106200a06600c00d06106200e06700c01001101201301401501302705e05f060
00000100200300400500003203303403503600003703803903a03b00003c03d03e03f040011012013014015013015016017018
01500100200300400500003203303403503601503703803903a03b01503c03d03e03f040011012013014015013015015015015
01901a01b01c00400501901a03301d03503601904103804203a03b01904303d04403f040011012013014015013015016017018
05705805905a00400505706803306903503605706a03806b03a03b05706c03d06d03f04001101201301401501302705e05f060
02705805905a00400505706803306903503602706a03806b03a03b02706c03d06d03f040011012013014015013027027027027
06106206306400400506106203306503503606106e03806f03a03b06107003d07103f04001101201301401501302705e05f060
04f05000205100405200000100600700800900000100a00b00c00d00000100e00f00c010011012013014015013015016017018
05305000205100405201500100600700800901500100a00b00c00d01500100e00f00c010011012013014015013015015015015
05405501b05600405201901a00601d00800901901a00a01e00c00d01901a00e01f00c010011012013014015013015016017018
07207305907400405205705800605b00800905705800a05c00c00d05705800e05d00c01001101201301401501302705e05f060
02707305907400405202705800605b00800902705800a05c00c00d02705800e05d00c010011012013014015013027027027027
07507606307700405206106200606500800906106200a06600c00d06106200e06700c01001101201301401501302705e05f060
04f05000205100405200003203303403503600003703803903a03b00003c03d03e03f040011012013014015013015016017018
05305000205100405200003203303403503601503703803903a03b01503c03d03e03f040011012013014015013015015015015
05405501b05600405201901a03301d03503601904103804203a03b01904303d04403f040011012013014015013015016017018
07207305907400405205706803306903503605706a03806b03a03b05706c03d06d03f04001101201301401501302705e05f060
02707305907400405205706803306903503602706a03806b03a03b02706c03d06d03f040011012013014015013027027027027
07507606307700405206106203306503503606106e03806f03a03b06107003d07103f04001101201301401501302705e05f060
00000100200300400500000100600700800900000100a00b00c00d00000100e00f00c010011012013014015013015016017018
01500100200300400501500100600700800901500100a00b00c00d01500100e00f00c010011012013014015013015015015015
01901a01b01c00400501901a00601d00800901901a00a01e00c00d01901a00e01f00c010011012013014015013015016017018
07807907a07b00400507807900607c00800907807900a07d00c00d07807900e07e00c01001101201301401501302702802902a
02702102202300400502702100602400800902702100a02500c00d02702100e02600c010011012013014015013027027027027
02b02c02d02e00400502b02c00602f00800902b02c00a03000c00d02b02c00e03100c01001101201301401501302702802902a
00000100200300400500003203303403503600003703803903a03b00003c03d03e03f040011012013014015013015016017018
01500100200300400500003203303403503601503703803903a03b01503c03d03e03f040011012013014015013015015015015
01901a01b01c00400501901a03301d03503601904103804203a03b01904303d04403f040011012013014015013015016017018
07807907a07b00400507807903307c03503607807f03808003a03b07808103d08203f04001101201301401501302702802902a
02702102202300400502004503304603503602704703804803a03b02704903d04a03f040011012013014015013027027027027
02b02c02d02e00400502b02c03302f03503602b04b03804c03a03b02b04d03d04e03f04001101201301401501302702802902a
04f05000205100405200000100600700800900000100a00b00c00d00000100e00f00c010011012013014015013015016017018
05305000205100405201500100600700800901500100a00b00c00d01500100e00f00c010011012013014015013015015015015
05405501b05600405201901a00601d00800901901a00a01e00c00d01901a00e01f00c010011012013014015013015016017018
08308407a08500405207807900607c00800907807900a07d00c00d07807900e07e00c01001101201301401501302702802902a
02702102202300405202702100602400800902702100a02500c00d02702100e02600c010011012013014015013027027027027
02b02c02d02e00405202b02c00602f00800902b02c00a03000c00d02b02c00e03100c01001101201301401501302702802902a
04f05000205100405200003203303403503600003703803903a03b00003c03d03e03f040011012013014015013015016017018
05305000205100405200003203303403503601503703803903a03b01503c03d03e03f040011012013014015013015015015015
05405501b05600405201901a03301d03503601904103804203a03b01904303d04403f040011012013014015013015016017018
08308407a08500405207807903307c03503607807f03808003a03b07808103d08203f04001101201301401501302702802902a
02702102202300405202004503304603503602704703804803a03b02704903d04a03f040011012013014015013027027027027
02b02c02d02e00405202b02c03302f03503602b04b03804c03a03b02b04d03d04e03f04001101201301401501302702802902a
00000100200300400500000100600700800900000100a00b00c00d00000100e00f00c010011012013014015013015016017018
01500100200300400501500100600700800901500100a00b00c00d01500100e00f00c010011012013014015013015015015015
01901a01b01c00400501901a00601d00800901901a00a01e00c00d01901a00e01f00c010011012013014015013015016017018
05705805905a00400505705800605b00800905705800a05c00c00d05705800e05d00c01001101201301401501302705e05f060
02705805905a00400502705800605b00800902705800a05c00c00d02705800e05d00c010011012013014015013027027027027
06106206306400400506106200606500800906106200a06600c00d06106200e06700c01001101201301401501302705e05f060
00000100200300400500003203303403503600003703803903a03b00003c03d03e03f040011012013014015013015016017018
01500100200300400500003203303403503601503703803903a03b01503c03d03e03f040011012013014015013015015015015
01901a01b01c00400501901a03301d03503601904103804203a03b01904303d04403f040011012013014015013015016017018
05705805905a00400505706803306903503605706a03806b03a03b05706c03d06d03f04001101201301401501302705e05f060
02705805905a00400505706803306903503602706a03806b03a03b02706c03d06d03f040011012013014015013027027027027
06106206306400400506106203306503503606106e03806f03a03b06107003d07103f04001101201301401501302705e05f060
04f05000205100405200000100600700800900000100a00b00c00d00000100e00f00c010011012013014015013015016017018
05305000205100405201500100600700800901500100a00b00c00d01500100e00f00c010011012013014015013015015015015
05405501b05600405201901a00601d00800901901a00a01e00c00d01901a00e01f00c010011012013014015013015016017018
07207305907400405205705800605b00800905705800a05c00c00d05705800e05d00c01001101201301401501302705e05f060
02707305907400405202705800605b00800902705800a05c00c00d02705800e05d00c010011012013014015013027027027027
07507606307700405206106200606500800906106200a06600c00d06106200e06700c01001101201301401501302705e05f060
04f05000205100405200003203303403503600003703803903a03b00003c03d03e03f040011012013014015013015016017018
05305000205100405200003203303403503601503703803903a03b01503c03d03e03f040011012013014015013015015015015
05405501b05600405201901a03301d03503601904103804203a03b01904303d04403f040011012013014015013015016017018
07207305907400405205706803306903503605706a03806b03a03b05706c03d06d03f04001101201301401501302705e05f060
02707305907400405205706803306903503602706a03806b03a03b02706c03d06d03f040011012013014015013027027027027
07507606307700405206106203306503503606106e03806f03a03b06107003d07103f04001101201301401501302705e05f060
";
    }

    const FIXTURES: &str = include_str!("../../../tests/fixtures/terminfo-expansion.tsv");
    const EXPECTED: &str = include_str!("../../../tests/fixtures/terminfo-expansion.expected");

    enum OwnedParam {
        Number(i32),
        String(Vec<u8>),
    }

    #[test]
    fn matches_all_fixed_ncurses_fixtures() {
        let variables = Variables::default();
        let cases = FIXTURES
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'));
        let expected = EXPECTED.lines();
        let mut count = 0;

        for (case, expected) in cases.zip(expected) {
            count += 1;
            let fields: Vec<_> = case
                .split('\t')
                .collect();
            let (expected_name, expected_hex) = expected
                .split_once('\t')
                .unwrap();
            assert_eq!(fields[0], expected_name);

            let format = decode_hex(fields[2]);
            let owned = parse_params(fields[1], &fields[3..]);
            let params = borrow_params(&owned);
            let actual = expand(&variables, &format, &params);
            let expected = (expected_hex != "NULL").then(|| decode_hex(expected_hex));
            assert_eq!(actual, expected, "fixture {}", fields[0]);
        }

        assert_eq!(count, 46);
        assert_eq!(
            count,
            EXPECTED
                .lines()
                .count()
        );
        assert_eq!(
            count,
            FIXTURES
                .lines()
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .count()
        );
    }

    #[test]
    fn applies_native_width_precision_and_flags() {
        assert_expansion(b"%p1%:08d", &[Param::Number(42)], b"00000042");
        assert_expansion(b"%p1%.5d", &[Param::Number(42)], b"00042");
        assert_expansion(b"%p1%:-8.3d", &[Param::Number(42)], b"042     ");
        assert_expansion(b"%p1%#x", &[Param::Number(42)], b"0x2a");
        assert_expansion(b"%p1%:6.3s", &[Param::String(b"abcdef")], b"   abc");

        // parse_format discards a field larger than the fixed native limit.
        assert_expansion(b"%p1%10001d", &[Param::Number(7)], b"7");
    }

    #[test]
    fn handles_nested_and_unterminated_conditionals() {
        let nested = b"%?%p1%tA%?%p2%tB%eC%;%eD%;";
        assert_expansion(nested, &[Param::Number(1), Param::Number(1)], b"AB");
        assert_expansion(nested, &[Param::Number(1), Param::Number(0)], b"AC");
        assert_expansion(nested, &[Param::Number(0), Param::Number(1)], b"D");
        assert_expansion(b"%?%p1%topen", &[Param::Number(1)], b"open");
        assert_expansion(b"%?%p1%topen", &[Param::Number(0)], b"");
    }

    #[test]
    fn emits_native_byte_characters() {
        assert_expansion(b"%p1%Pa%{0}%c%'A'%c%{255}%c", &[Param::Number(0)], &[0x80, b'A', 0xff]);
        assert_expansion(b"%p1%c", &[Param::Number(0x141)], b"A");
        // The C string ncurses returns ends at a character that narrows to NUL.
        assert_expansion(b"a%p1%cb", &[Param::Number(0x100)], b"a");
    }

    #[test]
    fn uses_i32_wrapping_and_zero_divisors() {
        assert_expansion(b"%p1%{1}%+%d", &[Param::Number(i32::MAX)], b"-2147483648");
        assert_expansion(b"%p1%p2%/%d", &[Param::Number(i32::MIN), Param::Number(-1)], b"-2147483648");
        assert_expansion(b"%p1%p2%/%d,%p1%p2%m%d", &[Param::Number(17), Param::Number(0)], b"0,0");
    }

    /// Given shared uppercase storage, when expanding again, then uppercase values persist and lowercase values reset.
    #[test]
    fn keeps_uppercase_state_and_resets_lowercase_state() {
        // Given
        let variables = Variables::default();
        // When / Then
        assert_eq!(expand(&variables, b"%p1%PZ", &[Param::Number(73)]).as_deref(), Some(b"".as_slice()));
        assert_eq!(expand(&variables, b"%p1%Pa", &[Param::Number(12)]).as_deref(), Some(b"".as_slice()));
        assert_eq!(
            expand(&variables, b"%p1%Px%gZ%d,%ga%d", &[Param::Number(0)]).as_deref(),
            Some(b"73,0".as_slice())
        );
    }

    #[test]
    fn enforces_exact_analysis_count_and_type_mask() {
        let variables = Variables::default();
        assert!(expand(&variables, b"%p2%d", &[Param::Number(7)]).is_none());
        assert!(expand(&variables, b"%p1%d", &[Param::Number(7), Param::Number(8)]).is_none());
        assert!(expand(&variables, b"%d,%d", &[Param::Number(7)]).is_none());
        assert!(expand(&variables, b"%p1%s", &[Param::Number(7)]).is_none());
        assert!(expand(&variables, b"%p1%d", &[Param::String(b"7")]).is_none());
        assert_expansion(b"%d,%d", &[Param::Number(3), Param::Number(7)], b"3,7");
    }

    #[test]
    fn bounds_the_native_twenty_entry_stack() {
        let mut format = Vec::new();
        for number in 1..=21 {
            format.extend_from_slice(format!("%{{{number}}}").as_bytes());
        }
        format.extend_from_slice(b"%d");
        assert_expansion(&format, &[], b"20");

        assert_expansion(b"%p1%d%d", &[Param::Number(4)], b"40");
    }

    #[test]
    fn has_no_small_output_ceiling() {
        let input = vec![b'x'; 1_048_577];
        let actual = copy_expansion(b"%p1%s", &[Param::String(&input)]).unwrap();
        assert_eq!(actual.len(), input.len());
        assert_eq!(actual, input);
    }

    #[test]
    fn malformed_operator_bytes_do_not_panic() {
        use std::array;
        for operator in 1_u8..=u8::MAX {
            let format = [b'%', operator];
            let analysis = analyze(&format);
            let strings = array::from_fn::<_, 9, _>(|_| Vec::<u8>::new());
            let params: Vec<_> = (0..analysis.actual_count)
                .map(|index| {
                    if analysis.string_mask & (1 << index) == 0 {
                        Param::Number(0)
                    } else {
                        Param::String(&strings[index])
                    }
                })
                .collect();
            let _ = copy_expansion(&format, &params);
        }

        assert_expansion(b"%p1%Paabc%", &[Param::Number(0)], b"abc");
        assert_expansion(b"%p1%Pa%qXYZ", &[Param::Number(0)], b"XYZ");
    }

    fn assert_expansion(format: &[u8], params: &[Param<'_>], expected: &[u8]) {
        assert_eq!(copy_expansion(format, params).as_deref(), Some(expected));
    }

    fn copy_expansion(format: &[u8], params: &[Param<'_>]) -> Option<Vec<u8>> {
        expand(&Variables::default(), format, params)
    }

    fn parse_params(signature: &str, fields: &[&str]) -> Vec<OwnedParam> {
        assert_eq!(signature.len(), fields.len());
        signature
            .bytes()
            .zip(fields)
            .map(|(kind, field)| match kind {
                b'i' => OwnedParam::Number(
                    field
                        .parse()
                        .unwrap(),
                ),
                b's' => OwnedParam::String(decode_hex(field)),
                _ => panic!("unsupported fixture signature"),
            })
            .collect()
    }

    fn borrow_params(owned: &[OwnedParam]) -> Vec<Param<'_>> {
        owned
            .iter()
            .map(|param| match param {
                OwnedParam::Number(value) => Param::Number(*value),
                OwnedParam::String(value) => Param::String(value),
            })
            .collect()
    }

    fn decode_hex(hex: &str) -> Vec<u8> {
        assert_eq!(hex.len() % 2, 0);
        let pairs = hex
            .as_bytes()
            .as_chunks::<2>()
            .0;
        pairs
            .iter()
            .map(|pair| (hex_digit(pair[0]) << 4) | hex_digit(pair[1]))
            .collect()
    }

    fn hex_digit(byte: u8) -> u8 {
        match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => panic!("invalid hex fixture"),
        }
    }
}
