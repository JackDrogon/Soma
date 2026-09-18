use std::ffi::CStr;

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
        let fields: Vec<_> = case.split('\t').collect();
        let (expected_name, expected_hex) = expected.split_once('\t').unwrap();
        assert_eq!(fields[0], expected_name);

        let format = decode_hex(fields[2]);
        let owned = parse_params(fields[1], &fields[3..]);
        let params = borrow_params(&owned);
        let actual = copy_expansion(&format, &params);
        let expected = (expected_hex != "NULL").then(|| decode_hex(expected_hex));
        assert_eq!(actual, expected, "fixture {}", fields[0]);
    }

    assert_eq!(count, 46);
    assert_eq!(count, EXPECTED.lines().count());
    assert_eq!(count, FIXTURES.lines().filter(|line| !line.is_empty() && !line.starts_with('#')).count());
}

#[test]
fn applies_native_width_precision_and_flags() {
    assert_expansion(b"%p1%:08d", &[Param::Number(42)], b"00000042");
    assert_expansion(b"%p1%.5d", &[Param::Number(42)], b"00042");
    assert_expansion(b"%p1%:-8.3d", &[Param::Number(42)], b"042     ");
    assert_expansion(b"%p1%#x", &[Param::Number(42)], b"0x2a");
    assert_expansion(
        b"%p1%:6.3s",
        &[Param::String(b"abcdef")],
        b"   abc",
    );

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
    assert_expansion(
        b"%p1%Pa%{0}%c%'A'%c%{255}%c",
        &[Param::Number(0)],
        &[0x80, b'A', 0xff],
    );
    assert_expansion(b"%p1%c", &[Param::Number(0x141)], b"A");
}

#[test]
fn uses_i32_wrapping_and_zero_divisors() {
    assert_expansion(
        b"%p1%{1}%+%d",
        &[Param::Number(i32::MAX)],
        b"-2147483648",
    );
    assert_expansion(
        b"%p1%p2%/%d",
        &[Param::Number(i32::MIN), Param::Number(-1)],
        b"-2147483648",
    );
    assert_expansion(
        b"%p1%p2%/%d,%p1%p2%m%d",
        &[Param::Number(17), Param::Number(0)],
        b"0,0",
    );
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
    assert_expansion(
        b"%d,%d",
        &[Param::Number(3), Param::Number(7)],
        b"3,7",
    );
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
    let pointer = expand(format, params)?;
    Some(unsafe { CStr::from_ptr(pointer).to_bytes().to_vec() })
}

fn parse_params(signature: &str, fields: &[&str]) -> Vec<OwnedParam> {
    assert_eq!(signature.len(), fields.len());
    signature
        .bytes()
        .zip(fields)
        .map(|(kind, field)| match kind {
            b'i' => OwnedParam::Number(field.parse().unwrap()),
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
