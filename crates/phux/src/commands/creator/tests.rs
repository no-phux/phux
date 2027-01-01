use super::*;

#[test]
fn a_server_comes_back_only_where_its_folder_is() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    assert!(can_come_back(Path::new("phux2.sock")));
    assert!(can_come_back(&home.path().join("phux2.sock")));
    assert!(!can_come_back(&home.path().join("gone/phux2.sock")));
    Ok(())
}

#[tokio::test]
async fn a_program_that_ends_with_its_input_outlives_the_server_until_that_is_judged()
-> io::Result<()> {
    let (server, here) = UnixStream::pair()?;
    let mut child = start(Path::new("phux2.sock"), OsStr::new("cat"), &[])?;
    let stdin = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    drop(server);
    let (answer, stdin) = pass(here.into_split().0, stdin, LastSaid::default()).await;
    assert_eq!(answer?, 0);
    assert!(!wait_within(&mut child, Duration::from_millis(200)).await);
    drop(stdin);
    assert!(wait_within(&mut child, END_WITHIN).await);
    Ok(())
}

#[tokio::test]
async fn a_program_that_writes_outlives_the_server_until_that_is_judged() -> io::Result<()> {
    let (server, here) = UnixStream::pair()?;
    let mut child = start(Path::new("phux2.sock"), OsStr::new("yes"), &[])?;
    let stdout = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    drop(server);
    let (answer, stdout) = pass_out(stdout, here.into_split().1).await;
    assert!(answer.is_err());
    assert!(!wait_within(&mut child, Duration::from_millis(200)).await);
    drop(stdout);
    assert!(wait_within(&mut child, END_WITHIN).await);
    Ok(())
}

#[tokio::test]
async fn why_the_server_refuses_is_heard_though_it_reads_no_more() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let wrote = home.path().join("wrote");
    let (mut server, here) = UnixStream::pair()?;
    // A write fails, as to a server that is gone. Were the server to shut down
    // its reading side, macOS would take what is written and throw it away.
    let here = here.into_std()?;
    here.shutdown(std::net::Shutdown::Write)?;
    let here = UnixStream::from_std(here)?;
    let script = "echo; : >\"$0\"; exec cat >&2";
    let child = start(
        Path::new("phux2.sock"),
        OsStr::new("sh"),
        &["-c".into(), script.into(), wrote.clone().into()],
    )?;
    let (last, mut ends) = (LastSaid::default(), Ends::new()?);
    let refuses = async move {
        while !wrote.exists() {
            tokio::task::yield_now().await;
        }
        // Until that line had no reader.
        for _ in 0..1000 {
            tokio::task::yield_now().await;
        }
        let why = b"{\"type\":\"creator_refused\",\"why\":[\"full\"]}\n";
        server.write_all(why).await
    };
    let (end, said) = tokio::join!(run_program(child, here, &last, &mut ends), refuses);
    assert!(matches!(end, ProgramEnd::ServerGone));
    assert_eq!(last.refusal().as_deref(), Some("full"));
    said
}
