use super::*;

/// Version for the resolved executable after opening, or for an old tool
/// which quit before the probe could issue its version query.
pub(in crate::chat) async fn read_version(
    family: devbox_harness::adapter::Family,
    program: &Path,
    folder: &Path,
) -> Option<String> {
    use devbox_harness::adapter::Family;
    let path = std::env::var_os("PATH").unwrap_or_default();
    if !matches!(family, Family::Pi | Family::Omp) {
        return crate::command_path::version(program, &path).await;
    }
    let line = ToolLine {
        tool: host::start::ToolCommand::Program(program.to_str()?.to_owned(), vec![]),
        path: crate::command_path::tool_path(program, &path)
            .into_string()
            .ok(),
        remove: crate::chat::command::REDIRECTS,
    };
    rpc_version(
        family,
        &line,
        folder,
        Instant::now() + Duration::from_secs(5),
    )
    .await
}

/// Ask the admitted command with the same isolation as the capability probe.
pub(in crate::chat) async fn rpc_version(
    family: devbox_harness::adapter::Family,
    line: &ToolLine,
    folder: &Path,
    until: Instant,
) -> Option<String> {
    use devbox_harness::adapter::{self, Family};
    let cwd = prepare(folder).ok()?;
    let (_, probe) = adapter::tool(family).probe(env!("CARGO_PKG_VERSION"));
    let mut variables = probe.variables(folder);
    if family == Family::Omp && matches!(line.tool, host::start::ToolCommand::Program(..)) {
        variables.push(("HOME", cwd.path().as_os_str().to_owned()));
    }
    let shell = Shell {
        line,
        folder: cwd.path(),
        variables,
    };
    let deadline = until.min(Instant::now() + Duration::from_secs(5));
    let ProbeInput::Ran { code, out, err } = shell.once(&["--version".into()], deadline).await
    else {
        return None;
    };
    let needs = if family == Family::Omp {
        adapter::omp::OMP_MIN_VERSION
    } else {
        adapter::pi::PI_MIN_VERSION
    };
    adapter::rpc::probe::version_of(code, &out, &err, needs)
}
