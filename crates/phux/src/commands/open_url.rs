//! `phux open-url`: ask the person typing in this pane to open a link on
//! their own machine (`docs/ssh.md#opening-links`).

/// How a person opens it themselves.
pub(super) fn by_hand(url: &str, host: &str) -> String {
    use phux_client::local_forward::LoopbackLink;
    let port = LoopbackLink::parse(url)
        .or_else(|| LoopbackLink::callback_in(url))
        .map(|link| link.port());
    let open = format!("open it yourself: {url}");
    match port {
        Some(port) => format!(
            "{open}\nto reach port {port} on {host} from your machine, run \
             `phux forward -L {port} --remote {host}` there first"
        ),
        None => open,
    }
}

#[cfg(test)]
mod tests {

}
