//! What a workspace archive says of its sessions.

/// One session as a workspace archive records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizedSession {
    pub name: String,
    /// Host. `None` prints `local`.
    pub host: Option<String>,
    /// Directory. `None` prints `-`.
    pub directory: Option<String>,
    /// Project tag. `None` prints `-`.
    pub project: Option<String>,
}

/// Stable lines for a workspace archive, sorted by session name.
#[must_use]
pub fn organization_lines(sessions: &[OrganizedSession]) -> Vec<String> {
    let mut rows = sessions.to_vec();
    rows.sort_by(|left, right| left.name.cmp(&right.name));
    rows.into_iter()
        .map(|session| {
            let host = session.host.as_deref().filter(|host| !host.is_empty());
            let directory = session
                .directory
                .as_deref()
                .filter(|directory| !directory.is_empty());
            let project = session
                .project
                .as_deref()
                .filter(|project| !project.is_empty());
            format!(
                "{} host={} directory={} project={}",
                session.name,
                host.unwrap_or("local"),
                directory.unwrap_or("-"),
                project.unwrap_or("-"),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{OrganizedSession, organization_lines};

    #[test]
    fn organization_lines_are_stable() {
        let lines = organization_lines(&[
            OrganizedSession {
                name: "zeta".to_owned(),
                host: None,
                directory: Some("/z".to_owned()),
                project: None,
            },
            OrganizedSession {
                name: "alpha".to_owned(),
                host: Some("edge".to_owned()),
                directory: Some("/a".to_owned()),
                project: Some("api".to_owned()),
            },
        ]);
        assert_eq!(
            lines,
            vec![
                "alpha host=edge directory=/a project=api".to_owned(),
                "zeta host=local directory=/z project=-".to_owned(),
            ]
        );
    }
}
