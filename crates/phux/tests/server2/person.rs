//! What the server takes from the person's own config, and where a terminal
//! goes on.

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::RunState;

use crate::client::Client;
use crate::life::{made, session, sh, shell, state};
use crate::server::{Server, refused};

pub fn configure(home: &Path, text: &str) -> std::io::Result<()> {
    fs::create_dir_all(home.join(".config/phux"))?;
    fs::write(home.join(".config/phux/config.toml"), text)
}

#[test]
fn a_shell_is_the_one_of_the_config() -> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let mine = home.path().join("mine");
    fs::write(&mine, "#!/bin/sh\necho it is mine\nexec /bin/sh\n")?;
    fs::set_permissions(&mine, fs::Permissions::from_mode(0o755))?;
    let text = format!("[defaults]\nshell = \"{}\"\n", mine.display());
    configure(home.path(), &text)?;

    let server = Server::at(home);
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(shell()))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "it is mine");
    Ok(())
}

#[test]
fn it_does_not_start_with_a_broken_config() -> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    configure(home.path(), "[defaults\n")?;
    let said = refused(home.path(), &home.path().join("two"));
    assert!(said.contains("config.toml"), "{said}");
    Ok(())
}

/// Whether something ended its program or the server did.
#[test]
fn a_terminal_goes_on_in_the_directory_it_was_last_in() -> Result<(), Box<dyn Error>> {
    let mut server = Server::new();
    let home = server.home.path().canonicalize()?;
    fs::create_dir(home.join("first"))?;
    fs::create_dir(home.join("second"))?;
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let mut opening = sh();
    opening.block.on_end = phux_core::block::OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));

    let view = client.open_view(block, Some((80, 24)));
    let again = |client: &mut Client| {
        let view = client.mirror.view().and_then(|view| view.block(block));
        let revision = view.map(|block| block.revision).ok_or("no block")?;
        client.done(&Request::run_again(block, revision, None));
        client.until("again", |client| {
            state(client, block) == Some(RunState::Running)
        });
        Ok::<_, &str>(client.open_view(block, Some((80, 24))))
    };
    let told = |client: &Client, name: &str| {
        let view = client.mirror.view();
        let live = view.and_then(|view| view.live_of(block));
        let status = live.and_then(|live| live.status.as_ref());
        let directory = status.and_then(|status| status.directory.clone());
        directory.is_some_and(|directory| Path::new(&directory) == home.join(name))
    };
    client.type_in(view, &format!("cd {}/second\n", home.display()));
    client.until("it is known", |client| told(client, "second"));

    client.type_in(view, "kill -9 $$\n");
    client.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    let view = again(&mut client)?;
    client.type_in(view, "echo in''-${PWD##*/}\n");
    client.shows(view, "in-second");

    client.type_in(view, "cd ../first\n");
    client.until("it is known", |client| told(client, "first"));
    // Time to write it, which is not done all the time.
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    server.restart();
    let mut client = Client::new(&server.socket());
    client.watch(session);
    let view = again(&mut client)?;
    client.type_in(view, "echo in''-${PWD##*/}\n");
    client.shows(view, "in-first");
    Ok(())
}
