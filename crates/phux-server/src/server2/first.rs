//! The first session, when a client leaves it to the server: it asks for one
//! without a name.

use phux_config::{DEFAULT_SESSION_NAME, FirstSession, NameRng};
use phux_core::block::RESERVED;
use phux_core::resource::{LaunchSpec, TerminalLaunch};
use phux_protocol::v2::client::Apply;
use phux_protocol::v2::{LayoutNode, NewBlock, NewTab, Op, Opaque};
use sha2::{Digest, Sha256};

use super::{COMMAND, CREATOR, OPTIONS, SHELL};

/// What the person's config says of it.
#[derive(Debug)]
pub(super) struct First {
    names: FirstSession,
    /// What it runs, when that is not the shell.
    argv: Option<Vec<String>>,
}

impl First {
    pub(super) fn new(names: FirstSession, shell: &str) -> Self {
        let text = names.command.clone();
        let argv = text.map(|text| vec![shell.to_owned(), "-c".to_owned(), text]);
        Self { names, argv }
    }

    /// Give the session its name, and the shell in it what the config runs
    /// there. The same request comes out the same each time it is sent.
    pub(super) fn choose(&self, ask: &mut Apply) {
        let Op::SessionEnsure { name, tabs, .. } = &mut *ask.op else {
            return;
        };
        if !name.is_empty() {
            return;
        }
        let options = ask.options.as_deref_mut().unwrap_or_default();
        let shell = the_shell(tabs, options);
        let cwd = shell.as_ref().and_then(|(.., launch)| launch.cwd.clone());
        let mut seed = [0; 8];
        seed.copy_from_slice(&ask.operation.as_bytes()[8..]);
        let mut rng = NameRng::seeded(u64::from_be_bytes(seed));
        *name = self.names.name(cwd.as_deref(), &mut rng);
        if RESERVED.contains(&name.as_str()) {
            DEFAULT_SESSION_NAME.clone_into(name);
        }

        let (Some(argv), Some((block, options, mut launch))) = (&self.argv, shell) else {
            return;
        };
        launch.argv.clone_from(argv);
        let (Ok(bytes), Ok(flavor)) = (
            serde_json::to_vec(&LaunchSpec::Terminal(launch)),
            COMMAND.parse(),
        ) else {
            return;
        };
        block.made_by.flavor = flavor;
        block.options_digest = Sha256::digest(&bytes).into();
        *options = Opaque::new(OPTIONS, bytes);
    }
}

/// The one new block, when it is a shell.
fn the_shell<'a>(
    tabs: &'a mut [NewTab],
    options: &'a mut [Opaque],
) -> Option<(&'a mut NewBlock, &'a mut Opaque, TerminalLaunch)> {
    let ([tab], [options]) = (tabs, options) else {
        return None;
    };
    let LayoutNode::Leaf(stack) = &mut tab.layout else {
        return None;
    };
    let [block] = stack.blocks.as_mut_slice() else {
        return None;
    };
    if block.made_by.creator.as_str() != CREATOR || block.made_by.flavor.as_str() != SHELL {
        return None;
    }
    if options.bytes.is_empty() {
        return Some((block, options, TerminalLaunch::default()));
    }
    match serde_json::from_slice(&options.bytes) {
        Ok(LaunchSpec::Terminal(launch)) if launch.argv.is_empty() => {
            Some((block, options, launch))
        }
        _ => None,
    }
}
