use soma_kernel::attributes::CellAttributes;
use soma_kernel::cell::{Cell, CellFlags};
use soma_kernel::colour::colour::{AnsiColour, Colour, ThemeColour};
use soma_kernel::colour::colour_palette::ColourPalette;
use soma_kernel::colour::palette_conversions::{nearest_palette_index, palette_to_sixteen};

use super::colour_writer::ColourWriter;
use crate::term::{TermCaps, TermFlags, TtyCode};

/// The outer terminal's colour support, read once per cell so that choosing
/// and writing colours below are plain functions of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ColourCapabilities {
    /// Colours the terminal shows: 256 with `TermFlags::COLOURS_256`, else its `colors`.
    count: u32,
    /// `TermFlags::COLOURS_256`: bright colours go out as aixterm SGR 90-97 and 100-107.
    has_256_colours: bool,
    /// `TermFlags::RGB_COLOURS`: RGB colours need no downgrade.
    has_rgb_colours: bool,
    /// `nobr`: bold does not brighten the basic colours.
    bold_is_not_bright: bool,
    setaf: bool,
    setab: bool,
    setrgbf: bool,
    setrgbb: bool,
    /// `Setulc1`: underline colours by palette index.
    setulc1: bool,
    /// `Setulc`: underline colours by packed RGB value.
    setulc: bool,
    /// `setal` together with `RGB`: the other packed RGB underline form.
    setal_rgb: bool,
    /// `AX`: SGR 39 and 49 restore one default colour without a full reset.
    ax: bool,
}

impl ColourCapabilities {
    /// Snapshots effective colour flags and capabilities after terminal features and overrides.
    /// An absent `colors` value means no reported colours; the snapshot performs no output.
    pub(super) fn of(term: &TermCaps) -> Self {
        let has = |code| term.has(code);
        let flags = term.flags();
        let has_256_colours = flags.contains(TermFlags::COLOURS_256);
        ColourCapabilities {
            count: if has_256_colours {
                256
            } else {
                term.number(TtyCode::TTYC_COLORS)
                    .unwrap_or(0) as u32
            },
            has_256_colours,
            has_rgb_colours: flags.contains(TermFlags::RGB_COLOURS),
            bold_is_not_bright: has(TtyCode::TTYC_NOBR),
            setaf: has(TtyCode::TTYC_SETAF),
            setab: has(TtyCode::TTYC_SETAB),
            setrgbf: has(TtyCode::TTYC_SETRGBF),
            setrgbb: has(TtyCode::TTYC_SETRGBB),
            setulc1: has(TtyCode::TTYC_SETULC1),
            setulc: has(TtyCode::TTYC_SETULC),
            setal_rgb: has(TtyCode::TTYC_SETAL) && has(TtyCode::TTYC_RGB),
            ax: term.flag(TtyCode::TTYC_AX),
        }
    }
}

/// A theme colour resolved through the client's theme; the default colour
/// without a client (`tty_map_theme_colour`). Other colours pass through.
pub(super) fn resolve_theme_colour(
    colour: Colour,
    theme_colours: Option<[Colour; ThemeColour::COUNT]>,
) -> Colour {
    // tmux's -1 carries the theme flag with an index past the theme table, so
    // it becomes the default colour here, after any palette substitution.
    if colour == Colour::Unset {
        return Colour::Default;
    }
    let Colour::Theme(theme) = colour else {
        return colour;
    };
    match theme_colours.map(|colours| colours[theme.index()]) {
        Some(Colour::Theme(_)) | None => Colour::Default,
        Some(resolved) => resolved,
    }
}

/// The closest of the sixteen basic and bright colours to a palette entry, as
/// its ANSI colour and whether it is the bright variant.
fn palette_to_basic(index: u8) -> (AnsiColour, bool) {
    let sixteen = palette_to_sixteen(index);
    (AnsiColour::ALL[usize::from(sixteen & 7)], sixteen >= 8)
}

/// Fits a cell's foreground to the pane palette, the client theme and the
/// terminal's colour depth (`tty_check_fg`); may set `BRIGHT` to stand in for a
/// bright colour.
pub(super) fn select_foreground(
    cell: &mut Cell,
    palette: Option<&ColourPalette>,
    theme_colours: Option<[Colour; ThemeColour::COUNT]>,
    capabilities: &ColourCapabilities,
) {
    // Step 1: palette override. Where bold brightens, a bold basic colour is
    // looked up as its bright twin, but stays basic if that has no entry.
    if !cell
        .flags
        .contains(CellFlags::NO_PALETTE)
    {
        let lookup = match cell.foreground {
            Colour::Basic(ansi)
                if cell
                    .attributes
                    .contains(CellAttributes::BRIGHT)
                    && !capabilities.bold_is_not_bright =>
            {
                Colour::Bright(ansi)
            }
            other => other,
        };
        if let Some(colour) = palette.and_then(|palette| palette.get(lookup)) {
            cell.foreground = colour;
        }
    }
    cell.foreground = resolve_theme_colour(cell.foreground, theme_colours);

    // Step 2: downgrade to the terminal's depth, RGB -> 256 -> 16 -> 8.
    if let Colour::Rgb(red, green, blue) = cell.foreground {
        if capabilities.has_rgb_colours {
            return;
        }
        cell.foreground = Colour::Palette(nearest_palette_index(red, green, blue));
    }
    match cell.foreground {
        Colour::Palette(index) if capabilities.count < 256 => {
            cell.foreground = match palette_to_basic(index) {
                (ansi, false) => Colour::Basic(ansi),
                (ansi, true) if capabilities.count >= 16 => Colour::Bright(ansi),
                // Black on black or white on white is unreadable, so flip the foreground.
                (AnsiColour::Black, true) if cell.background == Colour::Basic(AnsiColour::Black) => {
                    Colour::Basic(AnsiColour::White)
                }
                (AnsiColour::White, true) if cell.background == Colour::Basic(AnsiColour::White) => {
                    Colour::Basic(AnsiColour::Black)
                }
                (ansi, true) => Colour::Basic(ansi),
            };
        }
        Colour::Bright(ansi) if capabilities.count < 16 => {
            cell.foreground = Colour::Basic(ansi);
            cell.attributes
                .insert(CellAttributes::BRIGHT);
        }
        _ => {}
    }
}

/// Fits a cell's background as [`select_foreground`] does, without the bold
/// substitutions (`tty_check_bg`).
pub(super) fn select_background(
    cell: &mut Cell,
    palette: Option<&ColourPalette>,
    theme_colours: Option<[Colour; ThemeColour::COUNT]>,
    capabilities: &ColourCapabilities,
) {
    // Step 1: palette override and theme.
    if !cell
        .flags
        .contains(CellFlags::NO_PALETTE)
        && let Some(colour) = palette.and_then(|palette| palette.get(cell.background))
    {
        cell.background = colour;
    }
    cell.background = resolve_theme_colour(cell.background, theme_colours);

    // Step 2: downgrade to the terminal's depth.
    if let Colour::Rgb(red, green, blue) = cell.background {
        if capabilities.has_rgb_colours {
            return;
        }
        cell.background = Colour::Palette(nearest_palette_index(red, green, blue));
    }
    match cell.background {
        Colour::Palette(index) if capabilities.count < 256 => {
            cell.background = match palette_to_basic(index) {
                (ansi, true) if capabilities.count >= 16 => Colour::Bright(ansi),
                (ansi, _) => Colour::Basic(ansi),
            };
        }
        Colour::Bright(ansi) if capabilities.count < 16 => cell.background = Colour::Basic(ansi),
        _ => {}
    }
}

/// Fits a cell's underline colour (`tty_check_us`): without `Setulc1` only RGB
/// forms exist, so every other fixed colour becomes its RGB value.
pub(super) fn select_underline(
    cell: &mut Cell,
    palette: Option<&ColourPalette>,
    theme_colours: Option<[Colour; ThemeColour::COUNT]>,
    capabilities: &ColourCapabilities,
) {
    if !cell
        .flags
        .contains(CellFlags::NO_PALETTE)
        && let Some(colour) = palette.and_then(|palette| palette.get(cell.underline_colour))
    {
        cell.underline_colour = colour;
    }
    cell.underline_colour = resolve_theme_colour(cell.underline_colour, theme_colours);
    if !capabilities.setulc1 {
        cell.underline_colour = cell
            .underline_colour
            .to_rgb()
            .map_or(Colour::Default, |(red, green, blue)| Colour::Rgb(red, green, blue));
    }
}

/// Moves the terminal from its current colours to `cell`'s, which the
/// `select_*` functions have already fitted to `capabilities` (`tty_colours`).
pub(super) fn write_colours(writer: &mut impl ColourWriter, cell: &Cell, capabilities: &ColourCapabilities) {
    let current = *writer.current();
    if (cell.foreground, cell.background, cell.underline_colour)
        == (current.foreground, current.background, current.underline_colour)
    {
        return;
    }

    // Step 1: default colours. Without `AX` only a full reset restores them.
    if cell
        .foreground
        .is_default_or_terminal()
        || cell
            .background
            .is_default_or_terminal()
    {
        if !capabilities.ax {
            writer.reset();
        } else {
            if cell
                .foreground
                .is_default_or_terminal()
                && !writer
                    .current()
                    .foreground
                    .is_default_or_terminal()
            {
                writer.sgr(39);
                writer
                    .current()
                    .foreground = cell.foreground;
            }
            if cell
                .background
                .is_default_or_terminal()
                && !writer
                    .current()
                    .background
                    .is_default_or_terminal()
            {
                writer.sgr(49);
                writer
                    .current()
                    .background = cell.background;
            }
        }
    }

    // Step 2: every other colour that still differs.
    if !cell
        .foreground
        .is_default_or_terminal()
        && cell.foreground
            != writer
                .current()
                .foreground
    {
        write_foreground(writer, cell.foreground, capabilities);
    }
    if !cell
        .background
        .is_default_or_terminal()
        && cell.background
            != writer
                .current()
                .background
    {
        write_background(writer, cell.background, capabilities);
    }
    if cell.underline_colour
        != writer
            .current()
            .underline_colour
    {
        write_underline(writer, cell.underline_colour, capabilities);
    }
}

/// Sets a foreground that is neither default nor a theme colour (`tty_colours_fg`).
fn write_foreground(writer: &mut impl ColourWriter, fg: Colour, capabilities: &ColourCapabilities) {
    if matches!(
        writer
            .current()
            .foreground,
        Colour::Bright(_)
    ) && !matches!(fg, Colour::Bright(_))
    {
        writer.reset();
    }

    match fg {
        Colour::Palette(_) | Colour::Rgb(..) => write_extended_colour(writer, fg, false, capabilities),
        Colour::Bright(ansi) if capabilities.has_256_colours => {
            writer.sgr(90 + u32::from(ansi.index()));
        }
        Colour::Bright(ansi) => writer.code_number(TtyCode::TTYC_SETAF, (8 + ansi.index()).into()),
        Colour::Basic(ansi) => writer.code_number(
            TtyCode::TTYC_SETAF,
            ansi.index()
                .into(),
        ),
        Colour::Default | Colour::Terminal | Colour::Theme(_) | Colour::Unset => {
            unreachable!("default, theme and unset colours are handled before output")
        }
    }
    writer
        .current()
        .foreground = fg;
}

/// Sets a background that is neither default nor a theme colour (`tty_colours_bg`).
fn write_background(writer: &mut impl ColourWriter, bg: Colour, capabilities: &ColourCapabilities) {
    match bg {
        Colour::Palette(_) | Colour::Rgb(..) => write_extended_colour(writer, bg, true, capabilities),
        Colour::Bright(ansi) if capabilities.has_256_colours => {
            writer.sgr(100 + u32::from(ansi.index()));
        }
        Colour::Bright(ansi) => writer.code_number(TtyCode::TTYC_SETAB, (8 + ansi.index()).into()),
        Colour::Basic(ansi) => writer.code_number(
            TtyCode::TTYC_SETAB,
            ansi.index()
                .into(),
        ),
        Colour::Default | Colour::Terminal | Colour::Theme(_) | Colour::Unset => {
            unreachable!("default, theme and unset colours are handled before output")
        }
    }
    writer
        .current()
        .background = bg;
}

/// Sets the underline colour (`tty_colours_us`).
fn write_underline(writer: &mut impl ColourWriter, us: Colour, capabilities: &ColourCapabilities) {
    match us {
        Colour::Default | Colour::Terminal => writer.code(TtyCode::TTYC_OL),
        Colour::Rgb(red, green, blue) => {
            let packed = i32::from(red) << 16 | i32::from(green) << 8 | i32::from(blue);
            if capabilities.setulc {
                writer.code_number(TtyCode::TTYC_SETULC, packed);
            } else if capabilities.setal_rgb {
                writer.code_number(TtyCode::TTYC_SETAL, packed);
            }
        }
        _ => {
            // By palette index, where the bright colours are entries 8-15.
            let index = match us {
                Colour::Basic(ansi) => ansi.index(),
                Colour::Bright(ansi) => 8 + ansi.index(),
                Colour::Palette(index) => index,
                _ => unreachable!("theme and unset colours are resolved before output"),
            };
            writer.code_number(TtyCode::TTYC_SETULC1, index.into());
        }
    }
    writer
        .current()
        .underline_colour = us;
}

/// Sets a palette or RGB colour with terminfo (`tty_try_colour`). As in tmux, a
/// palette foreground falls back to `setab` when there is no `setaf`.
fn write_extended_colour(
    writer: &mut impl ColourWriter,
    colour: Colour,
    background: bool,
    capabilities: &ColourCapabilities,
) {
    match colour {
        Colour::Palette(index) if !background && capabilities.setaf => {
            writer.code_number(TtyCode::TTYC_SETAF, index.into());
        }
        Colour::Palette(index) if capabilities.setab => {
            writer.code_number(TtyCode::TTYC_SETAB, index.into());
        }
        Colour::Rgb(red, green, blue) if !background && capabilities.setrgbf => {
            writer.code_rgb(TtyCode::TTYC_SETRGBF, red, green, blue);
        }
        Colour::Rgb(red, green, blue) if capabilities.setrgbb => {
            writer.code_rgb(TtyCode::TTYC_SETRGBB, red, green, blue);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::cell::GRID_DEFAULT_CELL;

    use super::*;
    use crate::term::TermCaps;

    mod colour_selection {
        use super::*;

        /// Given no colors capability, when selecting a bright foreground, then it uses the basic bold fallback.
        #[test]
        fn missing_colour_count_keeps_the_basic_bold_fallback() {
            // Given
            let term = TermCaps::new(b"no-colors", None);
            let capabilities = ColourCapabilities::of(&term);
            let mut cell = Cell {
                foreground: Colour::Bright(AnsiColour::Red),
                ..GRID_DEFAULT_CELL
            };
            // When
            select_foreground(&mut cell, None, None, &capabilities);
            // Then
            assert_eq!(capabilities.count, 0, "missing colors gained a colour count");
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Red));
            assert!(
                cell.attributes
                    .contains(CellAttributes::BRIGHT),
                "bright fallback lost bold"
            );
        }

        /// Given a cell opting out of the pane palette, when selected, then its basic colour stays intact.
        #[test]
        fn no_palette_preserves_the_requested_colour() {
            // Given
            let mut cell = cell(Colour::Basic(AnsiColour::Red), Colour::Default, Colour::Default);
            cell.flags
                .insert(CellFlags::NO_PALETTE);
            let palette = sample_palette();
            // When
            select_foreground(&mut cell, Some(&palette), None, &FULL);
            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Red), "selected cell {cell:?}");
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Output {
        Reset,
        Sgr(u32),
        Code(TtyCode),
        Number(TtyCode, i32),
        Rgb(TtyCode, u8, u8, u8),
    }

    struct Recorder {
        cell: Cell,
        outputs: Vec<Output>,
    }

    impl ColourWriter for Recorder {
        fn current(&mut self) -> &mut Cell {
            &mut self.cell
        }
        fn reset(&mut self) {
            self.outputs
                .push(Output::Reset);
            self.cell = default_cell();
        }
        fn sgr(&mut self, parameter: u32) {
            self.outputs
                .push(Output::Sgr(parameter));
        }
        fn code(&mut self, code: TtyCode) {
            self.outputs
                .push(Output::Code(code));
        }
        fn code_number(&mut self, code: TtyCode, number: i32) {
            self.outputs
                .push(Output::Number(code, number));
        }
        fn code_rgb(&mut self, code: TtyCode, red: u8, green: u8, blue: u8) {
            self.outputs
                .push(Output::Rgb(code, red, green, blue));
        }
    }

    const FULL: ColourCapabilities = ColourCapabilities {
        count: 256,
        has_256_colours: true,
        has_rgb_colours: true,
        bold_is_not_bright: false,
        setaf: true,
        setab: true,
        setrgbf: true,
        setrgbb: true,
        setulc1: true,
        setulc: true,
        setal_rgb: true,
        ax: true,
    };

    fn capability_sets() -> Vec<ColourCapabilities> {
        vec![
            FULL,
            ColourCapabilities {
                has_rgb_colours: false,
                setrgbf: false,
                ..FULL
            },
            ColourCapabilities {
                has_256_colours: false,
                setulc1: false,
                ..FULL
            },
            ColourCapabilities {
                count: 88,
                has_256_colours: false,
                has_rgb_colours: false,
                setulc: false,
                ..FULL
            },
            ColourCapabilities {
                count: 16,
                has_256_colours: false,
                has_rgb_colours: false,
                setulc1: false,
                setulc: false,
                ax: false,
                ..FULL
            },
            ColourCapabilities {
                count: 16,
                has_256_colours: false,
                has_rgb_colours: true,
                setaf: false,
                setrgbf: false,
                ..FULL
            },
            ColourCapabilities {
                count: 8,
                has_256_colours: false,
                has_rgb_colours: false,
                bold_is_not_bright: true,
                setulc1: false,
                setulc: false,
                setal_rgb: false,
                ax: false,
                ..FULL
            },
            ColourCapabilities {
                count: 0,
                has_256_colours: false,
                has_rgb_colours: false,
                bold_is_not_bright: false,
                setaf: false,
                setab: false,
                setrgbf: false,
                setrgbb: false,
                setulc1: false,
                setulc: false,
                setal_rgb: false,
                ax: false,
            },
        ]
    }

    fn sample_colours() -> Vec<Colour> {
        let mut colours = vec![Colour::Default, Colour::Terminal, Colour::Unset];
        colours.extend(AnsiColour::ALL.map(Colour::Basic));
        colours.extend(AnsiColour::ALL.map(Colour::Bright));
        colours.extend((0..=255).map(Colour::Palette));
        colours.extend(ThemeColour::ALL.map(Colour::Theme));
        colours.extend(
            [
                (0, 0, 0),
                (0xff, 0xff, 0xff),
                (0x5f, 0x87, 0xaf),
                (0x80, 0x80, 0x80),
                (0x12, 0x34, 0x56),
                (0xee, 0x10, 0x10),
            ]
            .map(|(red, green, blue)| Colour::Rgb(red, green, blue)),
        );
        colours
    }

    fn sample_palette() -> ColourPalette {
        let mut palette = ColourPalette::default();
        for (index, colour) in [
            (1, Colour::Rgb(0xff, 0, 0x80)),
            (4, Colour::Palette(200)),
            (9, Colour::Bright(AnsiColour::Cyan)),
            (15, Colour::Theme(ThemeColour::Red)),
            (100, Colour::Basic(AnsiColour::Black)),
            (231, Colour::Default),
        ] {
            palette.set(index, Some(colour));
        }
        palette
    }

    fn sample_theme_colours() -> [Colour; ThemeColour::COUNT] {
        let mut colours = [Colour::Default; ThemeColour::COUNT];
        colours[ThemeColour::Black.index()] = Colour::Rgb(0x0d, 0x0d, 0x0d);
        colours[ThemeColour::White.index()] = Colour::Basic(AnsiColour::White);
        colours[ThemeColour::Green.index()] = Colour::Palette(154);
        colours[ThemeColour::Red.index()] = Colour::Bright(AnsiColour::Red);
        colours[ThemeColour::Blue.index()] = Colour::Theme(ThemeColour::Cyan);
        colours
    }

    fn default_cell() -> Cell {
        GRID_DEFAULT_CELL
    }

    fn cell(fg: Colour, bg: Colour, us: Colour) -> Cell {
        Cell {
            foreground: fg,
            background: bg,
            underline_colour: us,
            ..default_cell()
        }
    }

    fn current_cells() -> Vec<Cell> {
        vec![
            default_cell(),
            cell(Colour::Bright(AnsiColour::Red), Colour::Basic(AnsiColour::Blue), Colour::Default),
            cell(Colour::Palette(100), Colour::Default, Colour::Rgb(1, 2, 3)),
            cell(Colour::Rgb(9, 8, 7), Colour::Rgb(1, 1, 1), Colour::Palette(3)),
            cell(
                Colour::Basic(AnsiColour::Green),
                Colour::Bright(AnsiColour::White),
                Colour::Basic(AnsiColour::Black),
            ),
            cell(Colour::Default, Colour::Palette(20), Colour::Default),
            cell(Colour::Palette(100), Colour::Bright(AnsiColour::Yellow), Colour::Default),
        ]
    }

    fn run(
        input: Cell,
        current: Cell,
        palette: Option<&ColourPalette>,
        theme_colours: Option<[Colour; ThemeColour::COUNT]>,
        capabilities: &ColourCapabilities,
    ) -> (Cell, Recorder) {
        let mut selected = input;
        select_foreground(&mut selected, palette, theme_colours, capabilities);
        select_background(&mut selected, palette, theme_colours, capabilities);
        select_underline(&mut selected, palette, theme_colours, capabilities);
        let mut recorder = Recorder {
            cell: current,
            outputs: Vec::new(),
        };
        write_colours(&mut recorder, &selected, capabilities);
        (selected, recorder)
    }

    #[test]
    fn pinned_colour_choices() {
        use Output::{Number, Reset, Rgb, Sgr};
        const SETAF: TtyCode = TtyCode::TTYC_SETAF;
        const SETAB: TtyCode = TtyCode::TTYC_SETAB;
        let caps = capability_sets();
        let (full, no_rgb, sixteen, eight) = (caps[0], caps[1], caps[4], caps[6]);
        let no_setaf = ColourCapabilities {
            setaf: false,
            ..FULL
        };
        let no_setulc1 = ColourCapabilities {
            setulc1: false,
            ..FULL
        };
        let (black, white, red) = (AnsiColour::Black, AnsiColour::White, AnsiColour::Red);
        let default = default_cell();
        let palette = sample_palette();
        let bold = |mut cell: Cell| {
            cell.attributes = CellAttributes::BRIGHT;
            cell
        };
        let fg = |colour| cell(colour, Colour::Default, Colour::Default);

        let cases = vec![
            ("basic", full, fg(Colour::Basic(red)), default, false, Colour::Basic(red), vec![Number(SETAF, 1)]),
            ("bright", full, fg(Colour::Bright(red)), default, false, Colour::Bright(red), vec![Sgr(91)]),
            (
                "bright 16",
                sixteen,
                fg(Colour::Bright(red)),
                default,
                false,
                Colour::Bright(red),
                vec![Reset, Number(SETAF, 9)],
            ),
            (
                "bright 8",
                eight,
                fg(Colour::Bright(red)),
                default,
                false,
                Colour::Basic(red),
                vec![Reset, Number(SETAF, 1)],
            ),
            (
                "palette",
                sixteen,
                fg(Colour::Palette(196)),
                default,
                false,
                Colour::Bright(red),
                vec![Reset, Number(SETAF, 9)],
            ),
            (
                "rgb",
                full,
                fg(Colour::Rgb(0x12, 0x34, 0x56)),
                default,
                false,
                Colour::Rgb(0x12, 0x34, 0x56),
                vec![Rgb(TtyCode::TTYC_SETRGBF, 0x12, 0x34, 0x56)],
            ),
            (
                "rgb palette",
                no_rgb,
                fg(Colour::Rgb(0x5f, 0x87, 0xaf)),
                default,
                false,
                Colour::Palette(67),
                vec![Number(SETAF, 67)],
            ),
            (
                "setab fallback",
                no_setaf,
                fg(Colour::Palette(200)),
                default,
                false,
                Colour::Palette(200),
                vec![Number(SETAB, 200)],
            ),
        ];
        for (name, capabilities, input, current, with_palette, foreground, outputs) in cases {
            let palette = with_palette.then_some(&palette);
            let (cell, recorder) = run(input, current, palette, None, &capabilities);
            assert_eq!(cell.foreground, foreground, "{name}");
            assert_eq!(recorder.outputs, outputs, "{name}");
        }
        let (selected, _) = run(bold(fg(Colour::Basic(red))), default, Some(&palette), None, &full);
        assert_eq!(selected.foreground, Colour::Bright(AnsiColour::Cyan));
        let theme = fg(Colour::Theme(ThemeColour::Green));
        let (selected, recorder) = run(theme, default, None, Some(sample_theme_colours()), &full);
        assert_eq!((selected.foreground, recorder.outputs), (Colour::Palette(154), vec![Number(SETAF, 154)]));
        let underline = cell(Colour::Default, Colour::Default, Colour::Bright(red));
        let (selected, recorder) = run(underline, default, None, None, &no_setulc1);
        assert_eq!(selected.underline_colour, Colour::Rgb(0xff, 0, 0));
        assert_eq!(recorder.outputs, vec![Number(TtyCode::TTYC_SETULC, 0xff0000)]);
        let flipped = cell(Colour::Palette(8), Colour::Basic(black), Colour::Default);
        let (cell, _) = run(flipped, default, None, None, &eight);
        assert_eq!(cell.foreground, Colour::Basic(white));
    }

    mod extended_capability_choices {
        use super::*;

        /// Given every setaf/setab combination, when writing a palette colour, then tmux's fallback is retained.
        #[test]
        fn palette_uses_the_foreground_capability_or_falls_back_to_background() {
            // Given
            for setaf in [false, true] {
                for setab in [false, true] {
                    let capabilities = ColourCapabilities {
                        setaf,
                        setab,
                        ..FULL
                    };
                    for background in [false, true] {
                        let mut recorder = Recorder {
                            cell: default_cell(),
                            outputs: Vec::new(),
                        };
                        // When
                        write_extended_colour(&mut recorder, Colour::Palette(200), background, &capabilities);
                        // Then
                        let expected = if !background && setaf {
                            vec![Output::Number(TtyCode::TTYC_SETAF, 200)]
                        } else if setab {
                            vec![Output::Number(TtyCode::TTYC_SETAB, 200)]
                        } else {
                            Vec::new()
                        };
                        assert_eq!(
                            recorder.outputs, expected,
                            "setaf={setaf}, setab={setab}, background={background}"
                        );
                    }
                }
            }
        }

        /// Given every RGB capability combination, when writing RGB, then foreground priority and fallback hold.
        #[test]
        fn rgb_uses_the_foreground_capability_or_falls_back_to_background() {
            // Given
            for setrgbf in [false, true] {
                for setrgbb in [false, true] {
                    let capabilities = ColourCapabilities {
                        setrgbf,
                        setrgbb,
                        ..FULL
                    };
                    for background in [false, true] {
                        let mut recorder = Recorder {
                            cell: default_cell(),
                            outputs: Vec::new(),
                        };
                        // When
                        write_extended_colour(
                            &mut recorder,
                            Colour::Rgb(0x12, 0x34, 0x56),
                            background,
                            &capabilities,
                        );
                        // Then
                        let expected = if !background && setrgbf {
                            vec![Output::Rgb(TtyCode::TTYC_SETRGBF, 0x12, 0x34, 0x56)]
                        } else if setrgbb {
                            vec![Output::Rgb(TtyCode::TTYC_SETRGBB, 0x12, 0x34, 0x56)]
                        } else {
                            Vec::new()
                        };
                        assert_eq!(
                            recorder.outputs, expected,
                            "setrgbf={setrgbf}, setrgbb={setrgbb}, background={background}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_colour_fits_every_terminal() {
        let palette = sample_palette();
        let themes = sample_theme_colours();
        for capabilities in capability_sets() {
            for colour in sample_colours() {
                for current in current_cells() {
                    for input in [
                        cell(colour, Colour::Default, Colour::Default),
                        cell(Colour::Default, colour, Colour::Default),
                        cell(Colour::Default, Colour::Default, colour),
                    ] {
                        let (selected, _) = run(input, current, Some(&palette), Some(themes), &capabilities);
                        let case = || format!("{colour:?} with {capabilities:?}");
                        for chosen in [selected.foreground, selected.background, selected.underline_colour] {
                            assert!(!matches!(chosen, Colour::Theme(_) | Colour::Unset), "{}", case());
                        }
                        for chosen in [selected.foreground, selected.background] {
                            let fits = match chosen {
                                Colour::Rgb(..) => capabilities.has_rgb_colours,
                                Colour::Palette(_) => capabilities.count >= 256,
                                Colour::Bright(_) => capabilities.count >= 16,
                                _ => true,
                            };
                            assert!(fits, "{chosen:?}: {}", case());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn unset_draws_and_caches_as_default() {
        let palette = sample_palette();
        let themes = sample_theme_colours();
        for capabilities in capability_sets() {
            for current in current_cells() {
                for position in 0..3 {
                    let with = |colour: Colour| {
                        let mut colours = [Colour::Default; 3];
                        colours[position] = colour;
                        run(
                            cell(colours[0], colours[1], colours[2]),
                            current,
                            Some(&palette),
                            Some(themes),
                            &capabilities,
                        )
                    };
                    let colours = |cell: &Cell| (cell.foreground, cell.background, cell.underline_colour);
                    let (unset_selected, unset_output) = with(Colour::Unset);
                    let (default_selected, default_output) = with(Colour::Default);
                    assert_eq!(colours(&unset_selected), colours(&default_selected));
                    assert_eq!(unset_output.outputs, default_output.outputs);
                    assert_eq!(colours(&unset_output.cell), colours(&default_output.cell));
                }
            }
        }
    }

    #[test]
    fn foreground_bright_to_basic_resets_with_any_background() {
        for background in [Colour::Basic(AnsiColour::Blue), Colour::Palette(100), Colour::Rgb(1, 2, 3)] {
            let mut recorder = Recorder {
                cell: cell(Colour::Bright(AnsiColour::Red), background, Colour::Default),
                outputs: Vec::new(),
            };
            write_foreground(&mut recorder, Colour::Basic(AnsiColour::Green), &FULL);
            assert_eq!(
                recorder.outputs,
                vec![Output::Reset, Output::Number(TtyCode::TTYC_SETAF, 2)],
                "background={background:?}"
            );
            assert_eq!(
                recorder
                    .cell
                    .foreground,
                Colour::Basic(AnsiColour::Green)
            );
            assert_eq!(
                recorder
                    .cell
                    .background,
                Colour::Default
            );
        }
    }

    #[test]
    fn foreground_palette_or_rgb_to_basic_preserves_a_basic_background() {
        for foreground in [Colour::Palette(100), Colour::Rgb(1, 2, 3)] {
            let mut recorder = Recorder {
                cell: cell(foreground, Colour::Basic(AnsiColour::Blue), Colour::Default),
                outputs: Vec::new(),
            };
            write_foreground(&mut recorder, Colour::Basic(AnsiColour::Green), &FULL);
            assert_eq!(
                recorder.outputs,
                vec![Output::Number(TtyCode::TTYC_SETAF, 2)],
                "foreground={foreground:?}"
            );
            assert_eq!(
                recorder
                    .cell
                    .foreground,
                Colour::Basic(AnsiColour::Green)
            );
            assert_eq!(
                recorder
                    .cell
                    .background,
                Colour::Basic(AnsiColour::Blue)
            );
        }
    }

    #[test]
    fn foreground_bright_to_bright_does_not_reset() {
        let mut recorder = Recorder {
            cell: cell(Colour::Bright(AnsiColour::Red), Colour::Basic(AnsiColour::Blue), Colour::Default),
            outputs: Vec::new(),
        };
        write_foreground(&mut recorder, Colour::Bright(AnsiColour::Green), &FULL);
        assert_eq!(recorder.outputs, vec![Output::Sgr(92)]);
        assert_eq!(
            recorder
                .cell
                .foreground,
            Colour::Bright(AnsiColour::Green)
        );
        assert_eq!(
            recorder
                .cell
                .background,
            Colour::Basic(AnsiColour::Blue)
        );
    }
}
