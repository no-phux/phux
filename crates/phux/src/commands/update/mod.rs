//! `phux update`: the one-command path from the release phux is running to
//! the release phux publishes.
//!
//! Trust boundary:
//!
//! * The artifact's `.sha256` sidecar must carry a minisign signature from a
//!   key compiled into this binary (see [`signature`]), and the download's
//!   digest must equal that signed digest before anything is unpacked.
//! * An lts channel manifest without a valid signature is refused; stable
//!   and next only warn.
//! * Nothing downloaded is executed to decide whether to install it.
//! * Replacement is atomic and permission-preserving (see [`apply`]).
//! * An install phux does not own (Homebrew, Cargo, Nix) gets its native
//!   command instead, and an unrecognized install is refused.
//!
//! `phux upgrade` re-execs the binary on disk; `phux update` puts a new
//! binary there and then calls it so live panes survive.

mod after;
pub(crate) mod apply;
pub(crate) mod channel;
mod desktop;
pub(crate) mod handoff;
mod manifest;
mod model;
mod notice;
mod outcome;
pub(crate) mod progress;
pub(crate) mod release;
pub(crate) mod server_bundle;
pub(crate) mod signature;
pub(crate) mod source;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client_runtime::release::{
    self as shared, Asset, Build, Channel, Entry, Product, Version,
};
use usage::Args;

use self::channel::ChannelArg;
use self::progress::Phase;
use self::release::ReleaseSource;
use self::source::{Install, InstallSource, UnknownReason};
use super::json_err::{self, CliError, codes};
use super::upgrade::all::{Asking, Which};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

pub(crate) use handoff::{Handoff, Served};
pub(crate) use model::*;
pub(crate) use outcome::*;

/// Run one `phux update` against injected effects, so the whole flow is
/// testable with a fake [`ReleaseSource`] and a scratch bin directory.
pub(crate) fn execute(opts: &UpdateOpts, env: &UpdateEnv<'_>) -> Result<Outcome, UpdateError> {
    // An install writes the new name.
    let old = channel::old_name(&env.install);
    let mut outcome = update_cli(opts, env)?;
    outcome.channel_was = old.filter(|old| old.follows() == outcome.plan.channel);
    if !opts.dry_run && matches!(outcome.action, Action::Installed | Action::UpToDate) {
        outcome.renamed = outcome.channel_was;
    }
    if outcome.renamed.is_some() {
        channel::rename(&env.install);
    }
    // Also when the CLI is current: the app comes some minutes after it.
    outcome.desktop = match outcome.action {
        Action::Planned => None,
        Action::Checked => desktop::check(env, &outcome.plan),
        Action::UpToDate if opts.dry_run => desktop::check(env, &outcome.plan),
        Action::RolledBack => desktop::go_back(env, &outcome.plan),
        Action::UpToDate | Action::Installed => desktop::follow(env, &outcome.plan),
    };
    if matches!(outcome.action, Action::Installed | Action::RolledBack) {
        outcome.app_notes.extend(desktop::name_for(env));
    }
    Ok(outcome)
}

fn update_cli(opts: &UpdateOpts, env: &UpdateEnv<'_>) -> Result<Outcome, UpdateError> {
    let install = env.install.clone();
    let current = release::current_version()?;
    apply::recover_before_update(&install, opts)?;
    if opts.rollback {
        return rollback(opts, install, current, env);
    }

    let plan = resolve_plan(opts, env, install, current)?;
    let (action, servers) = if opts.check {
        (Action::Checked, (env.handoff)(Which::Look))
    } else if plan.changes_version() {
        refuse_unpinned_downgrade(&plan)?;
        return install_release(opts, env, plan);
    } else {
        apply::remember_selection(&plan, opts)?;
        // A server may still run the phux of before.
        let which = if opts.no_restart || opts.dry_run {
            Which::Look
        } else {
            Which::Behind
        };
        (Action::UpToDate, (env.handoff)(which))
    };
    Ok(Outcome {
        action,
        plan,
        artifact: None,
        digest: None,
        binaries: Vec::new(),
        backup: None,
        servers,
        desktop: None,
        channel_was: None,
        renamed: None,
        app_notes: Vec::new(),
    })
}

fn resolve_plan(
    opts: &UpdateOpts,
    env: &UpdateEnv<'_>,
    install: Install,
    current: Version,
) -> Result<Plan, UpdateError> {
    let host_target = release::host_target()?;
    let pin = opts.tag.as_deref().map(release::validate_tag).transpose()?;
    let channel = channel::resolve(opts.channel.map(Channel::from), &install);
    if channel.tracks_commits() && pin.is_some() {
        return Err(UpdateError::InvalidTag(format!(
            "`--version` pins a stable tag; omit it when using `--channel {}`",
            channel.as_str()
        )));
    }
    // A marker chooses the feed, never the identity of the running binary.
    let installed = env.installed.clone();
    let follows = channel::resolve(None, &install).as_str();
    let here = format!(
        "installed is phux {}, on the {follows} channel",
        installed.label(current)
    );
    (env.progress)(Phase::Checking(channel));
    let body = manifest::trusted(env, channel);
    let app = body
        .as_deref()
        .ok()
        .and_then(|body| release::published_app(body, channel));
    let published = body.and_then(|body| release::published(&body, channel, host_target));
    // That much is known without the network, and it is what was asked.
    let published = published.map_err(|why| if opts.check { why.beside(&here) } else { why });
    let plan = plan(
        install,
        current,
        &installed,
        channel,
        published,
        pin,
        host_target,
    )?;
    let app = app.filter(|_| !plan.pinned);
    Ok(Plan { app, ..plan })
}

/// Download and verify before touching the live binaries.
fn stage_release(
    env: &UpdateEnv<'_>,
    plan: &Plan,
    artifact: &Asset,
    staging: &apply::Staging,
) -> Result<(PathBuf, String), UpdateError> {
    // Downloads land in staging, removed on every exit path.
    let archive_path = staging.path().join(&artifact.name);
    (env.progress)(Phase::Downloading {
        version: plan.target.tag(),
        dest: archive_path.clone(),
    });
    env.releases.download(&artifact.url, &archive_path)?;
    (env.progress)(Phase::Verifying);

    // The gate: nothing below runs unless a release key signed the digest
    // and the bytes match it.
    let expected = signed_digest(env.releases, env.release_keys, artifact, staging.path())?;
    if let Some(entry) = plan.vouched()
        && entry.sha256 != expected
    {
        return Err(UpdateError::Signature(format!(
            "the {} release manifest publishes {} for {}, but the signed checksum is {expected}",
            plan.channel.as_str(),
            entry.sha256,
            artifact.name
        )));
    }
    let digest = apply::verify_digest(&archive_path, &expected, &artifact.name)?;
    let staged = apply::unpack_verified(&archive_path, &artifact.stem, staging.path())?;

    Ok((staged, digest))
}

/// Download, verify, and (unless `--dry-run`) replace.
fn install_release(
    opts: &UpdateOpts,
    env: &UpdateEnv<'_>,
    plan: Plan,
) -> Result<Outcome, UpdateError> {
    channel::require_system(channel::macos().as_deref())?;
    let bin_dir = plan
        .install
        .bin_dir()
        .ok_or_else(|| {
            UpdateError::Install(format!(
                "{} has no parent directory to install into",
                plan.install.executable.display()
            ))
        })?
        .to_path_buf();
    let artifact = shared::asset(Product::Phux, &plan.target, plan.host_target);
    let staging = apply::Staging::create(&bin_dir)?;

    let (staged, digest) = stage_release(env, &plan, &artifact, &staging)?;

    if opts.dry_run {
        let would_replace: Vec<String> = apply::RELEASE_BINARIES
            .iter()
            .filter(|name| **name == "phux" || bin_dir.join(name).exists())
            .map(|name| (*name).to_owned())
            .collect();
        return Ok(Outcome {
            action: Action::Planned,
            plan,
            artifact: Some(artifact),
            digest: Some(digest),
            binaries: would_replace,
            backup: None,
            servers: Vec::new(),
            desktop: None,
            channel_was: None,
            renamed: None,
            app_notes: Vec::new(),
        });
    }

    (env.progress)(Phase::Installing);
    let replaced =
        apply::replace_binaries(&bin_dir, &staged, &plan.current.to_string(), plan.channel)?;
    // Before the handoff, so the server re-execs through the new bundle. A
    // failure leaves the server on the CLI binary, which still works.
    if let Some(root) = &env.server_bundle
        && let Err(err) = server_bundle::install(
            env.releases,
            env.release_keys,
            &artifact,
            &plan.target,
            root,
        )
        && !opts.json
    {
        warn!("phux Server.app was not updated ({err}); the server runs from the CLI binary");
    }
    let servers = hand_off(opts, env);

    Ok(Outcome {
        action: Action::Installed,
        plan,
        artifact: Some(artifact),
        digest: Some(digest),
        binaries: replaced.binaries,
        backup: Some(replaced.backup),
        servers,
        desktop: None,
        channel_was: None,
        renamed: None,
        app_notes: Vec::new(),
    })
}

/// Hand the running servers off to the binary now on disk, unless
/// `--no-restart` asked to leave them running.
fn hand_off(opts: &UpdateOpts, env: &UpdateEnv<'_>) -> Vec<Served> {
    if opts.no_restart {
        return vec![Served {
            socket: phux_config::socket::default_socket_path(),
            is_usual: true,
            went: Handoff::Skipped,
        }];
    }
    (env.progress)(Phase::HandingOff);
    (env.handoff)(Which::Every)
}

/// Download `artifact`'s `.sha256` sidecar and its `.minisig` into `staging`
/// and return the digest a release key signed. A signature that cannot be
/// fetched refuses like one that does not verify: an unsigned release is
/// never installed.
fn signed_digest(
    releases: &dyn ReleaseSource,
    release_keys: &[&str],
    artifact: &Asset,
    staging: &std::path::Path,
) -> Result<String, UpdateError> {
    let sidecar_path = staging.join(format!("{}.sha256", artifact.name));
    releases.download(&artifact.sidecar_url(), &sidecar_path)?;
    let signature_path = staging.join(format!("{}.sha256.minisig", artifact.name));
    releases
        .download(&artifact.signature_url(), &signature_path)
        .map_err(|err| {
            UpdateError::Signature(format!(
                "no signature for {} could be fetched ({err}); an unsigned release is \
                 never installed",
                artifact.name
            ))
        })?;
    let read = |path: &std::path::Path| {
        std::fs::read(path).map_err(|err| {
            UpdateError::Checksum(format!("could not read {}: {err}", path.display()))
        })
    };
    signature::signed_digest(
        &read(&sidecar_path)?,
        &read(&signature_path)?,
        &artifact.name,
        release_keys,
    )
}

/// The build this process is: its stable version, or the commit it was
/// compiled from on next or blood.
pub(crate) fn own_build() -> Result<Build, UpdateError> {
    let version = release::current_version()?;
    Ok(
        phux_config::build_name::sha().map_or(Build::Stable(version), |sha| {
            channel::built_for().build(version, sha)
        }),
    )
}

/// Restore the binaries saved by the previous update. The handoff runs here
/// too, so the running server goes back to the previous image;
/// `--no-restart` suppresses it as on the way forward.
fn rollback(
    opts: &UpdateOpts,
    install: Install,
    current: Version,
    env: &UpdateEnv<'_>,
) -> Result<Outcome, UpdateError> {
    let bin_dir = install
        .bin_dir()
        .ok_or_else(|| {
            UpdateError::NoBackup(format!(
                "{} has no parent directory to look for a backup in",
                install.executable.display()
            ))
        })?
        .to_path_buf();
    let installed = env.installed.clone();
    let restored = apply::rollback(&bin_dir)?;
    let version = Version::parse(&restored.version).unwrap_or(current);
    let target = restored.commit.unwrap_or(Build::Stable(version));
    // Back to the bundle kept for the restored build, when it is still
    // there. `version_dir` refuses a sha that is not one.
    if let Some(root) = &env.server_bundle
        && let Some(release) = server_bundle::version_dir(&target)
        && root.join("Versions").join(&release).is_dir()
    {
        let _ = server_bundle::point_current(root, &release);
    }
    let plan = Plan {
        install,
        current,
        channel: restored.channel.unwrap_or_else(|| target.channel()),
        latest: None,
        change: VersionChange::between(target != installed, false),
        installed,
        restored_version: Some(version),
        target,
        pinned: false,
        app: None,
        host_target: release::host_target().unwrap_or("unknown"),
    };
    let servers = hand_off(opts, env);
    Ok(Outcome {
        action: Action::RolledBack,
        plan,
        artifact: None,
        digest: None,
        binaries: restored.binaries,
        backup: None,
        servers,
        desktop: None,
        channel_was: None,
        renamed: None,
        app_notes: Vec::new(),
    })
}

/// `phux update` — check for, download, verify, and install a newer phux,
/// then hand a running server off to it.
pub(crate) fn run_update(opts: &UpdateOpts, socket: Option<&Path>) -> ExitCode {
    let probe = match source::Probe::from_process() {
        Ok(probe) => probe,
        Err(err) => {
            return json_err::Refusal::new(
                codes::INTERNAL_ERROR,
                format!("could not resolve this binary's own path: {err}"),
                "phux update needs to know which file it would replace".to_owned(),
                EXIT_FAILURE,
            )
            .emit(opts.json);
        }
    };
    let install = source::detect(&probe);

    // Refuse a mutation of an install phux does not own before any network
    // traffic; `--check` may always report.
    if !opts.check
        && let Some(refusal) = Refusal::of(install.source)
    {
        let err = CliError::new(
            refusal.code(),
            refusal.message(&install),
            Refusal::remedy(&install),
        );
        return json_err::emit(opts.json, &err, EXIT_USAGE);
    }

    let asking = Asking {
        named: socket,
        bin_dir: install.bin_dir().map(Path::to_path_buf),
        quiet: opts.json,
    };
    let handoff = |which| asking.go(which);
    let terminal = progress::TerminalProgress::default();
    let shown = progress::TerminalProgress::wanted(opts.json);
    let report = |phase: Phase| {
        if shown {
            terminal.report(phase);
        }
    };
    let named = if phux_config::instance::is_dev_build() {
        Vec::new()
    } else {
        desktop::mend(install.bin_dir(), opts)
    };
    let desktop =
        desktop::installed(install.bin_dir()).filter(|_| !phux_config::instance::is_dev_build());
    let left_alone = desktop
        .is_none()
        .then(|| desktop::left_alone(install.bin_dir()))
        .flatten();
    let installed = match own_build() {
        Ok(installed) => installed,
        Err(err) => return err.report(opts.json),
    };
    let env = UpdateEnv {
        releases: &release::NetworkReleaseSource::new(opts.check),
        handoff: &handoff,
        progress: &report,
        install,
        installed,
        release_keys: signature::RELEASE_KEYS,
        server_bundle: phux_config::server_bundle::root()
            .filter(|_| !phux_config::instance::is_dev_build()),
        desktop,
    };

    let result = execute(opts, &env).map(|mut outcome| {
        outcome.desktop = outcome.desktop.or(left_alone);
        outcome.app_notes.splice(0..0, named.iter().cloned());
        outcome
    });
    if shown {
        terminal.finish();
    }
    match result {
        Ok(outcome) => {
            let shadow = std::env::var_os("PATH")
                .and_then(|path| shadowing_phux(&outcome.plan.install, &path));
            if let Err(err) = print_outcome(&outcome, shadow.as_deref(), opts.json) {
                return json_err::Refusal::new(
                    codes::JSON_SERIALIZE,
                    format!("could not render the update document: {err}"),
                    "report this at https://github.com/no-phux/phux/issues".to_owned(),
                    EXIT_FAILURE,
                )
                .emit(true);
            }
            reconcile_installed(outcome.action, opts.json, |print| {
                super::service::reconcile_after_update(print);
            });
            if outcome.action == Action::Installed && !opts.json {
                after::ask(&outcome.plan.install.executable);
            }
            outcome.status()
        }
        Err(err) => {
            for note in named.iter().filter(|_| !opts.json) {
                eprintln!("{}", outcome::about_the_app(note));
            }
            err.report(opts.json)
        }
    }
}

/// Print the update result and any stale binary shadowing it on PATH.
fn print_outcome(
    outcome: &Outcome,
    shadow: Option<&std::path::Path>,
    json: bool,
) -> Result<(), serde_json::Error> {
    if json {
        let mut document = outcome.document();
        document["path_shadowed_by"] = shadow.map(|path| path.display().to_string()).into();
        outln!("{}", serde_json::to_string_pretty(&document)?);
        return Ok(());
    }
    for line in outcome.lines() {
        outln!("{line}");
    }
    if let Some(path) = shadow {
        outln!("{}", shadow_warning(path, &outcome.plan.install.executable));
    }
    Ok(())
}

/// The first `phux` on `PATH`, when it is not the binary this command
/// maintains. A stale `cargo install` or version-manager shim ahead of the
/// release install makes every update look like it did nothing.
fn shadowing_phux(install: &Install, path: &std::ffi::OsStr) -> Option<PathBuf> {
    if install.source != InstallSource::DirectRelease {
        return None;
    }
    let ours = std::fs::canonicalize(&install.executable).ok()?;
    let first = std::env::split_paths(path)
        .map(|dir| dir.join("phux"))
        .find(|candidate| phux_config::is_executable(candidate))?;
    let resolved = std::fs::canonicalize(&first).ok()?;
    (resolved != ours).then_some(first)
}

fn shadow_warning(shadow: &std::path::Path, ours: &std::path::Path) -> String {
    format!(
        "warning:  `phux` on your PATH is {} first, not {}\n  \
         remove the stale copy or put {} earlier on PATH (`which -a phux` lists them)",
        shadow.display(),
        ours.display(),
        ours.parent().unwrap_or(ours).display()
    )
}

/// Reconcile every successful install while keeping machine output silent.
fn reconcile_installed(action: Action, json: bool, reconcile: impl FnOnce(bool)) {
    if action == Action::Installed {
        reconcile(!json);
    }
}

/// Run `phux update` as parsed.
pub(crate) fn run(args: crate::commands::UpdateArgs, socket: Option<&Path>) -> ExitCode {
    let crate::commands::UpdateArgs { opts } = args;
    if opts.after {
        return source::Probe::from_process().map_or(ExitCode::SUCCESS, |probe| {
            after::say(&source::detect(&probe))
        });
    }
    if opts.notice {
        return notice::say();
    }
    run_update(&opts, socket)
}

#[cfg(test)]
mod tests;
