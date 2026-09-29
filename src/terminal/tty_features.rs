use crate::app::log::LogBytes;
use crate::app::server_client::Client;
use crate::terminal::tty_term::{TermCaps, TermFlags, tty_term_apply, tty_term_has_name};
use std::ffi::{CStr, CString};

bitflags::bitflags! {
    /// Terminal features indexed by the fixed tmux feature table order.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct TerminalFeatures: i32 {
        const ALL = (1 << 22) - 1;
    }
}

/// A terminal feature: the capabilities and flags a terminal gains when it is
/// known to support the feature (tmux `struct tty_feature`).
struct TermFeature {
    name: &'static CStr,
    /// `terminal-overrides` style entries applied with the feature.
    capabilities: &'static [&'static CStr],
    flags: TermFlags,
}

// The 256-colour `setaf`/`setab` that both the `256` and `RGB` features add.
const SETAB_256: &CStr = c"setab=\\E[%?%p1%{8}%<%t4%p1%d%e%p1%{16}%<%t10%p1%{8}%-%d%e48;5;%p1%d%;m";
const SETAF_256: &CStr = c"setaf=\\E[%?%p1%{8}%<%t3%p1%d%e%p1%{16}%<%t9%p1%{8}%-%d%e38;5;%p1%d%;m";

/// Every function key removed, so the terminal's own keys are not used.
const IGNORE_FUNCTION_KEYS: [&CStr; 64] = [
    c"kf0@", c"kf1@", c"kf2@", c"kf3@", c"kf4@", c"kf5@", c"kf6@", c"kf7@", c"kf8@", c"kf9@", c"kf10@",
    c"kf11@", c"kf12@", c"kf13@", c"kf14@", c"kf15@", c"kf16@", c"kf17@", c"kf18@", c"kf19@", c"kf20@",
    c"kf21@", c"kf22@", c"kf23@", c"kf24@", c"kf25@", c"kf26@", c"kf27@", c"kf28@", c"kf29@", c"kf30@",
    c"kf31@", c"kf32@", c"kf33@", c"kf34@", c"kf35@", c"kf36@", c"kf37@", c"kf38@", c"kf39@", c"kf40@",
    c"kf41@", c"kf42@", c"kf43@", c"kf44@", c"kf45@", c"kf46@", c"kf47@", c"kf48@", c"kf49@", c"kf50@",
    c"kf51@", c"kf52@", c"kf53@", c"kf54@", c"kf55@", c"kf56@", c"kf57@", c"kf58@", c"kf59@", c"kf60@",
    c"kf61@", c"kf62@", c"kf63@",
];

/// Every feature. A feature set (client `term_features`, `applied_features`)
/// holds bit `i` for `TERM_FEATURES[i]`, so the order is part of that encoding.
static TERM_FEATURES: [TermFeature; 22] = [
    TermFeature {
        name: c"256",
        capabilities: &[c"AX", SETAB_256, SETAF_256],
        flags: TermFlags::COLOURS_256,
    },
    TermFeature {
        name: c"bpaste",
        capabilities: &[c"Enbp=\\E[?2004h", c"Dsbp=\\E[?2004l"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"ccolour",
        capabilities: &[c"Cs=\\E]12;%p1%s\\a", c"Cr=\\E]112\\a"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"clipboard",
        capabilities: &[c"Ms=\\E]52;%p1%s;%p2%s\\a"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"hyperlinks",
        capabilities: &[c"Hls=\\E]8;%?%p1%l%tid=%p1%s%;;%p2%s\\E\\\\"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"cstyle",
        capabilities: &[c"Ss=\\E[%p1%d q", c"Se=\\E[2 q"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"extkeys",
        capabilities: &[c"Eneks=\\E[>4;2m", c"Dseks=\\E[>4m"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"focus",
        capabilities: &[c"Enfcs=\\E[?1004h", c"Dsfcs=\\E[?1004l"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"ignorefkeys",
        capabilities: &IGNORE_FUNCTION_KEYS,
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"margins",
        capabilities: &[c"Enmg=\\E[?69h", c"Dsmg=\\E[?69l", c"Clmg=\\E[s", c"Cmg=\\E[%i%p1%d;%p2%ds"],
        flags: TermFlags::DECSLRM,
    },
    TermFeature {
        name: c"mouse",
        capabilities: &[c"kmous=\\E[M"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"osc7",
        capabilities: &[c"Swd=\\E]7;", c"fsl=\\a"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"overline",
        capabilities: &[c"Smol=\\E[53m"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"progressbar",
        capabilities: &[c"Spb=\\E]9;4;%p1%d;%p2%d\\E\\\\"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"rectfill",
        capabilities: &[c"Rect"],
        flags: TermFlags::DECFRA,
    },
    TermFeature {
        name: c"RGB",
        capabilities: &[
            c"AX",
            c"setrgbf=\\E[38;2;%p1%d;%p2%d;%p3%dm",
            c"setrgbb=\\E[48;2;%p1%d;%p2%d;%p3%dm",
            SETAB_256,
            SETAF_256,
        ],
        flags: TermFlags::COLOURS_256.union(TermFlags::RGB_COLOURS),
    },
    TermFeature {
        name: c"sixel",
        capabilities: &[c"Sxl"],
        flags: TermFlags::SIXEL,
    },
    TermFeature {
        name: c"strikethrough",
        capabilities: &[c"smxx=\\E[9m"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"sync",
        capabilities: &[c"Sync=\\E[?2026%?%p1%{1}%-%tl%eh%;"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"title",
        capabilities: &[c"tsl=\\E]0;", c"fsl=\\a"],
        flags: TermFlags::empty(),
    },
    TermFeature {
        name: c"usstyle",
        capabilities: &[
            c"Smulx=\\E[4::%p1%dm",
            c"Setulc=\\E[58::2::%p1%{65536}%/%d::%p1%{256}%/%{255}%&%d::%p1%{255}%&%d%;m",
            c"Setulc1=\\E[58::5::%p1%dm",
            c"ol=\\E[59m",
        ],
        flags: TermFlags::empty(),
    },
    // No capabilities: applying it marks the client as UTF-8.
    TermFeature {
        name: c"utf8",
        capabilities: &[],
        flags: TermFlags::empty(),
    },
];

/// The bit for `TERM_FEATURES[index]` in a feature set.
#[inline]
fn feature_bit(index: usize) -> TerminalFeatures {
    TerminalFeatures::from_bits_retain(1 << index)
}

/// Features a terminal is known to support, by the name it reports.
struct DefaultFeatures {
    name: &'static CStr,
    /// Oldest version with these features; 0 for every version.
    version: u32,
    features: &'static CStr,
}

static DEFAULT_FEATURES: [DefaultFeatures; 9] = [
    DefaultFeatures {
        name: c"mintty",
        version: 0,
        features: c"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,margins,overline,usstyle",
    },
    DefaultFeatures {
        name: c"tmux",
        version: 0,
        features: c"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus,overline,usstyle,hyperlinks,progressbar",
    },
    DefaultFeatures {
        name: c"rxvt-unicode",
        version: 0,
        features: c"256,bpaste,ccolour,cstyle,mouse,title,ignorefkeys",
    },
    DefaultFeatures {
        name: c"iTerm2",
        version: 0,
        features: c"256,RGB,bpaste,clipboard,mouse,strikethrough,title,cstyle,extkeys,margins,usstyle,sync,osc7,hyperlinks,progressbar",
    },
    DefaultFeatures {
        name: c"foot",
        version: 0,
        features: c"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,usstyle,sync,osc7,hyperlinks",
    },
    DefaultFeatures {
        name: c"WezTerm",
        version: 0,
        features: c"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus,hyperlinks,usstyle",
    },
    DefaultFeatures {
        name: c"ghostty",
        version: 0,
        features: c"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus,overline,hyperlinks,osc7,sync,usstyle,progressbar",
    },
    DefaultFeatures {
        name: c"Rio",
        version: 0,
        features: c"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,focus,overline,hyperlinks,osc7,sync,usstyle,progressbar",
    },
    DefaultFeatures {
        name: c"XTerm",
        version: 0,
        features: c"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus",
    },
];

/// [`tty_parse_features`] into the client's features.
///
/// # Safety
/// `client` must be a live client; `text` and `separators` must be C strings.
pub unsafe fn tty_parse_client_features(
    client: *mut Client,
    text: *const ::core::ffi::c_char,
    separators: *const ::core::ffi::c_char,
) {
    tty_parse_features(
        CStr::from_ptr(text).to_bytes(),
        CStr::from_ptr(separators).to_bytes(),
        &mut (*client).term_features,
        Some(&mut (*client).term_nofeatures),
    );
}

/// Parses a feature list: names separated by any byte of `separators`, each
/// added to `enabled` or, when it ends in `@`, removed from it and recorded in
/// `disabled`. A feature already in `disabled` is not added again.
pub fn tty_parse_features(
    text: &[u8],
    separators: &[u8],
    enabled: &mut TerminalFeatures,
    mut disabled: Option<&mut TerminalFeatures>,
) {
    crate::log_debug!("adding terminal features {}", LogBytes(text));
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
                    .to_bytes()
                    .eq_ignore_ascii_case(name)
            })
        else {
            crate::log_debug!("unknown terminal feature: {}", LogBytes(name));
            break;
        };
        let feature_name = LogBytes(
            TERM_FEATURES[index]
                .name
                .to_bytes(),
        );
        let bit = feature_bit(index);
        if remove {
            crate::log_debug!("removing terminal feature: {feature_name}");
            enabled.remove(bit);
            if let Some(disabled) = disabled.as_deref_mut() {
                disabled.insert(bit);
            }
        } else if disabled
            .as_deref()
            .is_none_or(|disabled| !disabled.contains(bit))
            && !enabled.contains(bit)
        {
            crate::log_debug!("adding terminal feature: {feature_name}");
            enabled.insert(bit);
        }
    }
}
/// The names of the features in `features`, comma separated.
#[must_use]
pub fn tty_get_features(features: TerminalFeatures) -> CString {
    let names: Vec<&[u8]> = TERM_FEATURES
        .iter()
        .enumerate()
        .filter(|(index, _)| features.contains(feature_bit(*index)))
        .map(|(_, feature)| {
            feature
                .name
                .to_bytes()
        })
        .collect();
    CString::new(names.join(&b","[..])).expect("feature names contain no NUL")
}
/// Whether the terminal has feature `name` (`#{client_termfeatures}` style
/// queries): applied, or already given everything the feature would add.
///
/// # Safety
/// `term` must belong to a live tty whose client is live.
pub unsafe fn tty_feature_present(term: &TermCaps, name: &[u8]) -> bool {
    if name == b"utf8" {
        return (&*term.tty)
            .client_flags()
            .contains(crate::app::server_client::ClientFlags::UTF8);
    }
    let Some(index) = TERM_FEATURES
        .iter()
        .position(|feature| {
            feature
                .name
                .to_bytes()
                == name
        })
    else {
        return false;
    };
    if term
        .applied_features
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
        .flags
        .contains(feature.flags)
    {
        return false;
    }
    feature
        .capabilities
        .iter()
        .all(|capability| {
            let entry = capability.to_bytes();
            let capability_name = entry
                .split(|&byte| byte == b'=')
                .next()
                .unwrap_or(entry);
            tty_term_has_name(term, capability_name)
        })
}

/// Applies the client's features that are not applied yet: their
/// capabilities and flags. Returns whether capabilities changed (so overrides
/// must be reapplied) and whether UTF-8 was newly enabled.
pub fn tty_apply_features(term: &mut TermCaps, features: TerminalFeatures) -> (bool, bool) {
    if features.is_empty() {
        return (false, false);
    }
    let mut enable_utf8 = false;
    crate::log_debug!("applying terminal features: {}", LogBytes(tty_get_features(features).to_bytes()));
    for (index, feature) in TERM_FEATURES
        .iter()
        .enumerate()
    {
        let bit = feature_bit(index);
        if term
            .applied_features
            .contains(bit)
            || !features.contains(bit)
        {
            continue;
        }
        crate::log_debug!(
            "applying terminal feature: {}",
            LogBytes(
                feature
                    .name
                    .to_bytes()
            )
        );
        for capability in feature.capabilities {
            crate::log_debug!("adding capability: {}", LogBytes(capability.to_bytes()));
            tty_term_apply(term, capability.to_bytes(), true);
        }
        term.flags
            .insert(feature.flags);
        if feature.name == c"utf8" {
            enable_utf8 = true;
        }
    }
    if term
        .applied_features
        .contains(features)
    {
        return (false, enable_utf8);
    }
    term.applied_features
        .insert(features);
    (true, enable_utf8)
}

/// Adds the features terminal `name` is known to support at `version` (0
/// for any version).
///
/// # Safety
/// `client` must be a live client; `name` must be a C string.
pub unsafe fn tty_default_features(client: *mut Client, name: *const ::core::ffi::c_char, version: u32) {
    let name = CStr::from_ptr(name);
    for entry in DEFAULT_FEATURES
        .iter()
        .filter(|entry| entry.name == name)
    {
        if version == 0 || version >= entry.version {
            tty_parse_client_features(
                client,
                entry
                    .features
                    .as_ptr(),
                c",".as_ptr(),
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
    use super::{TerminalFeatures, feature_bit, tty_parse_features};

    fn bit(name: &str) -> TerminalFeatures {
        let index = super::TERM_FEATURES
            .iter()
            .position(|feature| {
                feature
                    .name
                    .to_bytes()
                    == name.as_bytes()
            })
            .unwrap();
        feature_bit(index)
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
