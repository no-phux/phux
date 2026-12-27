/// Write an archive to the file, else print it.
pub(crate) fn write_out(rendered: &str, output: Option<&Path>) -> ExitCode {
    let Some(path) = output else {
        outln!("{rendered}");
        return ExitCode::SUCCESS;
    };
    // Atomic, so an interrupted save never replaces a good archive with a
    // torn one.
    match phux_server::autosave::write_atomic(path, rendered.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => fail(&format!("could not write {}: {err}", path.display())),
    }
}
