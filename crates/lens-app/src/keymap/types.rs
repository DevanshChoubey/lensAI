//! The overlay column and bottom-bar screen names of the keymap table.

/// The column a binding is listed in on the `?` overlay (the mock's three groups).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// "Anywhere".
    Anywhere,
    /// "Go (outside text fields)".
    Go,
    /// "Lists and detail".
    Lists,
}

impl Group {
    /// Every group, in column order.
    pub const ALL: [Self; 3] = [Self::Anywhere, Self::Go, Self::Lists];

    /// The column heading.
    pub fn title(self) -> &'static str {
        match self {
            Self::Anywhere => "Anywhere",
            Self::Go => "Go (outside text fields)",
            Self::Lists => "Lists and detail",
        }
    }
}

/// Where the bottom bar shows a binding (`KEYS` in the mock, one entry per screen).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintOn {
    /// A screen with no keys of its own (the mock's overview).
    Home,
    /// The Pods list.
    Pods,
    /// The Deployments list.
    Deployments,
    /// The Nodes list.
    Nodes,
    /// One of the generic lists (`StatefulSets` to Roles), Secrets or Custom resources.
    Kinds,
    /// A pod's detail.
    Detail,
    /// The palette's own footer.
    Palette,
}
