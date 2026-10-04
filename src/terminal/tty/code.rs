#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TtyCode(u32);

impl TtyCode {
    /// Index in the terminal capability table and its descriptions.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// Every table code in order, including those without a named constant.
    pub fn all() -> impl ExactSizeIterator<Item = Self> {
        (0..crate::terminal::tty_term::TERM_CAPABILITY_COUNT as u32).map(Self)
    }

    pub const TTYC_ACSC: Self = Self(0);
    pub const TTYC_AM: Self = Self(1);
    pub const TTYC_AX: Self = Self(2);
    pub const TTYC_BCE: Self = Self(3);
    pub const TTYC_BEL: Self = Self(4);
    pub const TTYC_BIDI: Self = Self(5);
    pub const TTYC_BLINK: Self = Self(6);
    pub const TTYC_BOLD: Self = Self(7);
    pub const TTYC_CIVIS: Self = Self(8);
    pub const TTYC_CLEAR: Self = Self(9);
    pub const TTYC_CLMG: Self = Self(10);
    pub const TTYC_CMG: Self = Self(11);
    pub const TTYC_CNORM: Self = Self(12);
    pub const TTYC_COLORS: Self = Self(13);
    pub const TTYC_CR: Self = Self(14);
    pub const TTYC_CS: Self = Self(15);
    pub const TTYC_CSR: Self = Self(16);
    pub const TTYC_CUB: Self = Self(17);
    pub const TTYC_CUB1: Self = Self(18);
    pub const TTYC_CUD: Self = Self(19);
    pub const TTYC_CUD1: Self = Self(20);
    pub const TTYC_CUF: Self = Self(21);
    pub const TTYC_CUF1: Self = Self(22);
    pub const TTYC_CUP: Self = Self(23);
    pub const TTYC_CUU: Self = Self(24);
    pub const TTYC_CUU1: Self = Self(25);
    pub const TTYC_CVVIS: Self = Self(26);
    pub const TTYC_DCH: Self = Self(27);
    pub const TTYC_DCH1: Self = Self(28);
    pub const TTYC_DIM: Self = Self(29);
    pub const TTYC_DL: Self = Self(30);
    pub const TTYC_DL1: Self = Self(31);
    pub const TTYC_DSBP: Self = Self(32);
    pub const TTYC_DSEKS: Self = Self(33);
    pub const TTYC_DSFCS: Self = Self(34);
    pub const TTYC_DSMG: Self = Self(35);
    pub const TTYC_ECH: Self = Self(37);
    pub const TTYC_ED: Self = Self(38);
    pub const TTYC_EL: Self = Self(39);
    pub const TTYC_EL1: Self = Self(40);
    pub const TTYC_ENACS: Self = Self(41);
    pub const TTYC_ENBP: Self = Self(42);
    pub const TTYC_ENEKS: Self = Self(43);
    pub const TTYC_ENFCS: Self = Self(44);
    pub const TTYC_ENMG: Self = Self(45);
    pub const TTYC_FSL: Self = Self(46);
    pub const TTYC_HLS: Self = Self(47);
    pub const TTYC_HOME: Self = Self(48);
    pub const TTYC_HPA: Self = Self(49);
    pub const TTYC_ICH: Self = Self(50);
    pub const TTYC_ICH1: Self = Self(51);
    pub const TTYC_IL: Self = Self(52);
    pub const TTYC_IL1: Self = Self(53);
    pub const TTYC_IND: Self = Self(54);
    pub const TTYC_INDN: Self = Self(55);
    pub const TTYC_INVIS: Self = Self(56);
    pub const TTYC_KCBT: Self = Self(57);
    pub const TTYC_KCUB1: Self = Self(58);
    pub const TTYC_KCUD1: Self = Self(59);
    pub const TTYC_KCUF1: Self = Self(60);
    pub const TTYC_KCUU1: Self = Self(61);
    pub const TTYC_KDC2: Self = Self(62);
    pub const TTYC_KDC3: Self = Self(63);
    pub const TTYC_KDC4: Self = Self(64);
    pub const TTYC_KDC5: Self = Self(65);
    pub const TTYC_KDC6: Self = Self(66);
    pub const TTYC_KDC7: Self = Self(67);
    pub const TTYC_KDCH1: Self = Self(68);
    pub const TTYC_KDN2: Self = Self(69);
    pub const TTYC_KDN3: Self = Self(70);
    pub const TTYC_KDN4: Self = Self(71);
    pub const TTYC_KDN5: Self = Self(72);
    pub const TTYC_KDN6: Self = Self(73);
    pub const TTYC_KDN7: Self = Self(74);
    pub const TTYC_KEND: Self = Self(75);
    pub const TTYC_KEND2: Self = Self(76);
    pub const TTYC_KEND3: Self = Self(77);
    pub const TTYC_KEND4: Self = Self(78);
    pub const TTYC_KEND5: Self = Self(79);
    pub const TTYC_KEND6: Self = Self(80);
    pub const TTYC_KEND7: Self = Self(81);
    pub const TTYC_KF1: Self = Self(82);
    pub const TTYC_KF10: Self = Self(83);
    pub const TTYC_KF11: Self = Self(84);
    pub const TTYC_KF12: Self = Self(85);
    pub const TTYC_KF13: Self = Self(86);
    pub const TTYC_KF14: Self = Self(87);
    pub const TTYC_KF15: Self = Self(88);
    pub const TTYC_KF16: Self = Self(89);
    pub const TTYC_KF17: Self = Self(90);
    pub const TTYC_KF18: Self = Self(91);
    pub const TTYC_KF19: Self = Self(92);
    pub const TTYC_KF2: Self = Self(93);
    pub const TTYC_KF20: Self = Self(94);
    pub const TTYC_KF21: Self = Self(95);
    pub const TTYC_KF22: Self = Self(96);
    pub const TTYC_KF23: Self = Self(97);
    pub const TTYC_KF24: Self = Self(98);
    pub const TTYC_KF25: Self = Self(99);
    pub const TTYC_KF26: Self = Self(100);
    pub const TTYC_KF27: Self = Self(101);
    pub const TTYC_KF28: Self = Self(102);
    pub const TTYC_KF29: Self = Self(103);
    pub const TTYC_KF3: Self = Self(104);
    pub const TTYC_KF30: Self = Self(105);
    pub const TTYC_KF31: Self = Self(106);
    pub const TTYC_KF32: Self = Self(107);
    pub const TTYC_KF33: Self = Self(108);
    pub const TTYC_KF34: Self = Self(109);
    pub const TTYC_KF35: Self = Self(110);
    pub const TTYC_KF36: Self = Self(111);
    pub const TTYC_KF37: Self = Self(112);
    pub const TTYC_KF38: Self = Self(113);
    pub const TTYC_KF39: Self = Self(114);
    pub const TTYC_KF4: Self = Self(115);
    pub const TTYC_KF40: Self = Self(116);
    pub const TTYC_KF41: Self = Self(117);
    pub const TTYC_KF42: Self = Self(118);
    pub const TTYC_KF43: Self = Self(119);
    pub const TTYC_KF44: Self = Self(120);
    pub const TTYC_KF45: Self = Self(121);
    pub const TTYC_KF46: Self = Self(122);
    pub const TTYC_KF47: Self = Self(123);
    pub const TTYC_KF48: Self = Self(124);
    pub const TTYC_KF49: Self = Self(125);
    pub const TTYC_KF5: Self = Self(126);
    pub const TTYC_KF50: Self = Self(127);
    pub const TTYC_KF51: Self = Self(128);
    pub const TTYC_KF52: Self = Self(129);
    pub const TTYC_KF53: Self = Self(130);
    pub const TTYC_KF54: Self = Self(131);
    pub const TTYC_KF55: Self = Self(132);
    pub const TTYC_KF56: Self = Self(133);
    pub const TTYC_KF57: Self = Self(134);
    pub const TTYC_KF58: Self = Self(135);
    pub const TTYC_KF59: Self = Self(136);
    pub const TTYC_KF6: Self = Self(137);
    pub const TTYC_KF60: Self = Self(138);
    pub const TTYC_KF61: Self = Self(139);
    pub const TTYC_KF62: Self = Self(140);
    pub const TTYC_KF63: Self = Self(141);
    pub const TTYC_KF7: Self = Self(142);
    pub const TTYC_KF8: Self = Self(143);
    pub const TTYC_KF9: Self = Self(144);
    pub const TTYC_KHOM2: Self = Self(145);
    pub const TTYC_KHOM3: Self = Self(146);
    pub const TTYC_KHOM4: Self = Self(147);
    pub const TTYC_KHOM5: Self = Self(148);
    pub const TTYC_KHOM6: Self = Self(149);
    pub const TTYC_KHOM7: Self = Self(150);
    pub const TTYC_KHOME: Self = Self(151);
    pub const TTYC_KIC2: Self = Self(152);
    pub const TTYC_KIC3: Self = Self(153);
    pub const TTYC_KIC4: Self = Self(154);
    pub const TTYC_KIC5: Self = Self(155);
    pub const TTYC_KIC6: Self = Self(156);
    pub const TTYC_KIC7: Self = Self(157);
    pub const TTYC_KICH1: Self = Self(158);
    pub const TTYC_KIND: Self = Self(159);
    pub const TTYC_KLFT2: Self = Self(160);
    pub const TTYC_KLFT3: Self = Self(161);
    pub const TTYC_KLFT4: Self = Self(162);
    pub const TTYC_KLFT5: Self = Self(163);
    pub const TTYC_KLFT6: Self = Self(164);
    pub const TTYC_KLFT7: Self = Self(165);
    pub const TTYC_KMOUS: Self = Self(166);
    pub const TTYC_KNP: Self = Self(167);
    pub const TTYC_KNXT2: Self = Self(168);
    pub const TTYC_KNXT3: Self = Self(169);
    pub const TTYC_KNXT4: Self = Self(170);
    pub const TTYC_KNXT5: Self = Self(171);
    pub const TTYC_KNXT6: Self = Self(172);
    pub const TTYC_KNXT7: Self = Self(173);
    pub const TTYC_KPP: Self = Self(174);
    pub const TTYC_KPRV2: Self = Self(175);
    pub const TTYC_KPRV3: Self = Self(176);
    pub const TTYC_KPRV4: Self = Self(177);
    pub const TTYC_KPRV5: Self = Self(178);
    pub const TTYC_KPRV6: Self = Self(179);
    pub const TTYC_KPRV7: Self = Self(180);
    pub const TTYC_KRI: Self = Self(181);
    pub const TTYC_KRIT2: Self = Self(182);
    pub const TTYC_KRIT3: Self = Self(183);
    pub const TTYC_KRIT4: Self = Self(184);
    pub const TTYC_KRIT5: Self = Self(185);
    pub const TTYC_KRIT6: Self = Self(186);
    pub const TTYC_KRIT7: Self = Self(187);
    pub const TTYC_KUP2: Self = Self(188);
    pub const TTYC_KUP3: Self = Self(189);
    pub const TTYC_KUP4: Self = Self(190);
    pub const TTYC_KUP5: Self = Self(191);
    pub const TTYC_KUP6: Self = Self(192);
    pub const TTYC_KUP7: Self = Self(193);
    pub const TTYC_MS: Self = Self(194);
    pub const TTYC_NOBR: Self = Self(195);
    pub const TTYC_OL: Self = Self(196);
    pub const TTYC_RECT: Self = Self(198);
    pub const TTYC_REV: Self = Self(199);
    pub const TTYC_RGB: Self = Self(200);
    pub const TTYC_RI: Self = Self(201);
    pub const TTYC_RIN: Self = Self(202);
    pub const TTYC_RMACS: Self = Self(203);
    pub const TTYC_RMCUP: Self = Self(204);
    pub const TTYC_RMKX: Self = Self(205);
    pub const TTYC_SE: Self = Self(206);
    pub const TTYC_SETAB: Self = Self(207);
    pub const TTYC_SETAF: Self = Self(208);
    pub const TTYC_SETAL: Self = Self(209);
    pub const TTYC_SETRGBB: Self = Self(210);
    pub const TTYC_SETRGBF: Self = Self(211);
    pub const TTYC_SETULC: Self = Self(212);
    pub const TTYC_SETULC1: Self = Self(213);
    pub const TTYC_SGR0: Self = Self(214);
    pub const TTYC_SITM: Self = Self(215);
    pub const TTYC_SMACS: Self = Self(216);
    pub const TTYC_SMCUP: Self = Self(217);
    pub const TTYC_SMKX: Self = Self(218);
    pub const TTYC_SMOL: Self = Self(219);
    pub const TTYC_SMSO: Self = Self(220);
    pub const TTYC_SMUL: Self = Self(221);
    pub const TTYC_SMULX: Self = Self(222);
    pub const TTYC_SMXX: Self = Self(223);
    pub const TTYC_SPB: Self = Self(224);
    pub const TTYC_SS: Self = Self(226);
    pub const TTYC_SWD: Self = Self(227);
    pub const TTYC_SYNC: Self = Self(228);
    pub const TTYC_TC: Self = Self(229);
    pub const TTYC_TSL: Self = Self(230);
    pub const TTYC_U8: Self = Self(231);
    pub const TTYC_VPA: Self = Self(232);
    pub const TTYC_XT: Self = Self(233);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::tty_term::TERM_CAPABILITY_COUNT;

    mod table_indices {
        use super::*;

        /// Given named capabilities, when used as table indices, then their fixed numbers remain unchanged.
        #[test]
        fn named_capabilities_keep_their_table_indices() {
            // Given
            let cases = [
                (TtyCode::TTYC_ACSC, 0),
                (TtyCode::TTYC_COLORS, 13),
                (TtyCode::TTYC_SETAF, 208),
                (TtyCode::TTYC_XT, 233),
            ];
            // When / Then
            for (code, expected) in cases {
                assert_eq!(code.index(), expected, "table index for {code:?}");
            }
        }

        /// Given the whole capability table, when listed, then unnamed codes keep their slots too.
        #[test]
        fn table_order_includes_capabilities_without_named_constants() {
            // Given
            let count = TERM_CAPABILITY_COUNT;
            // When
            let codes: Vec<_> = TtyCode::all().collect();
            // Then
            assert_eq!(codes.len(), 234, "terminal capability count");
            assert_eq!(codes.len(), count, "table size matches its codes");
            for (index, code) in codes
                .iter()
                .enumerate()
            {
                assert_eq!(code.index(), index, "contiguous table order");
            }
        }
    }
}
