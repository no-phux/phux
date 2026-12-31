//! Which arguments of a command are targets, for [`super::open`].

use super::Asks;
use crate::commands::agent::AgentAction as Agent;
use crate::commands::agent::resource_session::SessionAction;
use crate::commands::agent::tree::{PageAction, SurfaceAction, TreeAction};
use crate::commands::chat::ChatAction as Chat;
use crate::commands::share::ShareAction;
use crate::commands::{
    Command as C, ForwardAction, GitAction, LuaAction, MissionAction, NO_PARENT, PaneAction,
    ProjectAction, ResourceAction, SlotAction, TagAction,
};

/// The targets of `command`, and whether it answers in JSON.
pub(super) fn of(command: &mut C) -> (Vec<&mut String>, bool) {
    let (target, json) = match command {
        C::Spawn(args) => {
            let parent = args.parent.as_mut().filter(|parent| *parent != NO_PARENT);
            let named = [args.target.as_mut(), args.session.as_mut(), parent];
            return (named.into_iter().flatten().collect(), args.json.json);
        }
        C::Show(args) => {
            let named = [&mut args.target, &mut args.session];
            return (named.into_iter().flatten().collect(), args.json.json);
        }
        C::Mission(args) => {
            let block = match &mut args.action {
                Some(MissionAction::Take { block, .. }) => block.as_mut(),
                _ => None,
            };
            let named = args.session.as_mut().into_iter().chain(block);
            return (named.collect(), args.json);
        }
        C::InsertPane(args) => return (vec![&mut args.target, &mut args.new_pane], args.json),
        C::Mv(args) => {
            // The name of a session that is not there yet is no target.
            let dest = args.dest.as_mut().filter(|_| !args.new_session);
            let named = std::iter::once(&mut args.source).chain(dest);
            return (named.collect(), args.json);
        }
        C::SwapPane(args) => return (vec![&mut args.first, &mut args.second], args.json),
        C::Slot(args) => match &mut args.action {
            SlotAction::Add { pane, to, json } => return (vec![pane, to], *json),
            SlotAction::Out { pane, json, .. }
            | SlotAction::Next { pane, json }
            | SlotAction::Prev { pane, json } => (Some(pane), *json),
        },
        C::Snapshot(args) => (args.session.as_mut(), args.json.json),
        C::Wait(args) => (args.session.as_mut(), args.json.json),
        C::Watch(args) => (args.session.as_mut(), args.json.json),
        C::On(args) => (args.target.as_mut(), false),
        C::SendKeys(args) => (Some(&mut args.target), args.json.json),
        C::Paste(args) => (Some(&mut args.target), args.json.json),
        C::Upload(args) => (Some(&mut args.target), args.json),
        C::Run(args) => (Some(&mut args.target), args.json.json),
        C::Resize(args) => (Some(&mut args.target), args.json.json),
        C::Kill(args) => (args.target.as_mut(), args.json),
        C::Rename(args) => (Some(&mut args.target), args.json.json),
        C::NotifyMode(args) => (Some(&mut args.target), args.json.json),
        C::Lock(args) => (Some(&mut args.target), args.json.json),
        C::Unlock(args) => (Some(&mut args.target), args.json.json),
        C::Rm(args) => (Some(&mut args.target), args.json),
        C::Relaunch(args) => (Some(&mut args.target), args.json),
        C::Take(args) => (Some(&mut args.target), args.json.json),
        C::Give(args) => (Some(&mut args.target), args.json.json),
        C::Signal(args) => (Some(&mut args.target), args.json.json),
        C::Seen(args) => (Some(&mut args.target), args.json.json),
        C::Unseen(args) => (Some(&mut args.target), args.json.json),
        C::Notify(args) => (args.pane.as_mut(), args.json.json),
        C::Ask(args) => (Some(&mut args.target), args.json.json),
        C::Rec(args) => (args.target.as_mut(), args.json.json),
        C::Pane(args) => {
            let PaneAction::Link { target, json } = &mut args.action;
            (target.as_mut(), json.json)
        }
        C::Git(args) => of_git(&mut args.action),
        C::Share(args) => (args.action.share(), args.json),
        C::Resource(args) => match &mut args.action {
            ResourceAction::Show { json, target } => (target.as_mut(), json.json),
            ResourceAction::Wait { json, target, .. }
            | ResourceAction::Methods { json, target } => (Some(target), json.json),
            _ => (None, false),
        },
        C::Tag(args) => match &mut args.action {
            TagAction::Ls { target, json }
            | TagAction::Add { target, json, .. }
            | TagAction::Rm { target, json, .. } => (Some(target), json.json),
        },
        C::Chat(args) => match &mut args.action {
            Chat::Send { chat, json, .. } => (Some(chat), json.json),
            Chat::Read(args) => (Some(&mut args.chat), args.json.json),
            Chat::Add { chat, agent, json } | Chat::Remove { chat, agent, json } => {
                return (vec![chat, agent], json.json);
            }
            Chat::New { .. } | Chat::Invite { .. } | Chat::Join { .. } => (None, false),
        },
        C::Project(args) => match &mut args.action {
            ProjectAction::Link { session, json, .. }
            | ProjectAction::Unlink { session, json, .. } => (Some(session), *json),
            _ => (None, false),
        },
        C::Agent(args) => of_agent(&mut args.action),
        _ => (None, false),
    };
    (target.into_iter().collect(), json)
}

/// The `--remote` of a command that asks one server and is done, and whether
/// it answers in JSON.
pub(super) const fn remote(command: &mut C) -> Option<(&mut Option<String>, bool)> {
    let (remote, json) = match command {
        C::Ls(args) => (&mut args.remote, args.json.json),
        C::Whoami(args) => (&mut args.remote, args.json.json),
        C::Version(args) => (&mut args.remote, args.json.json),
        C::New(args) => (&mut args.remote, args.json),
        // A server is only ended on its own computer, which `kill` says.
        C::Kill(args) if !args.server => (&mut args.remote, args.json),
        C::Rename(args) => (&mut args.remote, args.json.json),
        C::Lock(args) => (&mut args.remote, args.json.json),
        C::Unlock(args) => (&mut args.remote, args.json.json),
        C::Detach(args) => (&mut args.remote, args.json.json),
        C::Upload(args) => (&mut args.remote, args.json),
        C::Download(args) => (&mut args.remote, args.json),
        C::Cp(args) => (&mut args.remote, args.json),
        C::Project(args) => match &mut args.action {
            ProjectAction::Link { json, remote, .. }
            | ProjectAction::Unlink { json, remote, .. } => (remote, *json),
            _ => return None,
        },
        C::Forward(args) => match &mut args.action {
            Some(
                ForwardAction::Ls { json, remote } | ForwardAction::Close { json, remote, .. },
            ) => {
                let is_its_own = remote.remote.is_some();
                (if is_its_own { remote } else { &mut args.remote }, *json)
            }
            None => (&mut args.remote, false),
        },
        _ => return None,
    };
    Some((&mut remote.remote, json))
}

const fn of_git(action: &mut GitAction) -> (Option<&mut String>, bool) {
    match action {
        GitAction::Status { target, json }
        | GitAction::Diff { target, json, .. }
        | GitAction::Log { target, json, .. }
        | GitAction::Branches { target, json }
        | GitAction::Pr { target, json }
        | GitAction::Show { target, json, .. } => (Some(target), json.json),
    }
}

const fn of_agent(action: &mut Agent) -> (Option<&mut String>, bool) {
    match action {
        Agent::Show { target, json } | Agent::Clear { target, json } => (target.as_mut(), *json),
        Agent::Explain { flags } => (flags.target.as_mut(), flags.json),
        Agent::Set { target, flags } => (target.as_mut(), flags.json),
        Agent::Wait { target, flags } => (target.as_mut(), flags.json),
        Agent::Questions { target } => (Some(target), true),
        Agent::NativeCommand { target, flags } => (Some(target), flags.json),
        Agent::Prompt { target, flags, .. } => (Some(target), flags.json),
        Agent::SendKeys { target, flags, .. } => (Some(target), flags.json),
        Agent::Answer { target, flags } => (Some(target), flags.json),
        Agent::Emit { target, flags } => (Some(target), flags.json),
        Agent::Log { target, flags } => (Some(target), flags.json),
        Agent::Session { action } => match action {
            SessionAction::Open { target, json, .. } | SessionAction::Close { target, json } => {
                (Some(target), *json)
            }
        },
        Agent::Tree { action } => match action {
            TreeAction::Snapshot { target, json } | TreeAction::Follow { target, json, .. } => {
                (Some(target), *json)
            }
            TreeAction::Click { args } => (Some(&mut args.target), args.json),
            TreeAction::Open(_) | TreeAction::Publish(_) | TreeAction::Mirror(_) => (None, false),
        },
        Agent::ReportState { target, json, .. }
        | Agent::Surface {
            action: SurfaceAction::Snapshot { target, json, .. },
        } => (Some(target), *json),
        Agent::Page { action } => match action {
            PageAction::Navigate { target, json, .. }
            | PageAction::Click { target, json, .. }
            | PageAction::Drag { target, json, .. }
            | PageAction::Type { target, json, .. }
            | PageAction::Key { target, json, .. }
            | PageAction::Scroll { target, json, .. }
            | PageAction::Paste { target, json, .. }
            | PageAction::Copy { target, json } => (Some(target), *json),
            PageAction::Mirror(_) => (None, false),
        },
        _ => (None, false),
    }
}

/// Whether `command` only shows what is there. What is not listed changes
/// something, so a new command is on the safe side.
pub(super) const fn asks(command: &C) -> Asks {
    let reads = match command {
        C::Snapshot(_)
        | C::Wait(_)
        | C::Watch(_)
        | C::On(_)
        | C::Rec(_)
        | C::Git(_)
        | C::Pane(_) => true,
        C::Mission(args) => matches!(args.action, None | Some(MissionAction::Show { .. })),
        C::Tag(args) => matches!(args.action, TagAction::Ls { .. }),
        C::Share(args) => args.action.only_reads(),
        C::Chat(args) => matches!(args.action, Chat::Read(_)),
        C::Resource(args) => matches!(
            args.action,
            ResourceAction::Show { .. }
                | ResourceAction::Wait { .. }
                | ResourceAction::Methods { .. }
        ),
        C::Agent(args) => matches!(
            args.action,
            Agent::Show { .. }
                | Agent::Explain { .. }
                | Agent::Wait { .. }
                | Agent::Questions { .. }
                | Agent::Log { .. }
                | Agent::Tree {
                    action: TreeAction::Snapshot { .. } | TreeAction::Follow { .. }
                }
                | Agent::Surface {
                    action: SurfaceAction::Snapshot { .. }
                }
        ),
        _ => false,
    };
    if reads { Asks::Read } else { Asks::Change }
}

/// The target of a command that works on this computer and its linked ones
/// alone, and why.
pub(super) fn only_here(command: &C) -> Option<(&str, &'static str, bool)> {
    const STARTS: &str =
        "this starts an agent with the programs, settings and conversations of this computer";
    const SHOWS: &str = "this shows a screen, an app or files of this computer";
    const SESSION: &str = "this takes the name of a session of this computer";
    const LEADS: &str = "a link is made on the computer that it leads to";
    const LETS_IN: &str = "this lets somebody into a chat of this computer";
    let (target, why, json) = match command {
        C::Detach(args) => (args.session.as_ref(), SESSION, args.json.json),
        C::Organize(args) => (args.session.as_ref(), SESSION, args.json.json),
        C::Restore(args) => (args.session.as_ref(), SESSION, args.json),
        C::Web(args) => (args.session.as_ref(), SESSION, false),
        C::Lua(args) => match &args.action {
            LuaAction::Do { session, json, .. } => (session.as_ref(), SESSION, *json),
            _ => return None,
        },
        C::Play(args) => (args.target.as_ref(), SHOWS, args.json.json),
        C::Launch(args) => (
            args.target.as_ref().or(args.session.as_ref()),
            STARTS,
            args.json.json,
        ),
        C::Share(args) => match &args.action {
            ShareAction::Link { name, .. } => (Some(name), LEADS, args.json),
            _ => return None,
        },
        C::Chat(args) => match &args.action {
            Chat::Invite { chat, json, .. } => (Some(chat), LETS_IN, json.json),
            _ => return None,
        },
        C::Mission(args)
            if matches!(
                args.action,
                Some(MissionAction::Start { .. } | MissionAction::Board { with: Some(_) })
            ) =>
        {
            (args.session.as_ref(), STARTS, args.json)
        }
        C::Agent(args) => match &args.action {
            Agent::Start { flags, .. } => (Some(&flags.target), STARTS, flags.json),
            Agent::Fork { target, json, .. } => (Some(target), STARTS, *json),
            _ => return None,
        },
        _ => return None,
    };
    target.map(|target| (target.as_str(), why, json))
}

#[cfg(test)]
mod tests {
    use super::{Asks, C, asks, of, only_here};

    fn parsed(line: &str) -> crate::commands::Command {
        let argv = std::iter::once("phux").chain(line.split(' '));
        crate::parse_cli(argv)
            .ok()
            .and_then(|cli| cli.command)
            .unwrap_or_else(|| panic!("{line} does not parse"))
    }

    #[test]
    fn a_verb_that_takes_targets_says_which_words_they_are() {
        for (line, want) in [
            ("spawn --target box/@1", vec!["box/@1"]),
            ("spawn --session box/work", vec!["box/work"]),
            ("insert-pane box/@1 box/@2", vec!["box/@1", "box/@2"]),
            ("mv box/@1 box/work", vec!["box/@1", "box/work"]),
            ("swap-pane box/@1 box/@2", vec!["box/@1", "box/@2"]),
            ("git status box/@1", vec!["box/@1"]),
            ("upload box/@1 file", vec!["box/@1"]),
            ("rename box/work new", vec!["box/work"]),
            ("resource show box/@1", vec!["box/@1"]),
            ("agent tree snapshot box/@1", vec!["box/@1"]),
            ("chat send box/plan -m hi", vec!["box/plan"]),
            ("chat add box/plan box/@1", vec!["box/@1", "box/plan"]),
            ("ls", vec![]),
        ] {
            let mut command = parsed(line);
            let mut named = of(&mut command).0;
            named.sort();
            assert_eq!(named, want, "{line}");
        }
    }

    /// Something that the argument with these `choices` takes.
    fn any_of(choices: &[&'static str], name: &str) -> &'static str {
        match name {
            "COLSxROWS" => "80x24",
            "ttl" => "5m",
            _ => choices.first().copied().unwrap_or("1"),
        }
    }

    /// `phux VERB` with `box/@1` for each argument that is completed as a target.
    fn lines_with_a_target() -> Vec<Vec<String>> {
        // What else is completed: a host, a theme, a project.
        let other = |path: &str, words: &[&str]| {
            path.starts_with("phux theme")
                || path.starts_with("phux project") && !path.ends_with("link")
                || words.iter().any(|word| word.eq_ignore_ascii_case("host"))
        };
        let mut verbs = Vec::new();
        crate::help_inventory::completers::walk(crate::Cli::spec().root, "phux", &mut verbs);
        let mut lines = Vec::new();
        for (path, meta) in verbs {
            let line = |taken: Option<&str>, flag: Option<&str>| {
                let mut words: Vec<String> = path.split(' ').map(str::to_owned).collect();
                for needed in meta.flags.iter().filter(|flag| flag.required()) {
                    let name = needed.flag.longs.first().copied().unwrap_or_default();
                    words.push(format!("--{name}"));
                    words.push(any_of(needed.choices(), name).to_owned());
                }
                if let Some(flag) = flag {
                    words.extend([format!("--{flag}"), "box/@1".to_owned()]);
                }
                for arg in meta.args {
                    let name = arg.arg.name;
                    if name == "COMMAND" {
                        words.push("--".to_owned());
                    }
                    if taken == Some(name) {
                        words.push("box/@1".to_owned());
                    } else if arg.required() {
                        words.push(any_of(arg.choices(), name).to_owned());
                    }
                }
                words
            };
            for arg in meta.args.iter().filter(|arg| arg.complete().is_some()) {
                if !other(&path, arg.value_names()) && !other(&path, &[arg.arg.name]) {
                    lines.push(line(Some(arg.arg.name), None));
                }
            }
            for flag in meta.flags.iter().filter(|flag| flag.complete().is_some()) {
                if !other(&path, flag.value_name().as_slice()) {
                    lines.push(line(None, flag.flag.longs.first().copied()));
                }
            }
        }
        lines
    }

    #[test]
    fn every_verb_with_a_target_says_where_it_may_be() {
        let lines = lines_with_a_target();
        assert!(lines.len() > 50, "{lines:?}");
        let mut unsaid = Vec::new();
        for line in lines {
            let said = line.join(" ");
            let mut command = match crate::parse_cli(line).map(|cli| cli.command) {
                Ok(Some(command)) => command,
                other => {
                    unsaid.push(format!("{said}: {:?}", other.err()));
                    continue;
                }
            };
            // These open the way there themselves.
            let known = matches!(command, C::Attach(_) | C::Cp(_) | C::Ls(_))
                || only_here(&command).is_some()
                || of(&mut command).0.iter().any(|target| *target == "box/@1");
            if !known {
                unsaid.push(said);
            }
        }
        assert!(unsaid.is_empty(), "{}", unsaid.join("\n"));
    }

    #[test]
    fn a_verb_changes_something_unless_it_is_known_to_read() {
        for line in [
            "snapshot a",
            "git status a",
            "pane link a",
            "tag ls a",
            "agent show a",
            "chat read a",
        ] {
            assert!(asks(&parsed(line)) == Asks::Read, "{line}");
        }
        for line in [
            "kill a",
            "tag add a x",
            "mv a b",
            "spawn --target a",
            "rename a b",
            "rm a",
            "chat send a -m hi",
        ] {
            assert!(asks(&parsed(line)) == Asks::Change, "{line}");
        }
    }

    #[test]
    fn a_verb_that_uses_this_computer_says_why() {
        for line in [
            "launch --target box/@1 claude",
            "agent fork box/@1",
            "play tape.cast box/@1",
            "detach box/@1",
            "web box/@1",
            "lua do --session box/@1 go",
            "chat invite box/@1 Ana",
        ] {
            let command = parsed(line);
            let (target, why, _) = only_here(&command).unwrap_or_default();
            assert_eq!(target, "box/@1", "{line}");
            assert!(why.contains("this computer"), "{line}");
        }
    }
}
