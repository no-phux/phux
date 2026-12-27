mod all_hosts;
mod glance_rows;
mod lines;
mod quiet;
mod session_view;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_glance;

pub(crate) use all_hosts::local_hostname;
pub(crate) use session_view::home_relative;

/// [`session_rows`] rendered under the `-l` headers, for tests.
#[cfg(test)]
fn session_lines(
    snapshot: &SessionSnapshot,
    organization: Option<&OrgInventory>,
    resumes: &std::collections::BTreeMap<String, crate::commands::program_resume::ResumeLine>,
) -> Vec<String> {
    let mut table = lines::detail_table();
    table.extend(session_rows(snapshot, organization, resumes));
    table.lines()
}
