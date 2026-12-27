//! The `phux.pane-occupant/v1` record: what runs in a pane, its shell's last
//! command, the icon a program set, and the branch of the pane's folder.

#[cfg(test)]
mod tests {
    use super::*;

    /// A branch that is changed in one pane is told for every pane of that
    /// checkout, and for no other; a folder that is left takes it along.
    #[tokio::test]
    async fn panes_of_one_checkout_change_their_branch_together() -> std::io::Result<()> {
        let repo = tempfile::tempdir()?;
        let elsewhere = tempfile::tempdir()?;
        let checkout = |branch: &str| {
            std::fs::create_dir_all(repo.path().join(".git"))?;
            let head = format!("ref: refs/heads/{branch}\n");
            std::fs::write(repo.path().join(".git/HEAD"), head)
        };
        let state = SharedState::new();
        let panes = [1, 2, 3].map(WireResourceId::new);
        for pane in &panes {
            let shell = Some(PaneOccupant::default());
            state.with_mut(|s| update(s, pane, |seen| seen.occupant = shell));
        }
        let settle = async |at: usize, folder: &std::path::Path| {
            assert!(state.with_mut(|s| settled(s, &panes[at], folder.to_owned())));
            read_branch(state.clone(), panes[at].clone()).await;
        };
        let told = || {
            panes.clone().map(|pane| {
                let scope = Scope::Resource(pane);
                let record = state.with(|s| s.metadata().get(&scope, RESOURCE_PANE_OCCUPANT_KEY));
                let record: serde_json::Value =
                    serde_json::from_slice(&record.unwrap_or_default()).unwrap_or_default();
                record["branch"].as_str().unwrap_or_default().to_owned()
            })
        };

        checkout("main")?;
        settle(0, repo.path()).await;
        settle(1, repo.path()).await;
        settle(2, elsewhere.path()).await;
        assert_eq!(told(), ["main", "main", ""]);
        checkout("work")?;
        settle(1, repo.path()).await;
        assert_eq!(told(), ["work", "work", ""]);
        settle(0, elsewhere.path()).await;
        assert_eq!(told(), ["", "work", ""]);
        Ok(())
    }
}
