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
    let mut child = start(OsStr::new("cat"), &[])?;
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
    let mut child = start(OsStr::new("yes"), &[])?;
    let stdout = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    drop(server);
    let (answer, stdout) = pass_out(stdout, here.into_split().1).await;
    assert!(answer.is_err());
    assert!(!wait_within(&mut child, Duration::from_millis(200)).await);
    drop(stdout);
    assert!(wait_within(&mut child, END_WITHIN).await);
    Ok(())
}
