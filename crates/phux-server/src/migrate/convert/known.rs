//! What 1.x knew of a block and a running 1.x server has no use for: its
//! number, its conversation, who opened it and how to start it.

use super::*;

impl Work<'_> {
    /// Give every block the number people know it by. The next one is above
    /// every number seen, also those of panes that are gone.
    pub(super) fn number(&mut self) {
        let mut wanted: BTreeMap<u32, Vec<(bool, BlockKey)>> = BTreeMap::new();
        let mut seen = 0;
        for block in &self.rows.blocks {
            let old = self.resource(block.key);
            let launch = match old.and_then(|old| old.launch.as_ref()) {
                Some(LaunchSpec::Terminal(launch)) => Some(launch),
                _ => None,
            };
            let live = old.and_then(|old| self.old.numbers.get(&old.key)).copied();
            let number = live.or_else(|| launch?.pane_id);
            let others = launch.and_then(|launch| launch.parent);
            let sane = |number: &u32| *number <= HIGHEST_NUMBER;
            seen = [number, others]
                .into_iter()
                .flatten()
                .filter(sane)
                .fold(seen, u32::max);
            if let Some(number) = number {
                // Of two with one number, the one that runs keeps it.
                let over = !may_run(block);
                wanted.entry(number).or_default().push((over, block.key));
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
        let mut next = seen + 1;
        for block in &mut self.rows.blocks {
            let number = given.get(&block.key).copied().unwrap_or_else(|| {
                next += 1;
                next - 1
            });
            block.alias = Alias(number);
        }
        self.rows.next_alias = Alias(next);
        for (key, from) in lost {
            if let Some(to) = self.block(key).map(|block| block.alias) {
                let block = key.into();
                self.note(Note::Renumbered { block, from, to });
            }
        }
    }

    /// What only a later 1.x knows is kept, and nothing is assumed about it.
    pub(super) fn know_strangers(&mut self) {
        let old = self.old;
        for (key, strange) in &old.strange {
            let key = block_key(*key);
            let holds = self.rows.blocks.iter().any(|b| b.bound_to == Some(key));
            let Some(block) = self.block(key) else {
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
                    self.note(Note::UnknownKind {
                        block: key.into(),
                        kind: kind.clone(),
                    });
                }
                Strange::Launch(_) => self.note(Note::UnknownLaunch { block: key.into() }),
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
                    extra: Extra::new(),
                };
                self.rows.externals.push(external);
            }
            for block in rest {
                self.note(Note::SameConversation {
                    block: (*block).into(),
                    kept_by: (*first).into(),
                });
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
            if text.len() > MAX_OPTIONS_BYTES {
                let block = block.key.into();
                let bytes = text.len();
                notes.push(Note::LargeOptions { block, bytes });
            }
            notes.extend(old_command(old).map(|command| Note::OldCommand {
                block: block.key.into(),
                command,
            }));
            let options = Opaque {
                format: format.into(),
                bytes: Bytes::from(text),
            };
            let saved = None;
            payloads.insert(block.key, Payload { options, saved });
        }
        self.report.notes.extend(notes);
        payloads
    }
}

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
