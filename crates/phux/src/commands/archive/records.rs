impl From<String> for ImportFailure {
    fn from(reason: String) -> Self {
        Self::Other(reason)
    }
}

impl ImportFailure {
}

impl<'a> PaneSource<'a> {
}
