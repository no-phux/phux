//! What may happen next, as small numbers: a pick is resolved against the
//! records of the moment, so a shorter history still means something.

use phux_core::block::Side;
use proptest::prelude::*;

use super::heirs::{Heir, Wrong};
use super::later::{Later, Wait};

/// Which of several. Past [`GHOSTS`] it is one that is gone.
#[derive(Debug, Clone, Copy)]
pub struct Pick(pub u8);

const GHOSTS: u8 = 240;

impl Pick {
    pub fn of<T: Copy>(self, here: &[T], gone: &[T]) -> Option<T> {
        let from = |all: &[T]| (!all.is_empty()).then(|| all[usize::from(self.0) % all.len()]);
        if self.0 >= GHOSTS && !gone.is_empty() {
            return from(gone);
        }
        from(here)
    }

    /// Counted from the latest.
    pub fn latest(self, len: usize) -> Option<usize> {
        (len > 0).then(|| len - 1 - usize::from(self.0) % len)
    }
}

/// Who asks.
#[derive(Debug, Clone, Copy)]
pub enum Who {
    Owner,
    Device(u8),
    /// A block, as the server confirmed it.
    Block(Pick),
    /// A credential that stands in for the owner.
    Delegate,
}

/// Who says what only a creator or the server may.
#[derive(Debug, Clone, Copy)]
pub enum Voice {
    Creator,
    Server,
    /// Another live registration of the same creator, if it has one.
    Sibling,
    /// The same creator's earlier registration, still talking.
    Earlier,
    OtherCreator,
    Client,
}

#[derive(Debug, Clone, Copy)]
pub enum Acts {
    Default,
    Unknown,
    Shared,
    For(Pick),
}

#[derive(Debug, Clone, Copy)]
pub enum Start {
    Yes,
    Later,
    Already,
}

#[derive(Debug, Clone)]
pub struct New {
    pub maker: u8,
    pub facts: u8,
    pub start: Start,
    pub keep: bool,
    pub name: Option<u8>,
    pub bound: Option<Pick>,
    pub runs_in: Option<Pick>,
    pub acts: Acts,
    pub id: Option<u8>,
    pub private: bool,
}

/// A block with nothing special about it.
pub const PLAIN: New = New {
    maker: 0,
    facts: 0,
    start: Start::Yes,
    keep: false,
    name: None,
    bound: None,
    runs_in: None,
    acts: Acts::Default,
    id: None,
    private: false,
};

/// Where the block runs.
#[derive(Debug, Clone, Copy)]
pub enum On {
    Here,
    /// Made on another host.
    There(u8),
    /// Already there; only shown here.
    Borrowed(u8, Pick),
}

#[derive(Debug, Clone)]
pub enum At {
    /// No session: that of the block it belongs to, else the first.
    NewTab(Option<Pick>, Option<u8>),
    Beside(Pick, Side, Option<u16>),
    Stack(Pick),
    Edge(Pick, Side),
    InsteadOf(Pick),
    Off(Option<Pick>, u8),
    /// Drawn in another block's spot; the one it belongs to if left out.
    With(Option<Pick>),
}

/// A tab to make: one stack per entry, side by side.
#[derive(Debug, Clone)]
pub struct Tab {
    pub stacks: Vec<Vec<New>>,
    pub front: u8,
    pub locked: bool,
    pub name: Option<u8>,
}

#[derive(Debug, Clone, Copy)]
pub enum Target {
    Block(Pick),
    Tab(Pick),
    Session(Pick),
}

#[derive(Debug, Clone, Copy)]
pub enum Which {
    Current,
    Earlier,
    Next,
}

#[derive(Debug, Clone, Copy)]
pub enum Word {
    Started,
    Resumed,
    /// 0: exited, 1: finished, 2: never started, 3: nobody saw.
    Ended(u8),
    Lost,
    /// What it saved, or that there is nothing any more.
    Saved(bool),
    /// The server asks once more for a start.
    Again,
    /// The server gives the run to a registration that proved it is its own.
    Proved,
}

/// How a request sent again differs from the first.
#[derive(Debug, Clone, Copy)]
pub enum Again {
    Same,
    OtherOp,
    OtherCaller,
}

#[derive(Debug, Clone)]
pub enum Act {
    Session {
        name: u8,
        ephemeral: bool,
        ensure: bool,
        tabs: Vec<Tab>,
    },
    SessionRename(Pick, u8),
    SessionMove(Pick, Option<Pick>),
    Lifetime(Pick, bool),
    Project(Pick, Option<u8>),
    Accept(Pick, bool),
    TabOpen(Pick, Option<u8>, Tab),
    TabRename(Pick, Option<u8>),
    Lock(Pick, bool),
    TabMove(Pick, Pick, u8),
    Open(New, At, On, Voice),
    Place(Pick, At),
    Swap(Pick, Pick),
    Divider(Pick, Pick, u16),
    Front(Pick),
    Rename(Pick, Option<u8>),
    Reach(Pick, bool),
    ActsFor(Pick, Acts, Voice),
    Rebind(Pick, Option<Pick>, Option<Pick>, Voice),
    Facts(Pick, u8),
    /// 0: it ended, 1: it never started, 2: archived, 3: not shared.
    Withdraw(Pick, u8, Voice),
    /// Ids nobody can miss are forgotten, after 90 days if it says so, and once
    /// the answers kept for retries are gone.
    ForgetIds(bool, u8),
    /// A client of 1.x sends the whole layout of a session: its tabs turned
    /// round this far, one block fewer, one tab more; as it is or was.
    Arrange {
        session: Pick,
        turn: u8,
        without: Option<Pick>,
        apart: Option<Pick>,
        stale: bool,
        /// An entry of another host it brings in, or points elsewhere.
        entry: Option<u8>,
    },
    Close {
        target: Target,
        undo: u8,
        only_if_empty: bool,
        force: bool,
    },
    UndoClose(Option<Pick>),
    /// The clock runs to the end of a close, or almost.
    Expire(Pick, bool),
    Stop(Pick, Which, bool),
    RunAgain(Pick, bool),
    Undo(Pick),
    Report(Pick, Word, Which, Voice),
    Retry(Pick, Again),
    /// Forget receipts, keeping this many.
    Forget(u8),
    /// The server stops, in any state, and another starts. The creators in
    /// the mask register again at once.
    Restart(u8, bool),
    /// A creator's program dies, or only its connection.
    CreatorGone(u8, bool),
    /// It registers again, beside what it has or in place of it.
    CreatorBack(u8, bool),
    /// One of a creator's registrations goes, the newest or the oldest; what
    /// it held may be taken over.
    RegistrationGone(u8, bool),
    /// The store holds a long row of blocks, each bound to the one before:
    /// this many below a block.
    Chain(Pick, u8),
    /// One more at the end of the longest row: a new block, or one that is
    /// here with all that is bound to it.
    Deepen(Option<Pick>),
    /// A newer build had this store and wrote things this one does not know.
    Newer(u8, Pick),
    /// Something 1.x left: a remote entry nobody can match, or a session
    /// nobody accepted.
    Import(Option<Pick>, bool),
    /// A host link carries one message.
    Mail(Pick),
    Heir(Heir),
    Later(Later),
}

/// One thing that happens on one host.
#[derive(Debug, Clone)]
pub struct Step {
    pub host: u8,
    pub who: Who,
    /// What the caller's grant refuses, if anything: a verb and a record.
    pub barred: Option<(u8, Target)>,
    pub act: Act,
}

/// Half the picks are among the first few, so histories come back to the same
/// records and do more to them.
fn pick() -> impl Strategy<Value = Pick> {
    prop_oneof![0..3_u8, any::<u8>()].prop_map(Pick)
}

fn often<T: Strategy>(some: T) -> impl Strategy<Value = Option<T::Value>>
where
    T::Value: Clone,
{
    prop_oneof![1 => Just(None), 2 => some.prop_map(Some)]
}

/// One time in three.
fn sometimes<T: Strategy>(some: T) -> impl Strategy<Value = Option<T::Value>>
where
    T::Value: Clone,
{
    prop_oneof![2 => Just(None), 1 => some.prop_map(Some)]
}

fn rarely<T: Strategy>(some: T) -> impl Strategy<Value = Option<T::Value>>
where
    T::Value: Clone,
{
    prop_oneof![5 => Just(None), 1 => some.prop_map(Some)]
}

/// Names come from a few, so they collide. Zero is no name at all.
fn name() -> impl Strategy<Value = u8> {
    prop_oneof![40 => 1..5_u8, 1 => Just(0_u8)]
}

fn side() -> impl Strategy<Value = Side> {
    prop::sample::select(vec![Side::Right, Side::Left, Side::Above, Side::Below])
}

fn who() -> impl Strategy<Value = Who> {
    prop_oneof![
        4 => Just(Who::Owner),
        2 => (0..3_u8).prop_map(Who::Device),
        3 => pick().prop_map(Who::Block),
        1 => Just(Who::Delegate),
    ]
}

fn voice() -> impl Strategy<Value = Voice> {
    prop_oneof![
        8 => Just(Voice::Creator),
        4 => Just(Voice::Server),
        2 => Just(Voice::Sibling),
        1 => Just(Voice::Earlier),
        1 => Just(Voice::OtherCreator),
        1 => Just(Voice::Client),
    ]
}

fn acts() -> impl Strategy<Value = Acts> {
    prop_oneof![
        6 => Just(Acts::Default),
        1 => Just(Acts::Unknown),
        1 => Just(Acts::Shared),
        2 => pick().prop_map(Acts::For),
    ]
}

fn new() -> impl Strategy<Value = New> {
    let start = prop_oneof![
        4 => Just(Start::Yes),
        1 => Just(Start::Later),
        3 => Just(Start::Already),
    ];
    let facts = prop_oneof![8 => Just(0_u8), 1 => 1..5_u8];
    let maker = prop_oneof![5 => Just(0_u8), 4 => Just(1_u8), 1 => Just(2_u8)];
    let first = (maker, facts, start, any::<bool>(), rarely(name()));
    let links = (
        sometimes(pick()),
        rarely(pick()),
        acts(),
        sometimes(0..3_u8),
    );
    (first, links, prop::bool::weighted(0.1)).prop_map(
        |((maker, facts, start, keep, name), (bound, runs_in, acts, id), private)| New {
            maker,
            facts,
            start,
            keep,
            name,
            bound,
            runs_in,
            acts,
            id,
            private,
        },
    )
}

fn at() -> impl Strategy<Value = At> {
    prop_oneof![
        4 => (often(pick()), rarely(0..4_u8)).prop_map(|(s, i)| At::NewTab(s, i)),
        4 => (pick(), side(), rarely(1..10_000_u16)).prop_map(|(b, s, p)| At::Beside(b, s, p)),
        2 => pick().prop_map(At::Stack),
        1 => (pick(), side()).prop_map(|(t, s)| At::Edge(t, s)),
        1 => pick().prop_map(At::InsteadOf),
        3 => (sometimes(pick()), 0..4_u8).prop_map(|(s, w)| At::Off(s, w)),
        3 => rarely(pick()).prop_map(At::With),
    ]
}

fn tab() -> impl Strategy<Value = Tab> {
    let stack = prop::collection::vec(new(), 1..3);
    let stacks = prop::collection::vec(stack, 1..3);
    (stacks, 0..3_u8, prop::bool::weighted(0.2), rarely(name())).prop_map(
        |(stacks, front, locked, name)| Tab {
            stacks,
            front,
            locked,
            name,
        },
    )
}

fn target() -> impl Strategy<Value = Target> {
    prop_oneof![
        3 => pick().prop_map(Target::Block),
        3 => pick().prop_map(Target::Tab),
        2 => pick().prop_map(Target::Session),
    ]
}

fn which() -> impl Strategy<Value = Which> {
    prop_oneof![8 => Just(Which::Current), 1 => Just(Which::Earlier), 2 => Just(Which::Next)]
}

fn word() -> impl Strategy<Value = Word> {
    prop_oneof![
        3 => Just(Word::Started),
        2 => Just(Word::Resumed),
        3 => (0..4_u8).prop_map(Word::Ended),
        1 => Just(Word::Lost),
        1 => any::<bool>().prop_map(Word::Saved),
        3 => Just(Word::Again),
        2 => Just(Word::Proved),
    ]
}

fn later() -> impl Strategy<Value = Later> {
    let again = prop_oneof![1 => Just(Ok(())), 2 => any::<bool>().prop_map(Err)];
    let wait = prop_oneof![
        2 => Just(Wait::No),
        3 => prop_oneof![Just(1), Just(99)].prop_map(Wait::Long),
        1 => Just(Wait::Almost),
        1 => Just(Wait::Answers),
    ];
    (pick(), sometimes(any::<bool>()), wait, again).prop_map(|(block, chosen, wait, again)| Later {
        block,
        chosen,
        wait,
        again,
    })
}

fn heir() -> impl Strategy<Value = Heir> {
    let wrong = prop_oneof![Just(Wrong::Same), Just(Wrong::Away), Just(Wrong::Asks)];
    let says = prop_oneof![
        3 => word().prop_map(Ok),
        1 => (0..4_u8).prop_map(Err),
    ];
    (
        pick(),
        any::<bool>(),
        prop::bool::weighted(0.3),
        any::<bool>(),
        rarely(wrong),
        says,
    )
        .prop_map(|(run, stopped, restarted, gone, wrong, says)| Heir {
            run,
            stopped,
            restarted,
            gone,
            wrong,
            says,
        })
}

/// Making sessions, tabs and blocks.
fn making() -> impl Strategy<Value = Act> {
    let on = prop_oneof![
        8 => Just(On::Here),
        2 => (1..3_u8).prop_map(On::There),
        1 => (1..3_u8, pick()).prop_map(|(h, b)| On::Borrowed(h, b)),
    ];
    let tabs = prop::collection::vec(tab(), 0..3);
    prop_oneof![
        3 => (name(), any::<bool>(), prop::bool::weighted(0.3), tabs).prop_map(
            |(name, ephemeral, ensure, tabs)| Act::Session { name, ephemeral, ensure, tabs }
        ),
        2 => (pick(), rarely(0..4_u8), tab()).prop_map(|(s, i, t)| Act::TabOpen(s, i, t)),
        10 => (new(), at(), on, voice()).prop_map(|(n, a, o, v)| Act::Open(n, a, o, v)),
    ]
}

/// Moving and naming what is there.
fn organizing() -> impl Strategy<Value = Act> {
    prop_oneof![
        8 => (pick(), at()).prop_map(|(b, a)| Act::Place(b, a)),
        2 => (pick(), pick()).prop_map(|(a, b)| Act::Swap(a, b)),
        1 => (pick(), pick(), 1..10_000_u16).prop_map(|(a, b, s)| Act::Divider(a, b, s)),
        1 => pick().prop_map(Act::Front),
        1 => (pick(), often(name())).prop_map(|(b, n)| Act::Rename(b, n)),
        1 => (pick(), any::<bool>()).prop_map(|(b, r)| Act::Reach(b, r)),
        2 => (pick(), name()).prop_map(|(s, n)| Act::SessionRename(s, n)),
        2 => (pick(), often(pick())).prop_map(|(s, b)| Act::SessionMove(s, b)),
        2 => (pick(), any::<bool>()).prop_map(|(s, e)| Act::Lifetime(s, e)),
        1 => (pick(), often(name())).prop_map(|(s, p)| Act::Project(s, p)),
        1 => (pick(), any::<bool>()).prop_map(|(s, o)| Act::Accept(s, o)),
        1 => (pick(), often(name())).prop_map(|(t, n)| Act::TabRename(t, n)),
        3 => (pick(), prop::bool::weighted(0.7)).prop_map(|(t, l)| Act::Lock(t, l)),
        3 => (pick(), pick(), 0..4_u8).prop_map(|(t, s, i)| Act::TabMove(t, s, i)),
        3 => (
            (pick(), 0..3_u8, sometimes(pick()), sometimes(pick())),
            prop::bool::weighted(0.1),
            sometimes(0..6_u8),
        )
            .prop_map(|((session, turn, without, apart), stale, entry)| Act::Arrange {
                session,
                turn,
                without,
                apart,
                stale,
                entry,
            }),
    ]
}

fn ending() -> impl Strategy<Value = Act> {
    prop_oneof![
        9 => (target(), 0..4_u8, prop::bool::weighted(0.1), prop::bool::weighted(0.2)).prop_map(
            |(target, undo, only_if_empty, force)| Act::Close { target, undo, only_if_empty, force }
        ),
        4 => often(pick()).prop_map(Act::UndoClose),
        6 => (pick(), prop::bool::weighted(0.1)).prop_map(|(c, e)| Act::Expire(c, e)),
        3 => (pick(), which(), any::<bool>()).prop_map(|(b, r, f)| Act::Stop(b, r, f)),
        5 => (pick(), prop::bool::weighted(0.1)).prop_map(|(b, o)| Act::RunAgain(b, o)),
    ]
}

/// What creators and other hosts say.
fn hearing() -> impl Strategy<Value = Act> {
    prop_oneof![
        8 => (pick(), word(), which(), voice()).prop_map(|(b, w, r, v)| Act::Report(b, w, r, v)),
        1 => (pick(), acts(), voice()).prop_map(|(b, a, v)| Act::ActsFor(b, a, v)),
        3 => (pick(), often(pick()), often(pick()), voice())
            .prop_map(|(b, p, r, v)| Act::Rebind(b, p, r, v)),
        2 => (pick(), 0..5_u8).prop_map(|(b, f)| Act::Facts(b, f)),
        2 => (pick(), 0..4_u8, voice()).prop_map(|(b, w, v)| Act::Withdraw(b, w, v)),
        1 => (prop::bool::weighted(0.8), 0..4_u8).prop_map(|(d, n)| Act::ForgetIds(d, n)),
    ]
}

/// What happens to the server, its store and its creators.
fn upheaval() -> impl Strategy<Value = Act> {
    let again = prop_oneof![
        5 => Just(Again::Same),
        1 => Just(Again::OtherOp),
        1 => Just(Again::OtherCaller),
    ];
    prop_oneof![
        5 => (pick(), again).prop_map(|(o, a)| Act::Retry(o, a)),
        1 => (0..6_u8).prop_map(Act::Forget),
        2 => (0..8_u8, any::<bool>()).prop_map(|(b, p)| Act::Restart(b, p)),
        2 => (0..3_u8, any::<bool>()).prop_map(|(c, d)| Act::CreatorGone(c, d)),
        4 => (0..3_u8, any::<bool>()).prop_map(|(c, b)| Act::CreatorBack(c, b)),
        2 => (0..3_u8, any::<bool>()).prop_map(|(c, n)| Act::RegistrationGone(c, n)),
        3 => (0..18_u8, pick()).prop_map(|(w, p)| Act::Newer(w, p)),
        1 => (often(pick()), any::<bool>()).prop_map(|(s, p)| Act::Import(s, p)),
    ]
}

/// Blocks shown on one host and running on another.
fn links() -> impl Strategy<Value = Act> {
    let on = prop_oneof![
        (1..3_u8).prop_map(On::There),
        (1..3_u8, pick()).prop_map(|(h, b)| On::Borrowed(h, b)),
    ];
    let close = (target(), any::<bool>()).prop_map(|(target, force)| Act::Close {
        target,
        undo: 1,
        only_if_empty: false,
        force,
    });
    prop_oneof![
        3 => (new(), at(), on).prop_map(|(n, a, o)| Act::Open(n, a, o, Voice::Server)),
        2 => close,
        4 => pick().prop_map(Act::Mail),
        3 => heir().prop_map(Act::Heir),
        3 => later().prop_map(Act::Later),
        1 => (pick(), Just(Again::Same)).prop_map(|(o, a)| Act::Retry(o, a)),
    ]
}

/// Rows of bound blocks, close to as long as they may be.
fn rows() -> impl Strategy<Value = Act> {
    prop_oneof![
        1 => (pick(), 58..64_u8).prop_map(|(b, n)| Act::Chain(b, n)),
        2 => sometimes(pick()).prop_map(Act::Deepen),
    ]
}

/// How much of each kind a history has. Many of one kind get further than a
/// little of everything.
const MIXES: [[u32; 8]; 8] = [
    [5, 5, 4, 3, 2, 1, 1, 0],
    [2, 5, 2, 0, 1, 5, 0, 0],
    [3, 4, 6, 1, 0, 2, 0, 0],
    [4, 1, 2, 7, 4, 0, 0, 0],
    [2, 1, 1, 1, 1, 0, 6, 0],
    [3, 3, 3, 1, 4, 2, 1, 0],
    // Creators that come, go and speak for the same runs.
    [3, 0, 1, 9, 5, 0, 0, 0],
    // Blocks bound in rows as long as they may be.
    [2, 2, 2, 2, 1, 1, 0, 2],
];

fn step(mix: [u32; 8]) -> impl Strategy<Value = Step> {
    let host = prop_oneof![6 => Just(0_u8), 1 => Just(1_u8), 1 => Just(2_u8)];
    let barred = prop_oneof![
        12 => Just(None),
        1 => (0..3_u8, target()).prop_map(Some),
    ];
    let act = prop_oneof![
        mix[0] => making().boxed(),
        mix[1] => organizing().boxed(),
        mix[2] => ending().boxed(),
        mix[3] => hearing().boxed(),
        mix[4] => upheaval().boxed(),
        mix[5] => pick().prop_map(Act::Undo),
        mix[6] => links().boxed(),
        mix[7] => rows().boxed(),
    ];
    (host, who(), barred, act).prop_map(|(host, who, barred, act)| Step {
        host,
        who,
        barred,
        act,
    })
}

pub fn history(seed: u64) -> BoxedStrategy<Vec<Step>> {
    // The last mix is slow to check, and a few of it say enough.
    let slow = seed % 32 == 31;
    let mix = if slow { 7 } else { seed % 7 };
    let mix = MIXES[usize::try_from(mix).unwrap()];
    prop::collection::vec(step(mix), 1..70).boxed()
}
