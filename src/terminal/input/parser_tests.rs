#[cfg(test)]
mod tests {
    mod sgr_and_replies {
        use crate::terminal::colour::Colour;
        use crate::terminal::grid::CellAttributes;
        use crate::terminal::input::test_support::ReplyFixture;

        /// Given split SGR colours and underline styles, when completed, then printed cells retain them and replies drain.
        #[test]
        fn split_sgr_updates_cells_and_replies_are_taken_once() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"\x1b[38;2;12;34");

            // When
            fixture.parse(b";56;48:5:42;4:3mX\x1b[6n");

            // Then
            let cell = fixture.screen.grid().view_cell(0, 0);
            assert_eq!(cell.foreground, Colour::Rgb(12, 34, 56), "split RGB changed");
            assert_eq!(cell.background, Colour::Palette(42), "colon palette changed");
            assert!(cell.attributes.contains(CellAttributes::CURLY_UNDERSCORE), "underline style changed");
            assert_eq!(fixture.replies(), b"\x1b[1;2R", "cursor reply changed");
            assert!(fixture.replies().is_empty(), "reply was not drained");
            fixture.free();
        }
    }

    mod screen_state {
        use crate::geometry::Point;
        use crate::terminal::input::test_support::ReplyFixture;
        use crate::terminal::screen::{CursorStyle, ScreenMode};

        /// Given either OSC terminator, when progress states arrive split, then unknown states leave the bar intact.
        #[test]
        fn progress_states_keep_percentages_and_ignore_unknown_numbers() {
            use crate::terminal::screen::ProgressBarState as State;

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for end in [b"\x07".as_slice(), b"\x1B\\"] {
                let mut fixture = ReplyFixture::new();
                for (payload, state, percentage) in [
                    ("1;37", State::PROGRESS_BAR_NORMAL, 37),
                    ("2;81", State::PROGRESS_BAR_ERROR, 81),
                    ("3;99", State::PROGRESS_BAR_INDETERMINATE, 81),
                    ("4", State::PROGRESS_BAR_PAUSED, 81),
                    ("0;12", State::PROGRESS_BAR_HIDDEN, 12),
                    ("1;100", State::PROGRESS_BAR_NORMAL, 100),
                    ("5;40", State::PROGRESS_BAR_NORMAL, 100),
                    ("4294967295;40", State::PROGRESS_BAR_NORMAL, 100),
                    ("-1;40", State::PROGRESS_BAR_NORMAL, 100),
                    ("1;101", State::PROGRESS_BAR_NORMAL, 100),
                ] {
                    for byte in format!("\x1B]9;4;{payload}").bytes().chain(end.iter().copied()) {
                        fixture.parse(&[byte]);
                    }
                    let progress = fixture.screen.progress_bar();
                    assert!(progress.state == state, "state for {payload}");
                    assert_eq!(progress.progress, percentage, "percentage for {payload}");
                }
                fixture.free();
            }
        }

        /// Given custom tab stops, when moving and clearing them, then both directions use the remaining stops.
        #[test]
        fn tabs_follow_set_and_clear_sequences() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"\x1B[3g\x1B[1;5H\x1BH\x1B[1;10H\x1BH\x1B[H");

            // When / Then
            for (bytes, column) in [
                (b"\t".as_slice(), 4),
                (b"\t", 9),
                (b"\x1B[Z", 4),
                (b"\x1B[Z", 0),
                (b"\x1B[1;5H\x1B[0g\x1B[H\t", 9),
                (b"\x1B[3g\x1B[H\t", 79),
                (b"\x1B[Z", 0),
            ] {
                fixture.parse(bytes);
                assert_eq!(fixture.screen.cursor(), Point { x: column, y: 0 }, "{bytes:?}");
            }
            assert!(!fixture.screen.tab_stops().contains(4), "cleared stop survived");
            assert!(!fixture.screen.tab_stops().contains(9), "clear-all left a stop");
            fixture.free();
        }

        /// Given an explicit blinking override, when DECSCUSR changes shape, then only blinking changes and zero clears the override.
        #[test]
        fn cursor_styles_preserve_other_modes_and_default_clears_override() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"\x1B[4h\x1B[?12h");

            // When / Then
            for (number, shape, blinking) in [
                (1, CursorStyle::Block, true),
                (2, CursorStyle::Block, false),
                (3, CursorStyle::Underline, true),
                (4, CursorStyle::Underline, false),
                (5, CursorStyle::Bar, true),
                (6, CursorStyle::Bar, false),
                (7, CursorStyle::Bar, false),
                (0, CursorStyle::Default, false),
            ] {
                fixture.parse(format!("\x1B[{number} ").as_bytes());
                fixture.parse(b"q");
                let screen = &fixture.screen;
                assert_eq!(screen.cursor_style(), shape, "style {number}");
                assert_eq!(screen.mode().contains(ScreenMode::CURSOR_BLINKING), blinking, "style {number}");
                assert_eq!(screen.mode().contains(ScreenMode::CURSOR_BLINKING_SET), number != 0, "style {number}");
                assert!(screen.mode().contains(ScreenMode::INSERT), "style {number} cleared insert mode");
            }
            fixture.free();
        }

        /// Given a cursor saved inside an origin-relative region, when restored, then both its point and origin mode return.
        #[test]
        fn saved_cursor_restores_origin_and_absolute_reply_coordinates() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"\x1B[3;10r\x1B[?6h\x1B[2;5H\x1B7");

            // When
            fixture.parse(b"\x1B[?6l\x1B[H\x1B8\x1B[6n");

            // Then
            assert_eq!(fixture.screen.cursor(), Point { x: 4, y: 3 }, "saved point was not restored");
            assert_eq!(fixture.screen.scroll_region(), (2, 9), "restore changed the scroll region");
            assert!(fixture.screen.mode().contains(ScreenMode::ORIGIN), "origin mode was not restored");
            assert_eq!(fixture.replies(), b"\x1B[4;5R", "DSR coordinates changed");
            fixture.free();
        }
    }

    mod sequence_parsers {
        //! Edge tables and full-corpus digests frozen from the replaced C-shaped
        //! parsers on Linux x86_64 GNU. Corpus order and output framing are part
        //! of each digest; hostile inputs also exercise the integrated parser.

        use crate::terminal::colour::Colour;
        use crate::terminal::grid::{Cell, CellAttributes};

        use crate::terminal::input::clipboard::parse_osc_52;
        use crate::terminal::input::colours::{parse_osc_4, parse_osc_104, parse_palette_index};
        use crate::terminal::input::osc::{
            HyperlinkRequest, ProgressRequest, osc_133_exit_status, osc_133_is_secondary_prompt, parse_osc_8,
            parse_osc_9,
        };
        use crate::terminal::input::sgr::apply_sgr_sub_parameters;
        use crate::terminal::input::test_support::ReplyFixture;

        /// Newline-delimited Debug outputs retain every result in the frozen corpus.
        struct CorpusDigest {
            hash: u64,
            cases: usize,
        }

        impl CorpusDigest {
            fn new() -> Self {
                Self {
                    hash: 0xcbf2_9ce4_8422_2325,
                    cases: 0,
                }
            }

            fn record(&mut self, output: impl std::fmt::Debug) {
                for byte in format!("{output:?}\n").bytes() {
                    // FNV-1a multiplication is modular by definition.
                    self.hash = (self.hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
                }
                self.cases += 1;
            }

            fn assert_frozen(self, cases: usize, hash: u64) {
                assert_eq!((self.cases, self.hash), (cases, hash), "frozen C oracle corpus");
            }
        }

        /// Calls `visit` with every sequence of up to `max_length` indexes
        /// below `count`, the empty one included.
        fn each_sequence(count: usize, max_length: usize, visit: &mut impl FnMut(&[usize])) {
            fn extend(
                count: usize,
                remaining: usize,
                prefix: &mut Vec<usize>,
                visit: &mut impl FnMut(&[usize]),
            ) {
                visit(prefix);
                if remaining == 0 {
                    return;
                }
                for index in 0..count {
                    prefix.push(index);
                    extend(count, remaining - 1, prefix, visit);
                    prefix.pop();
                }
            }
            extend(count, max_length, &mut Vec::new(), visit);
        }

        /// Every string of up to `max_length` bytes from `alphabet`.
        fn each_string(alphabet: &[u8], max_length: usize, visit: &mut impl FnMut(&[u8])) {
            each_sequence(alphabet.len(), max_length, &mut |indexes| {
                let text: Vec<u8> = indexes
                    .iter()
                    .map(|&index| alphabet[index])
                    .collect();
                visit(&text);
            });
        }

        /// Every concatenation of up to `max_length` tokens.
        fn each_concatenation(tokens: &[&[u8]], max_length: usize, visit: &mut impl FnMut(&[u8])) {
            each_sequence(tokens.len(), max_length, &mut |indexes| {
                let text: Vec<u8> = indexes
                    .iter()
                    .flat_map(|&index| tokens[index])
                    .copied()
                    .collect();
                visit(&text);
            });
        }

        /// Given palette indexes, when parsed, then values and consumed lengths match C `strtol`.
        #[test]
        fn palette_index_keeps_frozen_strtol_results() {
            // Given: no conversion, signs, C whitespace, range limits and overflow.
            let cases: &[(&[u8], Option<u8>, usize)] = &[
                (b"", Some(0), 0),
                (b" ", Some(0), 0),
                (b"+", Some(0), 0),
                (b"-", Some(0), 0),
                (b"x", Some(0), 0),
                (b";", Some(0), 0),
                (b"0", Some(0), 1),
                (b"-0", Some(0), 2),
                (b"+5;", Some(5), 2),
                (b" 2x", Some(2), 2),
                (b"\t\x0b5;", Some(5), 3),
                (b"255", Some(255), 3),
                (b"256", None, 3),
                (b"-1", None, 2),
                (b"-256", None, 4),
                (b"0000000000000000000000000255", Some(255), 28),
                (b"99999999999999999999999", None, 23),
                (b"-99999999999999999999999", None, 24),
                (b"4294967297", None, 10),
                (b"\xa05", Some(0), 0),
                (b" \x0c\r\n+7;", Some(7), 6),
            ];
            for &(bytes, expected, consumed) in cases {
                // When / Then
                let (index, rest) = parse_palette_index(bytes);
                assert_eq!((index, bytes.len() - rest.len()), (expected, consumed), "{bytes:?}");
            }

            let mut digest = CorpusDigest::new();
            let mut record = |bytes: &[u8]| {
                let (index, rest) = parse_palette_index(bytes);
                digest.record((index, bytes.len() - rest.len()));
            };
            each_string(b" \t\x0b+-01259;x", 5, &mut record);
            for bytes in [
                &b"255"[..],
                b"256",
                b"-0",
                b"-256",
                b"0000000000000000000000000255",
                b"99999999999999999999999",
                b"-99999999999999999999999",
                b"4294967297",
                b"\xa05",
                b" \x0c\r\n+7;",
            ] {
                record(bytes);
            }
            digest.assert_frozen(271_463, 0x0b83_2a9a_b5ca_5181);
        }

        /// Given palette lists, when parsed, then empty fields and malformed tails retain the C results.
        #[test]
        fn osc_4_and_104_lists_keep_frozen_c_results() {
            type PaletteColourCase = (&'static [u8], &'static [(u8, &'static [u8])], bool);
            // Given: each list keeps its valid prefix before the first malformed entry.
            let osc_4_cases: &[PaletteColourCase] = &[
                (b"", &[], false),
                (b";", &[(0, b"")], false),
                (b";;", &[(0, b"")], false),
                (b"0", &[], true),
                (b"0;", &[(0, b"")], false),
                (b"0;?", &[(0, b"?")], false),
                (b"0;red;", &[(0, b"red")], false),
                (b"255;red", &[(255, b"red")], false),
                (b"256;red", &[], true),
                (b"-1;red", &[], true),
                (b"-0;red", &[(0, b"red")], false),
                (b" 2;red", &[(2, b"red")], false),
                (b"+3;?", &[(3, b"?")], false),
                (b"x;red", &[], true),
                (b"99999999999;red", &[], true),
                (b"0;red;1;?", &[(0, b"red"), (1, b"?")], false),
                (b"0;red;256;?", &[(0, b"red")], true),
                (b"0;red;1", &[(0, b"red")], true),
                (b"0;;1;", &[(0, b""), (1, b"")], false),
                (b"0;;", &[(0, b"")], false),
                (b"0;1;255;", &[(0, b"1"), (255, b"")], false),
                (b"0;1;256", &[(0, b"1")], true),
                (b"0;1;x", &[(0, b"1")], true),
                (b"0;1;;", &[(0, b"1"), (0, b"")], false),
                (b"0x", &[], true),
                (b"0; ", &[(0, b" ")], false),
            ];
            for &(payload, items, malformed) in osc_4_cases {
                // When / Then
                let actual = parse_osc_4(payload);
                assert_eq!(
                    (
                        actual
                            .items
                            .as_slice(),
                        actual.malformed
                    ),
                    (items, malformed),
                    "OSC 4 {payload:?}"
                );
            }
            let osc_104_cases: &[(&[u8], &[u8], bool)] = &[
                (b"", &[], false),
                (b";", &[0], false),
                (b";;", &[0, 0], false),
                (b"0", &[0], false),
                (b"0;", &[0], false),
                (b"0;?", &[0], true),
                (b"0;red;", &[0], true),
                (b"255;red", &[255], true),
                (b"256;red", &[], true),
                (b"-1;red", &[], true),
                (b"-0;red", &[0], true),
                (b" 2;red", &[2], true),
                (b"+3;?", &[3], true),
                (b"x;red", &[], true),
                (b"99999999999;red", &[], true),
                (b"0;red;1;?", &[0], true),
                (b"0;red;256;?", &[0], true),
                (b"0;red;1", &[0], true),
                (b"0;;1;", &[0, 0, 1], false),
                (b"0;;", &[0, 0], false),
                (b"0;1;255;", &[0, 1, 255], false),
                (b"0;1;256", &[0, 1], true),
                (b"0;1;x", &[0, 1], true),
                (b"0;1;;", &[0, 1, 0], false),
                (b"0x", &[], true),
                (b"0; ", &[0], true),
            ];
            for &(payload, items, malformed) in osc_104_cases {
                let actual = parse_osc_104(payload);
                assert_eq!(
                    (
                        actual
                            .items
                            .as_slice(),
                        actual.malformed
                    ),
                    (items, malformed),
                    "OSC 104 {payload:?}"
                );
            }

            let tokens: [&[u8]; 12] =
                [b";", b"0", b"1", b"255", b"256", b"-1", b" 2", b"+3", b"?", b"red", b"x", b"99999999999"];
            let mut digest_4 = CorpusDigest::new();
            let mut digest_104 = CorpusDigest::new();
            each_concatenation(&tokens, 5, &mut |payload| {
                let list_4 = parse_osc_4(payload);
                let list_104 = parse_osc_104(payload);
                digest_4.record((&list_4.items, list_4.malformed));
                digest_104.record((&list_104.items, list_104.malformed));
            });
            digest_4.assert_frozen(271_453, 0x3dba_21e5_d5fb_cb8b);
            digest_104.assert_frozen(271_453, 0xbbc8_8f66_511f_4f3f);
        }

        /// Given hyperlink parameters, when parsed, then duplicate IDs and empty URIs retain the C results.
        #[test]
        fn osc_8_keeps_frozen_c_results() {
            use HyperlinkRequest::{End, Start};

            // Given
            let cases: &[(&[u8], Option<HyperlinkRequest<'_>>)] = &[
                (b"", None),
                (b"id=a", None),
                (b";", Some(End)),
                (
                    b";u",
                    Some(Start {
                        id: None,
                        uri: b"u",
                    }),
                ),
                (
                    b"id=;u",
                    Some(Start {
                        id: None,
                        uri: b"u",
                    }),
                ),
                (
                    b"id=a;u",
                    Some(Start {
                        id: Some(b"a"),
                        uri: b"u",
                    }),
                ),
                (b"id=a;", Some(End)),
                (
                    b"id=bc;u;v",
                    Some(Start {
                        id: Some(b"bc"),
                        uri: b"u;v",
                    }),
                ),
                (
                    b"k:id=a;u",
                    Some(Start {
                        id: Some(b"a"),
                        uri: b"u",
                    }),
                ),
                (
                    b":id=a::k;u",
                    Some(Start {
                        id: Some(b"a"),
                        uri: b"u",
                    }),
                ),
                (b"id=a:id=bc;u", None),
                (b"id=a:id=a;", None),
                (
                    b"id=:id=a;u",
                    Some(Start {
                        id: Some(b"a"),
                        uri: b"u",
                    }),
                ),
                (
                    b"id=a:id=;u",
                    Some(Start {
                        id: Some(b"a"),
                        uri: b"u",
                    }),
                ),
                (
                    b"id=:id=;u",
                    Some(Start {
                        id: None,
                        uri: b"u",
                    }),
                ),
                (
                    b"kid=a;u",
                    Some(Start {
                        id: None,
                        uri: b"u",
                    }),
                ),
                (
                    b"id=a;id=bc",
                    Some(Start {
                        id: Some(b"a"),
                        uri: b"id=bc",
                    }),
                ),
                (
                    b"k;u:v",
                    Some(Start {
                        id: None,
                        uri: b"u:v",
                    }),
                ),
            ];
            for (payload, expected) in cases {
                // When / Then
                assert_eq!(&parse_osc_8(payload), expected, "{payload:?}");
            }

            let tokens: [&[u8]; 7] = [b"id=", b"id=a", b"id=bc", b"k", b":", b";", b"u"];
            let mut digest = CorpusDigest::new();
            each_concatenation(&tokens, 7, &mut |payload| {
                let output = parse_osc_8(payload).map(|request| match request {
                    HyperlinkRequest::End => None,
                    HyperlinkRequest::Start {
                        id,
                        uri,
                    } => Some((id, uri)),
                });
                digest.record(output);
            });
            digest.assert_frozen(960_800, 0x143f_1a83_feab_00ad);
        }

        /// Given progress payloads, when parsed, then absent, malformed and bounded percentages retain C results.
        #[test]
        fn osc_9_keeps_frozen_c_results() {
            use ProgressRequest::{Ignored, Malformed, Set};
            use crate::terminal::screen::ProgressBarState as State;

            // Given
            let cases: &[(&[u8], ProgressRequest)] = &[
                (b"", Ignored),
                (b"x", Ignored),
                (b"4", Ignored),
                (b"4;", Ignored),
                (b"40", Ignored),
                (b"4x1", Ignored),
                (b"4;;", Malformed),
                (b"4;x", Malformed),
                (b"4;5", Malformed),
                (b"4;0", Set(State::PROGRESS_BAR_HIDDEN, -1)),
                (b"4;1;", Set(State::PROGRESS_BAR_NORMAL, -1)),
                (b"4;4", Set(State::PROGRESS_BAR_PAUSED, -1)),
                (b"4;10", Malformed),
                (b"4;1;0", Set(State::PROGRESS_BAR_NORMAL, 0)),
                (b"4;1;100", Set(State::PROGRESS_BAR_NORMAL, 100)),
                (b"4;1;101", Malformed),
                (b"4;4;99999999999999999999", Malformed),
                (b"4;1;0100", Set(State::PROGRESS_BAR_NORMAL, 100)),
                (b"4;1;00000", Set(State::PROGRESS_BAR_NORMAL, 0)),
                (b"4;1;-1", Malformed),
                (b"4;1;+1", Malformed),
                (b"4;1;1x", Malformed),
            ];
            for (payload, expected) in cases {
                // When / Then
                assert_eq!(&parse_osc_9(payload), expected, "{payload:?}");
            }

            let mut digest = CorpusDigest::new();
            let mut record = |payload: &[u8]| {
                // Keep the frozen numeric transcript independent of the Rust state representation.
                match parse_osc_9(payload) {
                    Set(state, progress) => digest.record(format_args!("Set({}, {progress})", state.osc_parameter())),
                    request => digest.record(request),
                }
            };
            each_string(b"4;0159x", 7, &mut record);
            for payload in [&b"4;1;100"[..], b"4;1;101", b"4;4;99999999999999999999", b"4;1;0100"] {
                record(payload);
            }
            digest.assert_frozen(960_804, 0xd7cf_80de_9112_c472);
        }

        /// Given shell-integration fields, when parsed, then exit status and first prompt-kind match C results.
        #[test]
        fn osc_133_keeps_frozen_c_results() {
            // Given: invalid numeric fields differ from absent or key=value fields.
            let exit_cases: &[(&[u8], i32)] = &[
                (b"D", 0),
                (b"D;", 0),
                (b"Dx1", 0),
                (b"D;;1", 0),
                (b"D;=1", 0),
                (b"D;x=1", 0),
                (b"D;0", 0),
                (b"D;255", 255),
                (b"D;256", 255),
                (b"D;99999999999999999999", 255),
                (b"D; +7;x=1", 7),
                (b"D;-0", 0),
                (b"D;-1", 255),
                (b"D;1x", 255),
                (b"D;1 ", 255),
                (b"D;x", 255),
                (b"D;1;2", 1),
                (b"D;01", 1),
            ];
            for &(payload, expected) in exit_cases {
                // When / Then
                assert_eq!(i32::from(osc_133_exit_status(payload)), expected, "{payload:?}");
            }
            let prompt_cases: &[(&[u8], bool)] = &[
                (b"P", false),
                (b"Pk=s", false),
                (b"P;k=s", true),
                (b"P;k=s;", true),
                (b"P;k=sx", false),
                (b"P;k=sx;k=s", false),
                (b"P;k=s;k=sx", true),
                (b"P;k=x;k=s", true),
                (b"P;x;k=s;x", true),
                (b"P;k=S", false),
                (b"P;k=", false),
                (b"P;;k=s", true),
                (b"P;k=s=", false),
                (b"P;k=s:", false),
            ];
            for &(payload, expected) in prompt_cases {
                assert_eq!(osc_133_is_secondary_prompt(payload), expected, "{payload:?}");
            }

            let mut exit_digest = CorpusDigest::new();
            each_string(b";=0125x ", 6, &mut |rest| {
                let payload = [b"D", rest].concat();
                exit_digest.record(osc_133_exit_status(&payload));
            });
            for payload in [&b"D;256"[..], b"D;99999999999999999999", b"D; +7;x=1", b"D;-0"] {
                exit_digest.record(osc_133_exit_status(payload));
            }
            let mut prompt_digest = CorpusDigest::new();
            each_string(b";k=sx", 8, &mut |rest| {
                let payload = [b"P", rest].concat();
                prompt_digest.record(osc_133_is_secondary_prompt(&payload));
            });
            exit_digest.assert_frozen(299_597, 0x9741_c45f_7be6_58fa);
            prompt_digest.assert_frozen(488_281, 0x50e2_5f5b_2300_2144);
        }

        /// Given clipboard selections, when parsed, then order, deduplication and NUL padding retain C results.
        #[test]
        fn osc_52_keeps_frozen_c_results() {
            type ClipboardCase = (&'static [u8], Option<(&'static [u8], &'static [u8])>);
            // Given: the expected selection bytes are followed by zero padding.
            let cases: &[ClipboardCase] = &[
                (b"", None),
                (b"c", None),
                (b"c;", None),
                (b";?", Some((b"", b"?"))),
                (b"c;?", Some((b"c", b"?"))),
                (b"cp;Q", Some((b"cp", b"Q"))),
                (b"ccpc;?", Some((b"cp", b"?"))),
                (b"8x;?", Some((b"", b"?"))),
                (b"xpc;?", Some((b"pc", b"?"))),
                (b"c;Q;?", Some((b"c", b"Q;?"))),
                (b"s70;Q", Some((b"s70", b"Q"))),
                (b"cpqs01234567cpqs01234567x;?", Some((b"cpqs01234567", b"?"))),
            ];
            for &(payload, expected) in cases {
                // When
                let actual = parse_osc_52(payload).map(|request| (request.selections, request.data));
                let expected = expected.map(|(names, data)| {
                    let mut selections = [0; 13];
                    selections[..names.len()].copy_from_slice(names);
                    (selections, data)
                });
                // Then
                assert_eq!(actual, expected, "{payload:?}");
            }

            let mut digest = CorpusDigest::new();
            each_string(b"cps078;?Q", 6, &mut |payload| {
                let output = parse_osc_52(payload).map(|request| (request.selections, request.data));
                digest.record(output);
            });
            let every = b"cpqs01234567cpqs01234567x;?";
            digest.record(parse_osc_52(every).map(|request| (request.selections, request.data)));
            digest.assert_frozen(597_872, 0xbd29_680d_a157_7b86);
        }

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

        #[test]
        fn hostile_parameters_keep_c_results_without_panicking() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            let cursor = |fixture: &ReplyFixture| {
                let point = fixture
                    .screen
                    .cursor();
                (point.x, point.y)
            };

            // Counts up to INT_MAX move as far as the screen allows.
            fixture.parse(b"\x1B[12;40H\x1B[2147483647A");
            assert_eq!(cursor(&fixture), (39, 0));
            fixture.parse(b"\x1B[2147483647B\x1B[2147483647C");
            assert_eq!(cursor(&fixture), (79, 23));
            fixture.parse(b"\x1B[2147483647D\x1B[2147483647;2147483647H");
            assert_eq!(cursor(&fixture), (79, 23));
            fixture.parse(b"\x1B[1;40H\x1B[2147483647Z");
            assert_eq!(cursor(&fixture), (0, 0));

            // A number past INT_MAX drops the whole sequence.
            fixture.parse(b"\x1B[5;5H\x1B[2147483648A\x1B[99999999999999999999B");
            assert_eq!(cursor(&fixture), (4, 4));

            // REP stops at the right edge rather than wrapping.
            fixture.parse(b"\x1B[1;1Hx\x1B[2147483647b");
            let character = |fixture: &ReplyFixture, x, y| {
                let cell = fixture
                    .screen
                    .grid()
                    .cell(x, y);
                cell.character
                    .as_bytes()
                    .to_vec()
            };
            assert_eq!(character(&fixture, 79, 0), b"x");
            assert_eq!(character(&fixture, 0, 1), b" ");

            // A scroll region past the screen is refused.
            fixture.parse(b"\x1B[2147483647;2147483647r");
            assert_eq!(
                fixture
                    .screen
                    .scroll_region(),
                (0, 23)
            );

            // Extended colours out of range: RGB leaves the colour (and, as
            // in tmux, its components are then read as attributes: 7 is
            // reverse), a palette index resets it.
            fixture.parse(b"\x1B[2;1H\x1B[38;5;1m\x1B[38;2;2147483647;7;7mA");
            fixture.parse(b"\x1B[48;5;2m\x1B[48:5:2147483647mB\x1B[0m");
            let colours = |fixture: &ReplyFixture, x| {
                let cell = fixture
                    .screen
                    .grid()
                    .cell(x, 1);
                (cell.foreground, cell.background)
            };
            assert_eq!(colours(&fixture, 0), (Colour::Palette(1), Colour::Default));
            assert_eq!(colours(&fixture, 1), (Colour::Palette(1), Colour::Default));

            // Every parameter slot at INT_MAX, for sequences that loop over them.
            let mut full = b"\x1B[".to_vec();
            full.extend(std::iter::repeat_n(&b"2147483647;"[..], 22).flatten());
            full.extend_from_slice(b"2147483647");
            for final_byte in *b"mthl" {
                let mut sequence = full.clone();
                sequence.push(final_byte);
                fixture.parse(&sequence);
            }
            fixture.parse(b"\x1B[?2147483647$p\x1B[24;80H\x1B[6n");
            assert_eq!(fixture.replies(), b"\x1B[?2147483647;0$y\x1B[24;80R".to_vec());

            // tmux reads the OSC number into a u_int, so 4294967308 is OSC 12.
            fixture.parse(b"\x1B]4294967308;blue\x07");
            assert_eq!(
                fixture
                    .screen
                    .cursor_colour(),
                Colour::parse_x11(b"blue").expect("blue is an X11 colour")
            );

            // An overlong percentage is malformed; an overlong exit status is 255.
            fixture.parse(b"\x1B]9;4;1;99999999999999999999\x07");
            assert_eq!(
                fixture
                    .screen
                    .progress_bar()
                    .state,
                crate::terminal::screen::ProgressBarState::PROGRESS_BAR_HIDDEN
            );
            fixture.parse(b"\x1B[3;1H\x1B]133;D;99999999999999999999\x07");
            let marks = fixture
                .screen
                .grid()
                .line(2)
                .marks();
            assert_eq!(marks.exit_status, 255);

            fixture.free();
        }
    }
}
