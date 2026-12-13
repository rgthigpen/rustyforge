/// A fieldless enum whose variants are the names card scripts use.
#[macro_export]
#[doc(hidden)]
macro_rules! script_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name { $($variant),* }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => stringify!($variant)),* }
            }

            /// Looks a name up the way Forge does: trimmed and ignoring case.
            pub fn from_script(text: &str) -> Option<Self> {
                let text = $crate::text::trim(text);
                Self::ALL.iter().copied().find(|v| v.name().eq_ignore_ascii_case(text))
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! keyword_enum {
    ($($variant:ident($display:literal, $shape:ident, $redundant:literal)),* $(,)?) => {
        /// A keyword ability the rules engine knows by name.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Keyword { $($variant),* }

        impl Keyword {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $display),* }
            }

            /// Which arguments follow the keyword.
            pub const fn shape(self) -> KeywordShape {
                match self { $(Self::$variant => KeywordShape::$shape),* }
            }

            /// Whether having the same one twice is the same as having it once.
            pub const fn is_redundant(self) -> bool {
                match self { $(Self::$variant => $redundant),* }
            }

            pub fn from_script(text: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(text))
            }
        }

        impl std::fmt::Display for Keyword {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}
