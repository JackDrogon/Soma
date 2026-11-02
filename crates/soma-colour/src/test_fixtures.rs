use crate::colour::{AnsiColour, Colour, ThemeColour};

/// Every colour except the 16.7M RGB values, which are sampled.
pub(crate) fn sample_colours() -> Vec<Colour> {
    let mut colours = vec![Colour::Default, Colour::Terminal];
    colours.extend(AnsiColour::ALL.map(Colour::Basic));
    colours.extend(AnsiColour::ALL.map(Colour::Bright));
    colours.extend((0..=255).map(Colour::Palette));
    colours.extend(ThemeColour::ALL.map(Colour::Theme));
    colours.extend(
        [(0, 0, 0), (0xff, 0xff, 0xff), (0x0a, 0xb0, 0xff), (0x12, 0x34, 0x56)]
            .map(|(red, green, blue)| Colour::Rgb(red, green, blue)),
    );
    colours
}
