//! Hand-maintained pronunciations for the five v0.14 search phrases.

pub(super) struct Phrase {
    pub text: &'static str,
    pub syllables: &'static [&'static str],
}

pub(super) const PHRASES: &[Phrase] = &[
    Phrase {
        text: "音乐",
        syllables: &["yin", "yue"],
    },
    Phrase {
        text: "重庆",
        syllables: &["chong", "qing"],
    },
    Phrase {
        text: "银行",
        syllables: &["yin", "hang"],
    },
    Phrase {
        text: "长安",
        syllables: &["chang", "an"],
    },
    Phrase {
        text: "长江",
        syllables: &["chang", "jiang"],
    },
];
