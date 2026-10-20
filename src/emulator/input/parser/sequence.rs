//! ESC and CSI command lookup, mirroring tmux `input.c` command tables and comparison.

/// An ESC sequence tmux acts on (tmux `enum input_esc_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::emulator::input::parser) enum EscCommand {
    /// Fill the screen with `E`.
    Decaln,
    /// Application keypad.
    Deckpam,
    /// Numeric keypad.
    Deckpnm,
    /// Restore the cursor saved by DECSC.
    Decrc,
    /// Save the cursor, its attributes and origin mode.
    Decsc,
    /// Set a tab stop.
    Hts,
    /// Index: line feed.
    Ind,
    /// Next line.
    Nel,
    /// Reverse index.
    Ri,
    /// Full reset.
    Ris,
    /// G0 is ASCII.
    Scsg0Off,
    /// G0 is DEC line drawing.
    Scsg0On,
    /// G1 is ASCII.
    Scsg1Off,
    /// G1 is DEC line drawing.
    Scsg1On,
    /// String terminator with nothing to terminate.
    St,
}

/// A CSI sequence tmux acts on (tmux `enum input_csi_type`), by its VT name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::emulator::input::parser) enum CsiCommand {
    Cbt,
    Cnl,
    Cpl,
    Cub,
    Cud,
    Cuf,
    Cup,
    Cuu,
    Da,
    DaTwo,
    Dch,
    Decscusr,
    Decstbm,
    Dl,
    Dsr,
    DsrPrivate,
    Ech,
    Ed,
    El,
    Hpa,
    Ich,
    Il,
    ModOff,
    ModSet,
    Query,
    QueryPrivate,
    Rcp,
    Rep,
    Rm,
    RmPrivate,
    Scp,
    Sd,
    Sgr,
    Sm,
    SmGraphics,
    SmPrivate,
    Su,
    Tbc,
    Vpa,
    Winops,
    Xda,
}

/// One immutable dispatch row, borrowing static intermediates and holding a command value.
/// Mirrors tmux `struct input_table_entry`; rows sort by final byte then intermediate bytes.
pub(in crate::emulator::input::parser) struct DispatchEntry<Command> {
    final_byte: u8,
    intermediates: &'static [u8],
    command: Command,
}

/// Constructs a static lookup row; callers keep rows sorted by final byte and intermediates.
const fn dispatch<Command>(
    final_byte: u8,
    intermediates: &'static [u8],
    command: Command,
) -> DispatchEntry<Command> {
    DispatchEntry {
        final_byte,
        intermediates,
        command,
    }
}

/// Finds an exact command, or `None` for an unknown final-byte/intermediate pair.
/// Port of tmux's `bsearch` with `input_table_compare()`: the table must be sorted
/// by final byte, then by intermediates in `strcmp` order, which is byte-slice order.
pub(in crate::emulator::input::parser) fn dispatch_lookup<Command: Copy>(
    table: &[DispatchEntry<Command>],
    final_byte: u8,
    intermediates: &[u8],
) -> Option<Command> {
    table
        .binary_search_by(|entry| {
            entry
                .final_byte
                .cmp(&final_byte)
                .then_with(|| {
                    entry
                        .intermediates
                        .cmp(intermediates)
                })
        })
        .ok()
        .map(|index| table[index].command)
}

/// tmux `input_esc_table`, row for row.
pub(in crate::emulator::input::parser) static ESC_TABLE: [DispatchEntry<EscCommand>; 15] = {
    use EscCommand::{
        Decaln, Deckpam, Deckpnm, Decrc, Decsc, Hts, Ind, Nel, Ri, Ris, Scsg0Off, Scsg0On, Scsg1Off, Scsg1On, St,
    };
    [
        dispatch(b'0', b"(", Scsg0On),
        dispatch(b'0', b")", Scsg1On),
        dispatch(b'7', b"", Decsc),
        dispatch(b'8', b"", Decrc),
        dispatch(b'8', b"#", Decaln),
        dispatch(b'=', b"", Deckpam),
        dispatch(b'>', b"", Deckpnm),
        dispatch(b'B', b"(", Scsg0Off),
        dispatch(b'B', b")", Scsg1Off),
        dispatch(b'D', b"", Ind),
        dispatch(b'E', b"", Nel),
        dispatch(b'H', b"", Hts),
        dispatch(b'M', b"", Ri),
        dispatch(b'\\', b"", St),
        dispatch(b'c', b"", Ris),
    ]
};
/// tmux `input_csi_table`, row for row.
pub(in crate::emulator::input::parser) static CSI_TABLE: [DispatchEntry<CsiCommand>; 43] = {
    use CsiCommand::{
        Cbt, Cnl, Cpl, Cub, Cud, Cuf, Cup, Cuu, Da, DaTwo, Dch, Decscusr, Decstbm, Dl, Dsr, DsrPrivate, Ech, Ed,
        El, Hpa, Ich, Il, ModOff, ModSet, Query, QueryPrivate, Rcp, Rep, Rm, RmPrivate, Scp, Sd, Sgr, Sm,
        SmGraphics, SmPrivate, Su, Tbc, Vpa, Winops, Xda,
    };
    [
        dispatch(b'@', b"", Ich),
        dispatch(b'A', b"", Cuu),
        dispatch(b'B', b"", Cud),
        dispatch(b'C', b"", Cuf),
        dispatch(b'D', b"", Cub),
        dispatch(b'E', b"", Cnl),
        dispatch(b'F', b"", Cpl),
        dispatch(b'G', b"", Hpa),
        dispatch(b'H', b"", Cup),
        dispatch(b'J', b"", Ed),
        dispatch(b'K', b"", El),
        dispatch(b'L', b"", Il),
        dispatch(b'M', b"", Dl),
        dispatch(b'P', b"", Dch),
        dispatch(b'S', b"", Su),
        dispatch(b'S', b"?", SmGraphics),
        dispatch(b'T', b"", Sd),
        dispatch(b'X', b"", Ech),
        dispatch(b'Z', b"", Cbt),
        dispatch(b'`', b"", Hpa),
        dispatch(b'b', b"", Rep),
        dispatch(b'c', b"", Da),
        dispatch(b'c', b">", DaTwo),
        dispatch(b'd', b"", Vpa),
        dispatch(b'f', b"", Cup),
        dispatch(b'g', b"", Tbc),
        dispatch(b'h', b"", Sm),
        dispatch(b'h', b"?", SmPrivate),
        dispatch(b'l', b"", Rm),
        dispatch(b'l', b"?", RmPrivate),
        dispatch(b'm', b"", Sgr),
        dispatch(b'm', b">", ModSet),
        dispatch(b'n', b"", Dsr),
        dispatch(b'n', b">", ModOff),
        dispatch(b'n', b"?", DsrPrivate),
        dispatch(b'p', b"$", Query),
        dispatch(b'p', b"?$", QueryPrivate),
        dispatch(b'q', b" ", Decscusr),
        dispatch(b'q', b">", Xda),
        dispatch(b'r', b"", Decstbm),
        dispatch(b's', b"", Scp),
        dispatch(b't', b"", Winops),
        dispatch(b'u', b"", Rcp),
    ]
};

#[cfg(test)]
mod tests {
    mod dispatch_selection {
        use super::super::{CSI_TABLE, CsiCommand, dispatch_lookup};

        /// Given equal final bytes, when intermediates differ, then dispatch selects only an exact row.
        #[test]
        fn intermediates_distinguish_commands_with_the_same_final_byte() {
            // Given
            let cases = [(b"".as_slice(), Some(CsiCommand::Da)), (b">", Some(CsiCommand::DaTwo)), (b"?", None)];

            for (intermediates, expected) in cases {
                // When
                let command = dispatch_lookup(&CSI_TABLE, b'c', intermediates);

                // Then
                assert_eq!(command, expected, "wrong dispatch for intermediates {intermediates:?}");
            }
        }
    }
}
