mod all_hosts;
mod session_view;

#[cfg(test)]
mod tests_glance;

pub(crate) use all_hosts::local_hostname;
pub(crate) use session_view::home_relative;

