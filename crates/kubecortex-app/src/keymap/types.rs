//! The scopes, overlay columns and bottom-bar screen names of the keymap table.

/// Who is listening for a binding. A scope is only asked for when it applies, so the same key
/// can mean different things in different places (`L` opens the logs from the list and from the
/// detail).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Everywhere (the app).
    Anywhere,
    /// Alt+1 to Alt+9 (the shell).
    Contexts,
    /// "Go" keys, outside text fields (the app).
    Go,
    /// The Pods list is showing (the app).
    Pods,
    /// The Deployments list is showing (the app).
    Deployments,
    /// The Nodes list is showing (the app).
    Nodes,
    /// One of the generic lists (`StatefulSets` to Roles), Secrets or Custom resources is showing
    /// (the app).
    Kinds,
    /// A pod's detail is showing (the detail screen).
    PodDetail,
    /// A list whose selected row can be edited as YAML is showing: Pods (no detail open),
    /// Deployments, Nodes or a generic list (the app).
    EditYaml,
    /// The Edit YAML screen is open (the app).
    Editor,
    /// The Pods list or a pod's detail is showing, so `S` opens a shell in the pod (the app).
    Shell,
    /// The command palette is open (the app, for the palette).
    Palette,
    /// The keyboard map is open (the app).
    Overlay,
    /// The Topology canvas is showing (the Topology screen, `keymap/ux.rs`).
    Topology,
    /// `W`, the SRE agent's go key (Wave 34): asked for outside the logs, where `W` wraps lines.
    SreGo,
    /// The SRE agent's issues list is showing (the app).
    Sre,
}

impl Scope {
    /// Whether the scope's keys still work while a modal (the palette, the keyboard map, a
    /// confirmation) is open. The screens' own keys wait: `L` in the palette's input is a
    /// letter, and `Del` behind a confirmation must not ask twice.
    pub(super) const fn works_under_modal(self) -> bool {
        match self {
            Self::Anywhere | Self::Contexts | Self::Palette | Self::Overlay => true,
            Self::Go
            | Self::Pods
            | Self::Deployments
            | Self::Nodes
            | Self::Kinds
            | Self::PodDetail
            | Self::EditYaml
            | Self::Shell
            | Self::Editor
            | Self::Topology
            | Self::SreGo
            | Self::Sre => false,
        }
    }
}

/// The column a binding is listed in on the `?` overlay (the mock's first three groups).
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
    /// The Namespaces list (the generic lists' keys, without a pane).
    Namespaces,
    /// A pod's detail.
    Detail,
    /// The palette's own footer.
    Palette,
}
