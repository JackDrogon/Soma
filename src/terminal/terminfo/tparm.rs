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

use std::cell::RefCell;
use std::ffi::c_char;
use std::ptr;

use crate::platform::libc_bindings::snprintf;

const PARAM_COUNT: usize = 9;
const STACK_SIZE: usize = 20;
const VARIABLE_COUNT: usize = 26;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Param<'a> {
    Number(i32),
    String(&'a [u8]),
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Number(i32),
    String(&'a [u8]),
}

thread_local! {
    /// The uppercase variables `%P`/`%g` share across expansions, as ncurses
    /// keeps them for the life of the process.
    static STATIC_VARIABLES: RefCell<[i32; VARIABLE_COUNT]> =
        const { RefCell::new([0; VARIABLE_COUNT]) };
}

#[derive(Clone, Copy)]
struct Analysis {
    actual_count: usize,
    explicit_count: usize,
    string_mask: u16,
}

struct Stack<'a> {
    values: [Value<'a>; STACK_SIZE],
    used: usize,
}

impl<'a> Stack<'a> {
    fn new() -> Self {
        Self {
            values: [Value::Number(0); STACK_SIZE],
            used: 0,
        }
    }

    fn push(&mut self, value: Value<'a>) {
        if self.used < STACK_SIZE {
            self.values[self.used] = value;
            self.used += 1;
        }
    }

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
pub(crate) fn expand(format: &[u8], params: &[Param<'_>]) -> Option<Vec<u8>> {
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

    let mut output = STATIC_VARIABLES.with(|cell| {
        let mut static_variables = cell
            .try_borrow_mut()
            .ok()?;
        interpret(&mut static_variables, format, params, analysis)
    })?;
    if let Some(end) = output
        .iter()
        .position(|byte| *byte == 0)
    {
        output.truncate(end);
    }
    Some(output)
}

fn analyze(format: &[u8]) -> Analysis {
    let mut string_mask = 0_u16;
    let mut explicit_count = 0_usize;
    let mut coarse_count = 0_usize;
    let mut level = -1_i32;
    let mut last_pop = -1_i32;
    let mut index = 0_usize;

    while index < format.len() {
        if format[index] == b'%' {
            index += 1;
            index = parse_format(format, index, None).operator_index;
            let operator = byte_at(format, index);
            match operator {
                b'd' | b'o' | b'x' | b'X' | b'c' => {
                    if last_pop <= 0 {
                        coarse_bump(level, &mut coarse_count);
                    }
                    level -= 1;
                    last_pop = -1;
                }
                b'l' | b's' => {
                    if last_pop > 0 {
                        level -= 1;
                        string_mask |= 1 << (last_pop as usize - 1);
                    }
                    coarse_bump(level, &mut coarse_count);
                }
                b'p' => {
                    index = advance(index, 1, format.len());
                    let parameter = byte_at(format, index) as i32 - b'0' as i32;
                    if (0..=PARAM_COUNT as i32).contains(&parameter) {
                        level += 1;
                        last_pop = parameter;
                        explicit_count = explicit_count.max(parameter as usize);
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
                    last_pop = -1;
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
                    last_pop = -1;
                }
                b'!' | b'~' => {
                    coarse_bump(level, &mut coarse_count);
                    last_pop = -1;
                }
                _ => {}
            }
        }

        if index >= format.len() {
            break;
        }
        index += 1;
    }

    Analysis {
        actual_count: explicit_count.max(coarse_count.min(PARAM_COUNT)),
        explicit_count,
        string_mask,
    }
}

fn coarse_bump(level: i32, count: &mut usize) {
    if level < 0 && *count < 2 {
        *count += 1;
    }
}

fn interpret(
    static_variables: &mut [i32; VARIABLE_COUNT],
    format: &[u8],
    params: &[Param<'_>],
    analysis: Analysis,
) -> Option<Vec<u8>> {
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

    let mut output = Vec::new();
    output
        .try_reserve(
            format
                .len()
                .checked_add(1)?,
        )
        .ok()?;

    let mut stack = Stack::new();
    let termcap_compatibility = analysis.explicit_count == 0;
    if termcap_compatibility {
        for index in (0..analysis.actual_count).rev() {
            stack.push(arguments[index]);
        }
    }

    let mut dynamic_variables = [0_i32; VARIABLE_COUNT];
    let mut incremented_two = false;
    let mut printf_format = Vec::new();
    let mut index = 0_usize;

    while index < format.len() {
        if format[index] != b'%' {
            reserve_push(&mut output, format[index])?;
        } else {
            index += 1;
            let parsed = parse_format(format, index, Some(&mut printf_format));
            if !parsed.complete {
                return None;
            }
            index = parsed.operator_index;
            let operator = byte_at(format, index);

            match operator {
                b'%' => reserve_push(&mut output, b'%')?,
                b'd' | b'o' | b'x' | b'X' => {
                    append_formatted_number(&mut output, &printf_format, stack.pop_number())?;
                }
                b'c' => {
                    let value = stack.pop_number();
                    reserve_push(&mut output, if value == 0 { 0x80 } else { value as u8 })?;
                }
                b'l' => {
                    let length = stack
                        .pop_string()
                        .len() as i32;
                    stack.push(Value::Number(length));
                }
                b's' => {
                    append_formatted_string(&mut output, &printf_format, stack.pop_string())?;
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
                // The capability program computes in C `int`: literals, arithmetic
                // and `%i` wrap on overflow the way the fixed ncurses build does.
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

    Some(output)
}

fn binary<'a>(stack: &mut Stack<'a>, operation: impl FnOnce(i32, i32) -> i32) {
    let right = stack.pop_number();
    let left = stack.pop_number();
    stack.push(Value::Number(operation(left, right)));
}

fn scan_conditional(format: &[u8], mut index: usize, stop_at_else: bool) -> usize {
    let mut level = 0_usize;
    while index < format.len() {
        if format[index] == b'%' {
            index += 1;
            if index >= format.len() {
                break;
            }
            match format[index] {
                b'?' => level = level.saturating_add(1),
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

#[derive(Clone, Copy)]
struct ParsedFormat {
    operator_index: usize,
    complete: bool,
}

fn parse_format(input: &[u8], mut index: usize, mut output: Option<&mut Vec<u8>>) -> ParsedFormat {
    if let Some(buffer) = output.as_deref_mut() {
        buffer.clear();
        if reserve_push(buffer, b'%').is_none() {
            return ParsedFormat {
                operator_index: input.len(),
                complete: false,
            };
        }
    }

    let mut done = false;
    let mut allow_minus = false;
    let mut dot = false;
    let mut error = false;
    let mut value = 0_usize;

    while index < input.len() && !done {
        match input[index] {
            byte @ (b'c' | b'd' | b'o' | b'x' | b'X' | b's') => {
                if optional_push(&mut output, byte).is_none() {
                    return ParsedFormat {
                        operator_index: input.len(),
                        complete: false,
                    };
                }
                done = true;
            }
            b'.' => {
                if optional_push(&mut output, b'.').is_none() {
                    return ParsedFormat {
                        operator_index: input.len(),
                        complete: false,
                    };
                }
                index += 1;
                if dot {
                    error = true;
                } else {
                    dot = true;
                }
                value = 0;
            }
            byte @ (b'#' | b' ') => {
                if optional_push(&mut output, byte).is_none() {
                    return ParsedFormat {
                        operator_index: input.len(),
                        complete: false,
                    };
                }
                index += 1;
            }
            b':' => {
                index += 1;
                allow_minus = true;
            }
            b'-' if allow_minus => {
                if optional_push(&mut output, b'-').is_none() {
                    return ParsedFormat {
                        operator_index: input.len(),
                        complete: false,
                    };
                }
                index += 1;
            }
            byte @ b'0'..=b'9' => {
                value = value
                    .saturating_mul(10)
                    .saturating_add((byte - b'0') as usize);
                if value > 10_000 {
                    error = true;
                }
                if optional_push(&mut output, byte).is_none() {
                    return ParsedFormat {
                        operator_index: input.len(),
                        complete: false,
                    };
                }
                index += 1;
            }
            _ => done = true,
        }
    }

    if let Some(buffer) = output.as_deref_mut() {
        if error {
            buffer.clear();
            if reserve_push(buffer, b'%').is_none()
                || (index < input.len() && reserve_push(buffer, input[index]).is_none())
            {
                return ParsedFormat {
                    operator_index: input.len(),
                    complete: false,
                };
            }
        }
        if reserve_push(buffer, 0).is_none() {
            return ParsedFormat {
                operator_index: input.len(),
                complete: false,
            };
        }
    }

    ParsedFormat {
        operator_index: index,
        complete: true,
    }
}

fn optional_push(output: &mut Option<&mut Vec<u8>>, byte: u8) -> Option<()> {
    if let Some(buffer) = output.as_deref_mut() {
        reserve_push(buffer, byte)?;
    }
    Some(())
}

fn reserve_push(buffer: &mut Vec<u8>, byte: u8) -> Option<()> {
    buffer
        .try_reserve(1)
        .ok()?;
    buffer.push(byte);
    Some(())
}

fn append_formatted_number(output: &mut Vec<u8>, format: &[u8], value: i32) -> Option<()> {
    let unsigned = matches!(format[format.len() - 2], b'o' | b'x' | b'X');
    // parse_format supplies exactly one validated conversion and a trailing NUL.
    // Match the promoted C argument type even for negative values printed as unsigned.
    let write = |destination, capacity| unsafe {
        if unsigned {
            snprintf(
                destination,
                capacity,
                format
                    .as_ptr()
                    .cast(),
                value as u32,
            )
        } else {
            snprintf(
                destination,
                capacity,
                format
                    .as_ptr()
                    .cast(),
                value,
            )
        }
    };
    let needed = write(ptr::null_mut(), 0);
    append_formatted(output, needed, write)
}

fn append_formatted_string(output: &mut Vec<u8>, format: &[u8], value: &[u8]) -> Option<()> {
    let capacity = value
        .len()
        .checked_add(1)?;
    let mut c_string = Vec::new();
    c_string
        .try_reserve_exact(capacity)
        .ok()?;
    c_string.extend_from_slice(value);
    c_string.push(0);

    // The validated format ends in %s; the owned argument is NUL-terminated and
    // remains live through both the sizing and writing calls.
    let needed = unsafe {
        snprintf(
            ptr::null_mut(),
            0,
            format
                .as_ptr()
                .cast(),
            c_string
                .as_ptr()
                .cast::<c_char>(),
        )
    };
    append_formatted(output, needed, |destination, capacity| unsafe {
        snprintf(
            destination,
            capacity,
            format
                .as_ptr()
                .cast(),
            c_string
                .as_ptr()
                .cast::<c_char>(),
        )
    })
}

fn append_formatted(
    output: &mut Vec<u8>,
    needed: i32,
    write: impl FnOnce(*mut c_char, usize) -> i32,
) -> Option<()> {
    let needed = usize::try_from(needed).ok()?;
    let capacity = needed.checked_add(1)?;
    output
        .try_reserve(capacity)
        .ok()?;

    let old_length = output.len();
    let available = output
        .capacity()
        .checked_sub(old_length)?;
    // reserve includes the formatter's trailing NUL. The writer initializes at
    // least `needed` bytes before set_len exposes them as part of the Vec.
    let written = write(
        unsafe {
            output
                .as_mut_ptr()
                .add(old_length)
                .cast()
        },
        available,
    );
    if usize::try_from(written).ok()? != needed {
        return None;
    }
    unsafe { output.set_len(old_length.checked_add(needed)?) };
    Some(())
}

fn byte_at(input: &[u8], index: usize) -> u8 {
    input
        .get(index)
        .copied()
        .unwrap_or(0)
}

fn advance(index: usize, amount: usize, limit: usize) -> usize {
    index
        .saturating_add(amount)
        .min(limit)
}

#[cfg(test)]
mod tests {
    use super::{Param, analyze, expand};

    const FIXTURES: &str = include_str!("../../../tests/fixtures/terminfo-expansion.tsv");
    const EXPECTED: &str = include_str!("../../../tests/fixtures/terminfo-expansion.expected");

    enum OwnedParam {
        Number(i32),
        String(Vec<u8>),
    }

    #[test]
    fn matches_all_fixed_ncurses_fixtures() {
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
            let actual = copy_expansion(&format, &params);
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

    #[test]
    fn keeps_uppercase_state_and_resets_lowercase_state() {
        assert_expansion(b"%p1%PZ", &[Param::Number(73)], b"");
        assert_expansion(b"%p1%Pa", &[Param::Number(12)], b"");
        assert_expansion(b"%p1%Px%gZ%d,%ga%d", &[Param::Number(0)], b"73,0");
    }

    #[test]
    fn enforces_exact_analysis_count_and_type_mask() {
        assert!(expand(b"%p2%d", &[Param::Number(7)]).is_none());
        assert!(expand(b"%p1%d", &[Param::Number(7), Param::Number(8)]).is_none());
        assert!(expand(b"%d,%d", &[Param::Number(7)]).is_none());
        assert!(expand(b"%p1%s", &[Param::Number(7)]).is_none());
        assert!(expand(b"%p1%d", &[Param::String(b"7")]).is_none());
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
        for operator in 1_u8..=u8::MAX {
            let format = [b'%', operator];
            let analysis = analyze(&format);
            let strings = std::array::from_fn::<_, 9, _>(|_| Vec::<u8>::new());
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
        expand(format, params)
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
        hex.as_bytes()
            .chunks_exact(2)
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
