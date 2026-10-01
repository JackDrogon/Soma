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
        let number = param_value(params, index, 0, 0);
        match number {
            // An extended colour takes its form and values from the
            // parameters that follow, which it then consumes.
            38 | 48 | 58 => {
                index += 1;
                let argument = |offset| param_value(params, index + offset, 0, -1);
                match argument(0) {
                    2 => {
                        if apply_sgr_rgb(cell, number, argument(1), argument(2), argument(3)) {
                            index += 3;
                        }
                    }
                    5 => {
                        apply_sgr_256(cell, number, argument(1));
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
pub(super) fn apply_sgr_attribute(cell: &mut Cell, number: i32, default_cell: Cell) {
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
        4 => set_underscore(cell, CellAttributes::UNDERSCORE),
        5 | 6 => attributes.insert(CellAttributes::BLINK),
        7 => attributes.insert(CellAttributes::REVERSE),
        8 => attributes.insert(CellAttributes::HIDDEN),
        9 => attributes.insert(CellAttributes::STRIKETHROUGH),
        21 => set_underscore(cell, CellAttributes::DOUBLE_UNDERSCORE),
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
#[inline]
pub(super) fn set_underscore(cell: &mut Cell, style: CellAttributes) {
    cell.attributes
        .remove(CellAttributes::ALL_UNDERSCORES);
    cell.attributes
        .insert(style);
}

/// SGR 38, 48 or 58 (`selector`) with 5 and palette `index`. An index out of
/// range resets the foreground or background; the underline colour is then
/// left alone, as in tmux.
pub(super) fn apply_sgr_256(cell: &mut Cell, selector: i32, index: i32) {
    match (selector, u8::try_from(index)) {
        (38, Ok(index)) => cell.foreground = Colour::Palette(index),
        (48, Ok(index)) => cell.background = Colour::Palette(index),
        (58, Ok(index)) => cell.underline_colour = Colour::Palette(index),
        (38, Err(_)) => cell.foreground = Colour::Default,
        (48, Err(_)) => cell.background = Colour::Default,
        _ => {}
    }
}

/// SGR 38, 48 or 58 (`selector`) with 2 and an RGB colour. False, leaving the
/// cell alone, when a component is missing or past 255.
pub(super) fn apply_sgr_rgb(cell: &mut Cell, selector: i32, red: i32, green: i32, blue: i32) -> bool {
    let (Ok(red), Ok(green), Ok(blue)) = (u8::try_from(red), u8::try_from(green), u8::try_from(blue)) else {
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
    // Step 1: the numbers, -1 where a field is empty. A number past INT_MAX
    // or an eighth field drops the whole parameter.
    let mut values = [-1; SGR_SUB_PARAMETERS_LIMIT];
    let mut count = 0;
    for field in param.split(|&byte| byte == b':') {
        if !field.is_empty() {
            match strtonum(field, 0, i64::from(INT_MAX)) {
                Ok(value) => values[count] = value as i32,
                Err(_) => return,
            }
        }
        count += 1;
        if count == SGR_SUB_PARAMETERS_LIMIT {
            return;
        }
        crate::log_debug!("input_csi_dispatch_sgr_colon: {} = {}", count - 1, values[count - 1]);
    }

    // Step 2: what they select. Missing fields stay -1, which every use
    // below treats as out of range.
    let selector = values[0];
    if selector == 4 {
        if count != 2 {
            return;
        }
        let style = match values[1] {
            0 => {
                cell.attributes
                    .remove(CellAttributes::ALL_UNDERSCORES);
                return;
            }
            1 => CellAttributes::UNDERSCORE,
            2 => CellAttributes::DOUBLE_UNDERSCORE,
            3 => CellAttributes::CURLY_UNDERSCORE,
            4 => CellAttributes::DOTTED_UNDERSCORE,
            5 => CellAttributes::DASHED_UNDERSCORE,
            _ => return,
        };
        set_underscore(cell, style);
        return;
    }
    if count < 2 || !matches!(selector, 38 | 48 | 58) {
        return;
    }
    match values[1] {
        2 if count >= 3 => {
            // Five fields are `38:2:r:g:b`; otherwise a colourspace comes first.
            let first = if count == 5 { 2 } else { 3 };
            if count >= first + 3 {
                apply_sgr_rgb(cell, selector, values[first], values[first + 1], values[first + 2]);
            }
        }
        5 if count >= 3 => apply_sgr_256(cell, selector, values[2]),
        _ => {}
    }
}
