//! What the API server says about the signed-in user.

/// One `resourceRules` entry of a `SelfSubjectRulesReview`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceRule {
    /// `verbs`.
    pub verbs: Vec<String>,
    /// `apiGroups`.
    pub api_groups: Vec<String>,
    /// `resources`.
    pub resources: Vec<String>,
    /// `resourceNames`; empty means every object.
    pub resource_names: Vec<String>,
}

/// One `nonResourceRules` entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NonResourceRule {
    /// `verbs`.
    pub verbs: Vec<String>,
    /// `nonResourceURLs`.
    pub urls: Vec<String>,
}

/// A `SelfSubjectRulesReview` answer for one namespace. It has no scope and no source binding:
/// every rule is what applies in `namespace`, from any binding.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RulesReview {
    /// The namespace asked.
    pub namespace: String,
    /// `status.resourceRules`.
    pub resource_rules: Vec<ResourceRule>,
    /// `status.nonResourceRules`.
    pub non_resource_rules: Vec<NonResourceRule>,
    /// `status.incomplete`: the rules may be missing some (the server's own flag).
    pub incomplete: bool,
    /// `status.evaluationError`, verbatim.
    pub evaluation_error: Option<String>,
}

/// A `SelfSubjectReview` answer: who the API server says the caller is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// `userInfo.username`.
    pub username: String,
    /// `userInfo.groups`, as the server lists them.
    pub groups: Vec<String>,
}
