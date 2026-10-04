use super::*;

/// Applies an SGR parameter list to `cell`; an empty list or 0 resets it to
/// `default_cell`.
pub(super) fn apply_sgr(cell: &mut Cell, params: &[InputParam], default_cell: Cell) {
    if params.is_empty() {
        *cell = default_cell;
        return;
    }
    let mut index = 0;
    while index < params.len() {
        if let InputParam::String(sub_parameters) = &params[index] {
            apply_sgr_sub_parameters(cell, sub_parameters);
            index += 1;
            continue;
        }
        let number = param_value(params, index, 0, Some(0)).expect("numeric SGR parameter has a default");
        match number {
            // An extended colour takes its form and values from the
            // parameters that follow, which it then consumes.
            38 | 48 | 58 => {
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
            }
            _ => apply_sgr_attribute(cell, number, default_cell),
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
            match strtonum(field, 0, i64::from(i32::MAX)) {
                Ok(value) => values[count] = Some(value as u32),
                Err(_) => return,
            }
        }
        count += 1;
        if count == SGR_SUB_PARAMETERS_LIMIT {
            return;
        }
        // tmux renders missing sub-parameters as -1 in its diagnostic log.
        crate::log_debug!(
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
    mod colours {
        use super::super::*;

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
