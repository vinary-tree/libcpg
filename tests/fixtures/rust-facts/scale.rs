pub struct Leaf {
    pub text: String,
    pub count: u32,
}

pub struct Level0 {
    pub inner: Leaf,
}

pub struct Level1 {
    pub inner: Level0,
}

pub struct Level2 {
    pub inner: Level1,
}

pub struct Level3 {
    pub inner: Level2,
}

pub struct Level4 {
    pub inner: Level3,
}

pub struct Level5 {
    pub inner: Level4,
}

pub struct Level6 {
    pub inner: Level5,
}

pub struct Level7 {
    pub inner: Level6,
}

pub struct Level8 {
    pub inner: Level7,
}

pub struct Level9 {
    pub inner: Level8,
}

pub struct Level10 {
    pub inner: Level9,
}

pub struct Level11 {
    pub inner: Level10,
}

pub struct Level12 {
    pub inner: Level11,
}

pub struct Level13 {
    pub inner: Level12,
}

pub struct Level14 {
    pub inner: Level13,
}

pub struct Level15 {
    pub inner: Level14,
}

pub struct Level16 {
    pub inner: Level15,
}

pub struct Level17 {
    pub inner: Level16,
}

pub struct Level18 {
    pub inner: Level17,
}

pub struct Level19 {
    pub inner: Level18,
}

pub struct Level20 {
    pub inner: Level19,
}

pub struct Level21 {
    pub inner: Level20,
}

pub struct Level22 {
    pub inner: Level21,
}

pub struct Level23 {
    pub inner: Level22,
}

pub struct Level24 {
    pub inner: Level23,
}

pub struct Level25 {
    pub inner: Level24,
}

pub struct Level26 {
    pub inner: Level25,
}

pub struct Level27 {
    pub inner: Level26,
}

pub struct Level28 {
    pub inner: Level27,
}

pub struct Level29 {
    pub inner: Level28,
}

pub struct Level30 {
    pub inner: Level29,
}

pub struct Level31 {
    pub inner: Level30,
}

pub fn deep_field_copy_then_move(value: Level31) -> usize {
    let count = value.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.count;
    let text = value.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.inner.text;
    count as usize + text.len()
}

pub fn deep_control(seed: u32) -> u32 {
    let mut total = seed;
    if total > 0 {
        if total > 1 {
            if total > 2 {
                if total > 3 {
                    if total > 4 {
                        if total > 5 {
                            if total > 6 {
                                if total > 7 {
                                    if total > 8 {
                                        if total > 9 {
                                            if total > 10 {
                                                if total > 11 {
                                                    if total > 12 {
                                                        if total > 13 {
                                                            if total > 14 {
                                                                if total > 15 {
                                                                    if total > 16 {
                                                                        if total > 17 {
                                                                            if total > 18 {
                                                                                if total > 19 {
                                                                                    if total > 20 {
                                                                                        if total > 21 {
                                                                                            if total > 22 {
                                                                                                if total > 23 {
                                                                                                    if total > 24 {
                                                                                                        if total > 25 {
                                                                                                            if total > 26 {
                                                                                                                if total > 27 {
                                                                                                                    if total > 28 {
                                                                                                                        if total > 29 {
                                                                                                                            if total > 30 {
                                                                                                                                if total > 31 {
                                                                                                                                    total += 1;
                                                                                                                                }
                                                                                                                            }
                                                                                                                        }
                                                                                                                    }
                                                                                                                }
                                                                                                            }
                                                                                                        }
                                                                                                    }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    total
}

pub struct Pair {
    pub left: u32,
    pub right: String,
}

pub fn measure(text: &str) -> usize {
    text.len()
}

pub fn wide_0(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 0
}

pub fn wide_1(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 1
}

pub fn wide_2(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 2
}

pub fn wide_3(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 3
}

pub fn wide_4(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 4
}

pub fn wide_5(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 5
}

pub fn wide_6(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 6
}

pub fn wide_7(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 7
}

pub fn wide_8(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 8
}

pub fn wide_9(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 9
}

pub fn wide_10(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 10
}

pub fn wide_11(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 11
}

pub fn wide_12(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 12
}

pub fn wide_13(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 13
}

pub fn wide_14(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 14
}

pub fn wide_15(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 15
}

pub fn wide_16(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 16
}

pub fn wide_17(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 17
}

pub fn wide_18(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 18
}

pub fn wide_19(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 19
}

pub fn wide_20(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 20
}

pub fn wide_21(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 21
}

pub fn wide_22(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 22
}

pub fn wide_23(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 23
}

pub fn wide_24(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 24
}

pub fn wide_25(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 25
}

pub fn wide_26(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 26
}

pub fn wide_27(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 27
}

pub fn wide_28(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 28
}

pub fn wide_29(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 29
}

pub fn wide_30(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 30
}

pub fn wide_31(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 31
}

pub fn wide_32(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 32
}

pub fn wide_33(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 33
}

pub fn wide_34(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 34
}

pub fn wide_35(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 35
}

pub fn wide_36(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 36
}

pub fn wide_37(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 37
}

pub fn wide_38(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 38
}

pub fn wide_39(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 39
}

pub fn wide_40(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 40
}

pub fn wide_41(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 41
}

pub fn wide_42(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 42
}

pub fn wide_43(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 43
}

pub fn wide_44(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 44
}

pub fn wide_45(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 45
}

pub fn wide_46(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 46
}

pub fn wide_47(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 47
}

pub fn wide_48(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 48
}

pub fn wide_49(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 49
}

pub fn wide_50(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 50
}

pub fn wide_51(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 51
}

pub fn wide_52(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 52
}

pub fn wide_53(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 53
}

pub fn wide_54(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 54
}

pub fn wide_55(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 55
}

pub fn wide_56(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 56
}

pub fn wide_57(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 57
}

pub fn wide_58(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 58
}

pub fn wide_59(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 59
}

pub fn wide_60(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 60
}

pub fn wide_61(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 61
}

pub fn wide_62(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 62
}

pub fn wide_63(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 63
}

pub fn wide_64(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 64
}

pub fn wide_65(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 65
}

pub fn wide_66(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 66
}

pub fn wide_67(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 67
}

pub fn wide_68(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 68
}

pub fn wide_69(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 69
}

pub fn wide_70(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 70
}

pub fn wide_71(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 71
}

pub fn wide_72(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 72
}

pub fn wide_73(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 73
}

pub fn wide_74(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 74
}

pub fn wide_75(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 75
}

pub fn wide_76(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 76
}

pub fn wide_77(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 77
}

pub fn wide_78(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 78
}

pub fn wide_79(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 79
}

pub fn wide_80(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 80
}

pub fn wide_81(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 81
}

pub fn wide_82(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 82
}

pub fn wide_83(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 83
}

pub fn wide_84(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 84
}

pub fn wide_85(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 85
}

pub fn wide_86(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 86
}

pub fn wide_87(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 87
}

pub fn wide_88(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 88
}

pub fn wide_89(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 89
}

pub fn wide_90(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 90
}

pub fn wide_91(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 91
}

pub fn wide_92(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 92
}

pub fn wide_93(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 93
}

pub fn wide_94(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 94
}

pub fn wide_95(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 95
}

pub fn wide_96(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 96
}

pub fn wide_97(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 97
}

pub fn wide_98(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 98
}

pub fn wide_99(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 99
}

pub fn wide_100(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 100
}

pub fn wide_101(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 101
}

pub fn wide_102(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 102
}

pub fn wide_103(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 103
}

pub fn wide_104(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 104
}

pub fn wide_105(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 105
}

pub fn wide_106(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 106
}

pub fn wide_107(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 107
}

pub fn wide_108(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 108
}

pub fn wide_109(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 109
}

pub fn wide_110(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 110
}

pub fn wide_111(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 111
}

pub fn wide_112(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 112
}

pub fn wide_113(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 113
}

pub fn wide_114(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 114
}

pub fn wide_115(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 115
}

pub fn wide_116(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 116
}

pub fn wide_117(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 117
}

pub fn wide_118(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 118
}

pub fn wide_119(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + measure(&text) + 119
}
