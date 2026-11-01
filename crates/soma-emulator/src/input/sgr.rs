use soma_kernel::attributes::CellAttributes;
use soma_kernel::cell::Cell;
use soma_kernel::colour::colour::{AnsiColour, Colour};
use soma_text::strtonum;

use super::params::{InputParam, param_value};

/// Applies an SGR parameter list to `cell`; an empty list or 0 resets it to
/// `default_cell`.
/// Port of `input_csi_dispatch_sgr()`; extended colours consume their following parameters,
/// while colon forms are handled as one field. The nonempty reset preserves the current hyperlink.
///
/// # Panics
/// Panics if a non-string parameter has no numeric/default representation, an internal parser invariant.
pub(super) fn apply_sgr(cell: &mut Cell, params: &[InputParam], default_cell: Cell) {
    // Step 1: an absent list resets the entire cell rather than the attribute-only zero case.
    if params.is_empty() {
        *cell = default_cell;
        return;
    }
    let mut index = 0;
    while index < params.len() {
        // Step 2: apply self-contained colon fields and plain attributes without consuming later fields.
        if let InputParam::String(sub_parameters) = &params[index] {
            apply_sgr_sub_parameters(cell, sub_parameters);
            index += 1;
            continue;
        }
        let number = param_value(params, index, 0, Some(0)).expect("numeric SGR parameter has a default");
        if !matches!(number, 38 | 48 | 58) {
            apply_sgr_attribute(cell, number, default_cell);
            index += 1;
            continue;
        }
        // Step 3: consume the extended-colour form and exactly the arguments accepted by C.
        index += 1;
        let argument = |offset| param_value(params, index + offset, 0, None);
        match argument(0) {
            Some(2) => {
                if apply_sgr_rgb(cell, number, argument(1), argument(2), argument(3)) {
                    index += 3;
                }
            }
            Some(5) => {
                apply_sgr_palette(cell, number, argument(1));
                index += 1;
            }
            _ => {}
        }
        index += 1;
    }
}

/// One plain SGR number; unknown ones are ignored.
fn apply_sgr_attribute(cell: &mut Cell, number: u32, default_cell: Cell) {
    let attributes = &mut cell.attributes;
    match number {
        0 => {
            // A reset keeps the hyperlink, which only OSC 8 ends.
            let link = cell.link;
            *cell = default_cell;
            cell.link = link;
        }
        1 => attributes.insert(CellAttributes::BRIGHT),
        2 => attributes.insert(CellAttributes::DIM),
        3 => attributes.insert(CellAttributes::ITALICS),
        4 => set_underline_style(cell, CellAttributes::UNDERSCORE),
        5 | 6 => attributes.insert(CellAttributes::BLINK),
        7 => attributes.insert(CellAttributes::REVERSE),
        8 => attributes.insert(CellAttributes::HIDDEN),
        9 => attributes.insert(CellAttributes::STRIKETHROUGH),
        21 => set_underline_style(cell, CellAttributes::DOUBLE_UNDERSCORE),
        22 => attributes.remove(CellAttributes::BRIGHT | CellAttributes::DIM),
        23 => attributes.remove(CellAttributes::ITALICS),
        24 => attributes.remove(CellAttributes::ALL_UNDERSCORES),
        25 => attributes.remove(CellAttributes::BLINK),
        27 => attributes.remove(CellAttributes::REVERSE),
        28 => attributes.remove(CellAttributes::HIDDEN),
        29 => attributes.remove(CellAttributes::STRIKETHROUGH),
        30..=37 => cell.foreground = Colour::Basic(AnsiColour::ALL[(number - 30) as usize]),
        39 => cell.foreground = Colour::Default,
        40..=47 => cell.background = Colour::Basic(AnsiColour::ALL[(number - 40) as usize]),
        49 => cell.background = Colour::Default,
        53 => attributes.insert(CellAttributes::OVERLINE),
        55 => attributes.remove(CellAttributes::OVERLINE),
        59 => cell.underline_colour = Colour::Default,
        90..=97 => cell.foreground = Colour::Bright(AnsiColour::ALL[(number - 90) as usize]),
        100..=107 => cell.background = Colour::Bright(AnsiColour::ALL[(number - 100) as usize]),
        _ => {}
    }
}

/// Replaces whichever underline style the cell had with `style`.
fn set_underline_style(cell: &mut Cell, style: CellAttributes) {
    cell.attributes
        .remove(CellAttributes::ALL_UNDERSCORES);
    cell.attributes
        .insert(style);
}

/// SGR 38, 48 or 58 (`selector`) with 5 and palette `index`. An index out of
/// range resets the foreground or background; the underline colour is then
/// left alone, as in tmux.
fn apply_sgr_palette(cell: &mut Cell, selector: u32, index: Option<u32>) {
    let index = index.and_then(|index| u8::try_from(index).ok());
    match (selector, index) {
        (38, Some(index)) => cell.foreground = Colour::Palette(index),
        (48, Some(index)) => cell.background = Colour::Palette(index),
        (58, Some(index)) => cell.underline_colour = Colour::Palette(index),
        (38, None) => cell.foreground = Colour::Default,
        (48, None) => cell.background = Colour::Default,
        _ => {}
    }
}

/// SGR 38, 48 or 58 (`selector`) with 2 and an RGB colour. False, leaving the
/// cell alone, when a component is missing or past 255.
fn apply_sgr_rgb(
    cell: &mut Cell,
    selector: u32,
    red: Option<u32>,
    green: Option<u32>,
    blue: Option<u32>,
) -> bool {
    let component = |value: Option<u32>| value.and_then(|value| u8::try_from(value).ok());
    let (Some(red), Some(green), Some(blue)) = (component(red), component(green), component(blue)) else {
        return false;
    };
    let colour = Colour::Rgb(red, green, blue);
    match selector {
        38 => cell.foreground = colour,
        48 => cell.background = colour,
        58 => cell.underline_colour = colour,
        _ => {}
    }
    true
}

/// tmux keeps the sub-parameters of one SGR parameter in an array of eight
/// and drops the parameter when the eighth arrives.
pub(super) const SGR_SUB_PARAMETERS_LIMIT: usize = 8;

/// Applies one SGR parameter with `:` sub-parameters (tmux
/// `input_csi_dispatch_sgr_colon`): an underline style (`4:n`) or an
/// extended colour (`38:2:[colourspace:]r:g:b`, `38:5:n`).
pub(super) fn apply_sgr_sub_parameters(cell: &mut Cell, param: &[u8]) {
    // Step 1: the numbers, None where a field is empty. A number past INT_MAX
    // or an eighth field drops the whole parameter.
    let mut values = [None; SGR_SUB_PARAMETERS_LIMIT];
    let mut count = 0;
    for field in param.split(|&byte| byte == b':') {
        if !field.is_empty() {
            match strtonum::strtonum(field, 0, i64::from(i32::MAX)) {
                Ok(value) => values[count] = Some(value as u32),
                Err(_) => return,
            }
        }
        count += 1;
        if count == SGR_SUB_PARAMETERS_LIMIT {
            return;
        }
        // tmux renders missing sub-parameters as -1 in its diagnostic log.
        soma_platform::log_debug!(
            "input_csi_dispatch_sgr_colon: {} = {}",
            count - 1,
            values[count - 1].map_or(-1, i64::from)
        );
    }

    // Step 2: what they select. A missing selector has no operation.
    let Some(selector) = values[0] else { return };
    if selector == 4 {
        if count != 2 {
            return;
        }
        let style = match values[1] {
            Some(0) => {
                cell.attributes
                    .remove(CellAttributes::ALL_UNDERSCORES);
                return;
            }
            Some(1) => CellAttributes::UNDERSCORE,
            Some(2) => CellAttributes::DOUBLE_UNDERSCORE,
            Some(3) => CellAttributes::CURLY_UNDERSCORE,
            Some(4) => CellAttributes::DOTTED_UNDERSCORE,
            Some(5) => CellAttributes::DASHED_UNDERSCORE,
            _ => return,
        };
        set_underline_style(cell, style);
        return;
    }
    if count < 2 || !matches!(selector, 38 | 48 | 58) {
        return;
    }
    match values[1] {
        Some(2) if count >= 3 => {
            // Five fields are `38:2:r:g:b`; otherwise a colourspace comes first.
            let first = if count == 5 { 2 } else { 3 };
            if count >= first + 3 {
                apply_sgr_rgb(cell, selector, values[first], values[first + 1], values[first + 2]);
            }
        }
        Some(5) if count >= 3 => apply_sgr_palette(cell, selector, values[2]),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    mod frozen_corpus {
        use super::super::*;
        use crate::test_fixtures::input::corpus::{CorpusDigest, each_sequence};

        /// Given SGR sub-parameters, when applied, then underline styles, colours and rejected fields retain C results.
        #[test]
        fn sgr_sub_parameters_keep_frozen_c_results() {
            // Given
            let start = Cell {
                attributes: CellAttributes::BRIGHT | CellAttributes::CURLY_UNDERSCORE,
                foreground: Colour::Palette(1),
                background: Colour::Rgb(1, 2, 3),
                underline_colour: Colour::Palette(9),
                ..Cell::default()
            };
            let render = |cell: &Cell| {
                format!(
                    "{:x} {:?} {:?} {:?}",
                    cell.attributes
                        .bits(),
                    cell.foreground,
                    cell.background,
                    cell.underline_colour
                )
            };
            let unchanged = "401 Palette(1) Rgb(1, 2, 3) Palette(9)";
            let cases: &[(&[u8], &str)] = &[
                (b"", unchanged),
                (b"4", unchanged),
                (b"4:", unchanged),
                (b"4:0", "1 Palette(1) Rgb(1, 2, 3) Palette(9)"),
                (b"4:1", "5 Palette(1) Rgb(1, 2, 3) Palette(9)"),
                (b"4:2", "201 Palette(1) Rgb(1, 2, 3) Palette(9)"),
                (b"4:3", unchanged),
                (b"4:4", "801 Palette(1) Rgb(1, 2, 3) Palette(9)"),
                (b"4:5", "1001 Palette(1) Rgb(1, 2, 3) Palette(9)"),
                (b"4:6", unchanged),
                (b"4:1:0", unchanged),
                (b"38:5:0", "401 Palette(0) Rgb(1, 2, 3) Palette(9)"),
                (b"48:5:255", "401 Palette(1) Palette(255) Palette(9)"),
                (b"58:5:5", "401 Palette(1) Rgb(1, 2, 3) Palette(5)"),
                (b"38:5:", "401 Default Rgb(1, 2, 3) Palette(9)"),
                (b"48:5:256", "401 Palette(1) Default Palette(9)"),
                (b"58:5:", unchanged),
                (b"58:5:256", unchanged),
                (b"38:5:2147483647", "401 Default Rgb(1, 2, 3) Palette(9)"),
                (b"38:5:2147483648", unchanged),
                (b"38:5:-1", unchanged),
                (b"38:5:+3", "401 Palette(3) Rgb(1, 2, 3) Palette(9)"),
                (b"38:5: 3", "401 Palette(3) Rgb(1, 2, 3) Palette(9)"),
                (b"38:5:3 ", unchanged),
                (b"38:5:3:4", "401 Palette(3) Rgb(1, 2, 3) Palette(9)"),
                (b"38:5:3:4:5:6:7", "401 Palette(3) Rgb(1, 2, 3) Palette(9)"),
                (b"38:5:3:4:5:6:7:0", unchanged),
                (b"38:2:1:2:3", "401 Rgb(1, 2, 3) Rgb(1, 2, 3) Palette(9)"),
                (b"48:2:0:255:0", "401 Palette(1) Rgb(0, 255, 0) Palette(9)"),
                (b"58:2:1:2:3", "401 Palette(1) Rgb(1, 2, 3) Rgb(1, 2, 3)"),
                (b"38:2::1:2:3", "401 Rgb(1, 2, 3) Rgb(1, 2, 3) Palette(9)"),
                (b"38:2:6:1:2:3", "401 Rgb(1, 2, 3) Rgb(1, 2, 3) Palette(9)"),
                (b"38:2:1:2", unchanged),
                (b"38:2:1:2:256", unchanged),
                (b"38:2:1::3", unchanged),
                (b"38:2:0:1:2:3:4", "401 Rgb(1, 2, 3) Rgb(1, 2, 3) Palette(9)"),
                (b"38:2:0:1:2:3:4:5", unchanged),
                (b"38:3:1", unchanged),
                (b"6:5:1", unchanged),
                (b":5:1", unchanged),
            ];
            for &(param, expected) in cases {
                // When
                let mut cell = start;
                apply_sgr_sub_parameters(&mut cell, param);
                // Then
                assert_eq!(render(&cell), expected, "{param:?}");
            }

            let mut digest = CorpusDigest::new();
            let mut record = |param: &[u8]| {
                let mut cell = start;
                apply_sgr_sub_parameters(&mut cell, param);
                digest.record(render(&cell));
            };
            let fields: [&[u8]; 14] = [
                b"",
                b"0",
                b"1",
                b"2",
                b"3",
                b"4",
                b"5",
                b"6",
                b"38",
                b"48",
                b"58",
                b"256",
                b"2147483647",
                b"2147483648",
            ];
            each_sequence(fields.len(), 5, &mut |indexes| {
                if indexes.len() >= 2 {
                    let param = indexes
                        .iter()
                        .map(|&index| fields[index])
                        .collect::<Vec<_>>()
                        .join(&b':');
                    record(&param);
                }
            });
            // Longer lists, drawn with a fixed pseudo-random sequence.
            let mut seed = 0x5eed_u64;
            for _ in 0..20_000 {
                // Modular LCG step; the multiplier is odd, so it wraps.
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let count = 6 + (seed >> 33) as usize % 5;
                let param = (0..count)
                    .map(|position| fields[((seed >> (position * 4 % 60)) as usize) % fields.len()])
                    .collect::<Vec<_>>()
                    .join(&b':');
                record(&param);
            }
            digest.assert_frozen(599_180, 0x31ac_a1d5_ea47_7799);
        }
    }

    mod colours {
        use soma_kernel::cell::GRID_DEFAULT_CELL;

        use super::super::*;
        use crate::input::params::InputParams;

        /// Given missing or oversized extended-colour fields, when SGR is applied, then tmux's reset and consume rules hold.
        #[test]
        fn extended_colours_keep_missing_and_invalid_component_rules() {
            // Given
            for (bytes, expected) in [
                (b"38;5;".as_slice(), Colour::Default),
                (b"38;5;256", Colour::Default),
                (b"38;5;255", Colour::Palette(255)),
                (b"38;2;1;2;3", Colour::Rgb(1, 2, 3)),
                (b"38;2;;34;56", Colour::Basic(AnsiColour::Blue)),
                (b"38:2::1:2:3", Colour::Rgb(1, 2, 3)),
                (b"38:2:1::3", Colour::Basic(AnsiColour::Red)),
                (b"38:5:", Colour::Default),
                (b"38:5:2147483648", Colour::Basic(AnsiColour::Red)),
            ] {
                let mut params = InputParams::default();
                for &byte in bytes {
                    assert!(params.collect_parameter(byte), "{bytes:?}");
                }
                assert!(params.split(), "{bytes:?}");
                let mut cell = Cell {
                    foreground: Colour::Basic(AnsiColour::Red),
                    ..GRID_DEFAULT_CELL
                };
                // When
                apply_sgr(&mut cell, params.as_slice(), GRID_DEFAULT_CELL);
                // Then
                assert_eq!(cell.foreground, expected, "{bytes:?}");
            }
        }
    }
}
