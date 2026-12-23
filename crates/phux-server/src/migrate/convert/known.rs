//! What 1.x knew of a block and a running 1.x server has no use for: its
//! number, its conversation, who opened it and how to start it.

use super::*;

/// Give every block the number people know it by. The next one is above every
/// number that was given out, also to what is gone. Returns those that could
/// not keep theirs.
pub(super) fn number(old: &Old, rows: &mut Rows) -> Vec<(BlockKey, u32)> {
    let mut wanted = BTreeMap::<u32, Vec<_>>::new();
    let mut seen = Vec::new();
    for block in &rows.blocks {
        let row = old
            .org
            .resource(&ResourceKey::from_bytes(*block.key.as_bytes()));
        let launch = match row.and_then(|row| row.launch.as_ref()) {
            Some(LaunchSpec::Terminal(launch)) => Some(launch),
            _ => None,
        };
        // A live server knows better than what was stored once.
        let live = row.and_then(|row| old.live.numbers.get(&row.key)).copied();
        let stored = launch.and_then(|launch| launch.pane_id);
        seen.extend(stored);
        seen.extend(launch.and_then(|launch| launch.parent));
        if let Some(number) = live.or(stored) {
            // Of two with one number, the one a live server says has it keeps
            // it, then the one that runs.
            let rank = (live.is_none(), !may_run(block));
            wanted.entry(number).or_default().push((rank, block.key));
        }
    }
    let mut given = BTreeMap::new();
    let mut lost = Vec::new();
    for (number, mut blocks) in wanted {
        blocks.sort_unstable();
        let takes = usize::from(number <= HIGHEST_NUMBER && number > 0);
        given.extend(blocks.iter().take(takes).map(|(_, key)| (*key, number)));
        lost.extend(blocks.iter().skip(takes).map(|(_, key)| (*key, number)));
    }
    let is_sane = |number: &u32| *number <= HIGHEST_NUMBER;
    let seen = seen.iter().chain(old.live.numbers.values()).copied();
    let highest = seen.filter(is_sane).max().unwrap_or(0);
    // A store does not say what else was given out.
    let mut next = old.live.next.map_or(highest + 1 + UNSEEN, |next| {
        next.min(HIGHEST_NUMBER).max(highest + 1)
    });
    for block in &mut rows.blocks {
        let number = given.get(&block.key).copied().unwrap_or_else(|| {
            next += 1;
            next - 1
        });
        block.alias = Alias(number);
    }
    rows.next_alias = Alias(next);
    lost
}

impl Work<'_> {
    /// What only a later 1.x knows is kept, and nothing is assumed about it.
    pub(super) fn know_strangers(&mut self) {
        let old = self.old;
        for (key, strange) in &old.strange {
            let key = block_key(*key);
            let holds = self.rows.blocks.iter().any(|b| b.bound_to == Some(key));
            let at = self.names.block(key);
            let Some((block, at)) = self.block(key).zip(at) else {
                continue;
            };
            match strange {
                Strange::Kind { kind, .. } => {
                    block.made_by = unknown_flavor(kind).into();
                    let can_be_bound_to = holds;
                    block.facts = Facts {
                        can_be_bound_to,
                        ..Facts::UNSEEN
                    }
                    .into();
                    let kind = kind.clone();
                    self.note([Note::UnknownKind { block: at, kind }]);
                }
                Strange::Launch(_) => self.note([Note::UnknownLaunch { block: at }]),
            }
        }
    }

    /// Give each conversation the id its agent will name it by.
    pub(super) fn name_conversations(&mut self) {
        let mut same: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for block in &self.rows.blocks {
            if let Some(LaunchSpec::Agent(launch)) =
                self.resource(block.key).and_then(|old| old.launch.as_ref())
                && let Some(native_id) = &launch.native_id
            {
                let started = block.run.as_ref().map(|run| run.started);
                // The one that runs, then the one started last, then the
                // lowest key.
                let rank = (!may_run(block), std::cmp::Reverse(started), block.key);
                let id = conversation_id(&launch.provider, native_id);
                same.entry(id).or_default().push(rank);
            }
        }
        for (id, mut blocks) in same {
            blocks.sort_unstable();
            let keys = blocks.into_iter().map(|(.., key)| key).collect::<Vec<_>>();
            let Some((first, rest)) = keys.split_first() else {
                continue;
            };
            if let Some(block) = self.block(*first) {
                block.external = Some(id.clone());
                let external = External {
                    creator: block.made_by.creator.clone(),
                    id,
                    block: *first,
                    closed: None,
                    last_run: None,
                    last_revision: None,
                    left: None,
                    unshared: false,
                    reach: None,
                    given: false,
                    extra: Extra::new(),
                };
                self.rows.externals.push(external);
            }
            for block in rest {
                let same = self.names.block(*block).zip(self.names.block(*first));
                self.note(same.map(|(block, kept_by)| Note::SameConversation { block, kept_by }));
            }
        }
    }

    /// Say who opened each block, as far as 1.x knew.
    pub(super) fn attribute(&mut self) {
        let org = &self.old.org;
        for block in self.rows.blocks.iter_mut().filter(|block| is_here(block)) {
            let key = ResourceKey::from_bytes(*block.key.as_bytes());
            let Some(old) = org.resource(&key) else {
                continue;
            };
            let Actor {
                principal,
                on_behalf_of,
                ..
            } = &old.provenance.created_by;
            let label = match principal {
                PrincipalId::Credential(name) => Some(name.clone()),
                PrincipalId::Owner | PrincipalId::System => None,
            };
            block.started_by = Attribution {
                party: Party::Principal(principal.clone().into()).into(),
                evidence: Evidence::Imported.into(),
                label,
            }
            .into();
            self.report.on_behalf += usize::from(on_behalf_of.is_some());
        }
    }

    /// How to start each block, in 1.x's own words. Its creator reads them.
    pub(super) fn options(&mut self) -> BTreeMap<BlockKey, Payload> {
        let mut payloads = BTreeMap::new();
        let mut notes = Vec::new();
        for block in &self.rows.blocks {
            let Some(old) = self.resource(block.key) else {
                continue;
            };
            let (format, text) = match self.old.strange.get(&old.key) {
                Some(Strange::Kind { row, .. }) => (ROW, row.clone()),
                Some(Strange::Launch(launch)) => (LAUNCH, launch.clone()),
                // What 1.x would write. A path that is not text can't have
                // come from a store, and then it never started here either.
                None => (
                    LAUNCH,
                    serde_json::to_string(&old.launch.to_row()).unwrap_or_else(|_| "null".into()),
                ),
            };
            if let Some(at) = self.names.block(block.key) {
                if text.len() > MAX_OPTIONS_BYTES {
                    let (block, bytes) = (at.clone(), text.len());
                    notes.push(Note::LargeOptions { block, bytes });
                }
                let command = old_command(old);
                notes.extend(command.map(|command| Note::OldCommand { block: at, command }));
            }
            let options = Opaque {
                format: format.into(),
                bytes: Bytes::from(text),
            };
            let saved = None;
            payloads.insert(block.key, Payload { options, saved });
        }
        self.note(notes);
        payloads
    }
}

/// How many numbers a server may have given out that its store does not know
/// of: to panes that are gone, and to all that is no terminal.
const UNSEEN: u32 = 1000;

/// Numbers above this were given out by nobody: a 1.x server counts up from
/// one. Leaves room to go on.
const HIGHEST_NUMBER: u32 = u32::MAX / 2;

fn may_run(block: &Block) -> bool {
    let run = block.run.as_ref();
    run.is_some_and(|run| run.state.may_be_running() && run.state != RunState::Lost)
}

/// The words that name a `phux` command. A name, a path or anything else a
/// person chose comes after them.
fn old_command(old: &Resource) -> Option<String> {
    let argv = match &old.launch {
        Some(LaunchSpec::Terminal(launch)) => &launch.argv,
        Some(LaunchSpec::Process(launch)) => &launch.argv,
        _ => return None,
    };
    let (program, rest) = argv.split_first()?;
    let program = std::path::Path::new(program).file_name()?.to_str()?;
    let word = |word: &&String| {
        !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
    };
    let words = rest.iter().take_while(word).take(COMMAND_WORDS);
    let named = words.map(String::as_str);
    (program == "phux").then(|| {
        std::iter::once(program)
            .chain(named)
            .collect::<Vec<_>>()
            .join(" ")
    })
}

/// No `phux` command has more words before its arguments, as in `phux agent
/// app run`.
const COMMAND_WORDS: usize = 3;

/// The flavor of a kind nobody here knows. Its true name is in the row that
/// is kept as options.
fn unknown_flavor(kind: &str) -> FlavorRef {
    let fixed = "a fixed name";
    let flavor = kind.replace('_', "-").parse();
    FlavorRef {
        creator: "unknown.v1"
            .parse()
            .unwrap_or_else(|_| unreachable!("{fixed}")),
        flavor: flavor.unwrap_or_else(|_| {
            "unknown"
                .parse()
                .unwrap_or_else(|_| unreachable!("{fixed}"))
        }),
        from: None,
        base: None,
    }
}
