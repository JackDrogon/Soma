use bstr::BString;
use soma_kernel::client_flags::ClientFlags;
use soma_platform::log::log_bytes::LogBytes;

use crate::term::{TermCaps, TermFlags};

bitflags::bitflags! {
    /// Terminal features indexed by the fixed tmux feature table order.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct TerminalFeatures: i32 {
        /// Includes all 23 features in the fixed tmux terminal-feature table.
        const ALL = (1 << 23) - 1;
    }
}

/// A terminal feature: the capabilities and flags a terminal gains when it is
/// known to support the feature (tmux `struct tty_feature`).
pub(super) struct TermFeature {
    name: &'static str,
    /// `terminal-overrides` style entries applied with the feature.
    capabilities: &'static [&'static str],
    flags: TermFlags,
}

impl TermFeature {
    /// The canonical name used in feature lists and application logs.
    pub(super) fn name(&self) -> &'static str {
        self.name
    }

    /// The terminal overrides supplied by this feature.
    pub(super) fn capabilities(&self) -> &'static [&'static str] {
        self.capabilities
    }

    /// The terminal flags enabled along with the feature's capabilities.
    pub(super) fn flags(&self) -> TermFlags {
        self.flags
    }
}

// The 256-colour `setaf`/`setab` that both the `256` and `RGB` features add.
const SETAB_256: &str = "setab=\\E[%?%p1%{8}%<%t4%p1%d%e%p1%{16}%<%t10%p1%{8}%-%d%e48;5;%p1%d%;m";
const SETAF_256: &str = "setaf=\\E[%?%p1%{8}%<%t3%p1%d%e%p1%{16}%<%t9%p1%{8}%-%d%e38;5;%p1%d%;m";

/// Every function key removed, so the terminal's own keys are not used.
const IGNORE_FUNCTION_KEYS: [&str; 64] = [
    "kf0@", "kf1@", "kf2@", "kf3@", "kf4@", "kf5@", "kf6@", "kf7@", "kf8@", "kf9@", "kf10@", "kf11@", "kf12@",
    "kf13@", "kf14@", "kf15@", "kf16@", "kf17@", "kf18@", "kf19@", "kf20@", "kf21@", "kf22@", "kf23@", "kf24@",
    "kf25@", "kf26@", "kf27@", "kf28@", "kf29@", "kf30@", "kf31@", "kf32@", "kf33@", "kf34@", "kf35@", "kf36@",
    "kf37@", "kf38@", "kf39@", "kf40@", "kf41@", "kf42@", "kf43@", "kf44@", "kf45@", "kf46@", "kf47@", "kf48@",
    "kf49@", "kf50@", "kf51@", "kf52@", "kf53@", "kf54@", "kf55@", "kf56@", "kf57@", "kf58@", "kf59@", "kf60@",
    "kf61@", "kf62@", "kf63@",
];

/// Every feature. A feature set (client `term_features`, `applied_features`)
/// holds bit `i` for `TERM_FEATURES[i]`, so the order is part of that encoding.
pub(super) static TERM_FEATURES: [TermFeature; 23] = [
    TermFeature {
        name: "256",
        capabilities: &["AX", SETAB_256, SETAF_256],
        flags: TermFlags::COLOURS_256,
    },
    TermFeature {
        name: "appesc",
        capabilities: &["Enesc=\\E[?7727h", "Dsesc=\\E[?7727l"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "bpaste",
        capabilities: &["Enbp=\\E[?2004h", "Dsbp=\\E[?2004l"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "ccolour",
        capabilities: &["Cs=\\E]12;%p1%s\\a", "Cr=\\E]112\\a"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "clipboard",
        capabilities: &["Ms=\\E]52;%p1%s;%p2%s\\a"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "hyperlinks",
        capabilities: &["Hls=\\E]8;%?%p1%l%tid=%p1%s%;;%p2%s\\E\\\\"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "cstyle",
        capabilities: &["Ss=\\E[%p1%d q", "Se=\\E[2 q"],
        flags: TermFlags::NO_REPLACE,
    },
    TermFeature {
        name: "extkeys",
        capabilities: &["Eneks=\\E[>4;2m", "Dseks=\\E[>4m"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "focus",
        capabilities: &["Enfcs=\\E[?1004h", "Dsfcs=\\E[?1004l"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "ignorefkeys",
        capabilities: &IGNORE_FUNCTION_KEYS,
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "margins",
        capabilities: &["Enmg=\\E[?69h", "Dsmg=\\E[?69l", "Clmg=\\E[s", "Cmg=\\E[%i%p1%d;%p2%ds"],
        flags: TermFlags::DECSLRM,
    },
    TermFeature {
        name: "mouse",
        capabilities: &["kmous=\\E[M"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "osc7",
        capabilities: &["Swd=\\E]7;", "fsl=\\a"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "overline",
        capabilities: &["Smol=\\E[53m"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "progressbar",
        capabilities: &["Spb=\\E]9;4;%p1%d;%p2%d\\E\\\\"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "rectfill",
        capabilities: &["Rect"],
        flags: TermFlags::DECFRA,
    },
    TermFeature {
        name: "RGB",
        capabilities: &[
            "AX",
            "setrgbf=\\E[38;2;%p1%d;%p2%d;%p3%dm",
            "setrgbb=\\E[48;2;%p1%d;%p2%d;%p3%dm",
            SETAB_256,
            SETAF_256,
        ],
        flags: TermFlags::COLOURS_256.union(TermFlags::RGB_COLOURS),
    },
    TermFeature {
        name: "sixel",
        capabilities: &["Sxl"],
        flags: TermFlags::SIXEL,
    },
    TermFeature {
        name: "strikethrough",
        capabilities: &["smxx=\\E[9m"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "sync",
        capabilities: &["Sync=\\E[?2026%?%p1%{1}%-%tl%eh%;"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "title",
        capabilities: &["tsl=\\E]0;", "fsl=\\a"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: "usstyle",
        capabilities: &[
            "Smulx=\\E[4::%p1%dm",
            "Setulc=\\E[58::2::%p1%{65536}%/%d::%p1%{256}%/%{255}%&%d::%p1%{255}%&%d%;m",
            "Setulc1=\\E[58::5::%p1%dm",
            "ol=\\E[59m",
        ],
        flags: TermFlags::empty(),
    },
    // No capabilities: applying it marks the client as UTF-8.
    TermFeature {
        name: "utf8",
        capabilities: &[],
        flags: TermFlags::empty(),
    },
];

/// The bit for `TERM_FEATURES[index]` in a feature set.
#[inline]
pub(super) fn feature_bit(index: usize) -> TerminalFeatures {
    TerminalFeatures::from_bits_retain(1 << index)
}

/// Features a terminal is known to support, by the name it reports.
struct DefaultFeatures {
    name: &'static str,
    /// Oldest version with these features; 0 for every version.
    version: u32,
    features: &'static str,
}

static DEFAULT_FEATURES: [DefaultFeatures; 9] = [
    DefaultFeatures {
        name: "mintty",
        version: 0,
        features: "256,RGB,bpaste,clipboard,mouse,strikethrough,title,appesc,ccolour,cstyle,extkeys,margins,overline,usstyle",
    },
    DefaultFeatures {
        name: "tmux",
        version: 0,
        features: "256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus,overline,usstyle,hyperlinks,progressbar",
    },
    DefaultFeatures {
        name: "rxvt-unicode",
        version: 0,
        features: "256,bpaste,ccolour,cstyle,mouse,title,ignorefkeys",
    },
    DefaultFeatures {
        name: "iTerm2",
        version: 0,
        features: "256,RGB,bpaste,clipboard,mouse,strikethrough,title,cstyle,extkeys,margins,usstyle,sync,osc7,hyperlinks,progressbar",
    },
    DefaultFeatures {
        name: "foot",
        version: 0,
        features: "256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,usstyle,sync,osc7,hyperlinks",
    },
    DefaultFeatures {
        name: "WezTerm",
        version: 0,
        features: "256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus,hyperlinks,margins,usstyle",
    },
    DefaultFeatures {
        name: "ghostty",
        version: 0,
        features: "256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus,margins,overline,hyperlinks,osc7,sync,usstyle,progressbar",
    },
    DefaultFeatures {
        name: "Rio",
        version: 0,
        features: "256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,focus,overline,hyperlinks,osc7,sync,usstyle,progressbar",
    },
    DefaultFeatures {
        name: "XTerm",
        version: 0,
        features: "256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus",
    },
];

/// Parses a feature list: names separated by any byte of `separators`, each
/// added to `enabled` or, when it ends in `@`, removed from it and recorded in
/// `disabled`. A feature already in `disabled` is not added again.
pub fn tty_parse_features(
    text: &[u8],
    separators: &[u8],
    enabled: &mut TerminalFeatures,
    mut disabled: Option<&mut TerminalFeatures>,
) {
    soma_platform::log_debug!("adding terminal features {}", LogBytes::new(text));
    for name in text.split(|byte| separators.contains(byte)) {
        let (name, remove) = match name.strip_suffix(b"@") {
            Some(name) => (name, true),
            None => (name, false),
        };
        // An unknown name ends the list: the names after it are not applied.
        let Some(index) = TERM_FEATURES
            .iter()
            .position(|feature| {
                feature
                    .name
                    .as_bytes()
                    .eq_ignore_ascii_case(name)
            })
        else {
            soma_platform::log_debug!("unknown terminal feature: {}", LogBytes::new(name));
            break;
        };
        let feature_name = LogBytes::new(
            TERM_FEATURES[index]
                .name
                .as_bytes(),
        );
        let bit = feature_bit(index);
        if remove {
            soma_platform::log_debug!("removing terminal feature: {feature_name}", feature_name = feature_name);
            enabled.remove(bit);
            if let Some(disabled) = disabled.as_deref_mut() {
                disabled.insert(bit);
            }
        } else if disabled
            .as_deref()
            .is_none_or(|disabled| !disabled.contains(bit))
            && !enabled.contains(bit)
        {
            soma_platform::log_debug!("adding terminal feature: {feature_name}", feature_name = feature_name);
            enabled.insert(bit);
        }
    }
}
/// The names of the features in `features`, comma separated.
#[must_use]
pub fn tty_get_features(features: TerminalFeatures) -> BString {
    let names: Vec<&[u8]> = TERM_FEATURES
        .iter()
        .enumerate()
        .filter(|(index, _)| features.contains(feature_bit(*index)))
        .map(|(_, feature)| {
            feature
                .name
                .as_bytes()
        })
        .collect();
    names
        .join(&b","[..])
        .into()
}
/// Whether the terminal has feature `name` (`#{client_termfeatures}` style
/// queries): applied, or already given everything the feature would add.
/// `utf8` is a client flag rather than a capability, so the caller passes the
/// flags of the client it already holds (looking them up here would re-enter
/// the registry borrow format lookups run under).
pub fn tty_feature_present(term: &TermCaps, client_flags: ClientFlags, name: &[u8]) -> bool {
    if name == b"utf8" {
        return client_flags.contains(ClientFlags::UTF8);
    }
    let Some(index) = TERM_FEATURES
        .iter()
        .position(|feature| {
            feature
                .name
                .as_bytes()
                == name
        })
    else {
        return false;
    };
    if term
        .applied_features()
        .contains(feature_bit(index))
    {
        return true;
    }

    // Not applied: present only if the terminal already has everything the
    // feature would add.
    let feature = &TERM_FEATURES[index];
    if feature
        .capabilities
        .is_empty()
        || name == b"ignorefkeys"
    {
        return false;
    }
    if !term
        .flags()
        .contains(feature.flags)
    {
        return false;
    }
    feature
        .capabilities
        .iter()
        .all(|capability| {
            let entry = capability.as_bytes();
            let capability_name = entry
                .split(|&byte| byte == b'=')
                .next()
                .unwrap_or(entry);
            term.has_name(capability_name)
        })
}

/// Adds the features terminal `name` is known to support at `version` (0 for any version).
pub(crate) fn default_features(
    name: &[u8],
    version: u32,
    enabled: &mut TerminalFeatures,
    disabled: &mut TerminalFeatures,
) {
    for entry in DEFAULT_FEATURES
        .iter()
        .filter(|entry| {
            entry
                .name
                .as_bytes()
                == name
        })
    {
        if version == 0 || version >= entry.version {
            tty_parse_features(
                entry
                    .features
                    .as_bytes(),
                b",",
                enabled,
                Some(disabled),
            );
        }
    }
}

// `tty_parse_features` replaced the `xstrdup`/`strsep` parser after a
// differential run over 100,000 generated lists (feature names in any case,
// `@` removals, unknown and empty names, one or several separators, with and
// without a disabled set), all identical. These cases pin its rules.
#[cfg(test)]
mod tests {
    use crate::features::{TerminalFeatures, feature_bit, tty_parse_features};

    mod feature_encoding {
        use super::*;

        /// Given the fixed feature table, when encoded and printed, then bit order and canonical names are stable.
        #[test]
        fn all_feature_bits_keep_the_fixed_tmux_table_order() {
            // Given
            let names = b"256,appesc,bpaste,ccolour,clipboard,hyperlinks,cstyle,extkeys,focus,ignorefkeys,margins,mouse,osc7,overline,progressbar,rectfill,RGB,sixel,strikethrough,sync,title,usstyle,utf8";
            let mut enabled = TerminalFeatures::empty();
            // When
            tty_parse_features(names, b",", &mut enabled, None);
            // Then
            assert_eq!(enabled, TerminalFeatures::ALL);
            assert_eq!(super::super::tty_get_features(enabled), names);
            for (index, name) in names
                .split(|byte| *byte == b',')
                .enumerate()
            {
                let mut feature = TerminalFeatures::empty();
                tty_parse_features(name, b",", &mut feature, None);
                assert_eq!(feature, feature_bit(index), "feature {name:?} at {index}");
            }
        }
    }

    fn bit(name: &str) -> TerminalFeatures {
        let index = super::TERM_FEATURES
            .iter()
            .position(|feature| {
                feature
                    .name
                    .as_bytes()
                    == name.as_bytes()
            })
            .unwrap();
        feature_bit(index)
    }

    #[test]
    fn only_mintty_defaults_to_application_escape_unless_disabled() {
        for name in [b"mintty".as_slice(), b"XTerm", b"tmux", b"WezTerm", b"ghostty"] {
            let mut enabled = TerminalFeatures::empty();
            let mut disabled = TerminalFeatures::empty();
            super::default_features(name, 0, &mut enabled, &mut disabled);
            assert_eq!(enabled.contains(bit("appesc")), name == b"mintty", "{name:?}");
            tty_parse_features(b"appesc@", b",", &mut enabled, Some(&mut disabled));
            super::default_features(name, 0, &mut enabled, &mut disabled);
            assert!(!enabled.contains(bit("appesc")), "{name:?}");
        }
    }

    #[test]
    fn wezterm_and_ghostty_default_to_margins_unless_disabled() {
        for name in [b"WezTerm".as_slice(), b"ghostty"] {
            let mut enabled = TerminalFeatures::empty();
            let mut disabled = TerminalFeatures::empty();
            super::default_features(name, 0, &mut enabled, &mut disabled);
            assert!(enabled.contains(bit("margins")), "{name:?}");
            tty_parse_features(b"margins@", b",", &mut enabled, Some(&mut disabled));
            super::default_features(name, 0, &mut enabled, &mut disabled);
            assert!(!enabled.contains(bit("margins")), "{name:?}");
        }
    }

    #[test]
    fn names_match_without_case_on_any_separator() {
        let mut enabled = TerminalFeatures::empty();
        tty_parse_features(b"rgb:SYNC,title", b":,", &mut enabled, None);
        assert_eq!(enabled, bit("RGB") | bit("sync") | bit("title"));
    }

    #[test]
    fn an_unknown_or_empty_name_ends_the_list() {
        let mut enabled = TerminalFeatures::empty();
        tty_parse_features(b"title,bogus,mouse", b",", &mut enabled, None);
        assert_eq!(enabled, bit("title"));
        tty_parse_features(b",mouse", b",", &mut enabled, None);
        assert_eq!(enabled, bit("title"));
    }

    #[test]
    fn a_removed_feature_is_not_added_back() {
        let mut enabled = bit("mouse");
        let mut disabled = TerminalFeatures::empty();
        tty_parse_features(b"mouse@,title", b",", &mut enabled, Some(&mut disabled));
        assert_eq!((enabled, disabled), (bit("title"), bit("mouse")));
        tty_parse_features(b"mouse", b",", &mut enabled, Some(&mut disabled));
        assert_eq!(enabled, bit("title"));
        // Without a disabled set the removal is not remembered.
        tty_parse_features(b"title@,title", b",", &mut enabled, None);
        assert_eq!(enabled, bit("title"));
    }
}
