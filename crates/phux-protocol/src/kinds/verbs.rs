//! What a caller may do.

/// One closed verb of `docs/remote.md#who-can-do-what`. The discriminant is the
/// verb's bit in a scope grant, byte-for-byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Verb {
    /// Enumerate identities and bounded non-content state.
    Inventory = 0x01,
    /// Read content, history, events, metadata, or telemetry.
    Observe = 0x02,
    /// Create a Terminal or other endpoint resource.
    Create = 0x04,
    /// Attach, resize, move, lease, or mutate metadata or projection bindings.
    Bind = 0x08,
    /// Deliver user or terminal input, or upload workload bytes.
    Input = 0x10,
    /// Process or server lifecycle, hooks, forced detach, or signals.
    Signal = 0x20,
    /// Rename, move membership, edit arrangements, resolve intake, or undo an
    /// organization edit (scope schema v2).
    Organize = 0x40,
    /// Terminate an activation, remove a resource record, or delete a
    /// session (scope schema v2).
    Terminate = 0x80,
}

impl Verb {
    /// Every verb, in bit order.
    pub const ALL: [Self; 8] = [
        Self::Inventory,
        Self::Observe,
        Self::Create,
        Self::Bind,
        Self::Input,
        Self::Signal,
        Self::Organize,
        Self::Terminate,
    ];

    /// The verb's bit in a scope grant.
    #[must_use]
    pub const fn bit(self) -> u8 {
        self as u8
    }

    /// The spec's name for the verb, e.g. `"OBSERVE"`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Inventory => "INVENTORY",
            Self::Observe => "OBSERVE",
            Self::Create => "CREATE",
            Self::Bind => "BIND",
            Self::Input => "INPUT",
            Self::Signal => "SIGNAL",
            Self::Organize => "ORGANIZE",
            Self::Terminate => "TERMINATE",
        }
    }
}

/// A set of [`Verb`]s: the bitset a scope grant carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Verbs(u8);

impl Verbs {
    /// The empty set.
    pub const EMPTY: Self = Self(0);

    /// Every verb: what the owner may.
    pub const ALL: Self = Self(Self::KNOWN_BITS);

    /// The bits a grant may carry under the current scope schema (v2): all
    /// eight verbs.
    pub const KNOWN_BITS: u8 = 0xFF;

    /// The bits a scope-schema v1 grant may carry. `0xC0` is unknown in v1,
    /// and a v1 grant carrying it is rejected, never ignored.
    pub const V1_KNOWN_BITS: u8 = 0x3F;

    /// A v1 grant's verbs as schema v2 reads them:
    /// `SIGNAL` implies `TERMINATE` and `CREATE` implies `ORGANIZE`, so a
    /// registry written before the split reaches the organization
    /// equivalents of what it could already do. Legacy commands keep their
    /// exact requirements, so the implication grants no legacy operation.
    #[must_use]
    pub const fn with_v1_implications(self) -> Self {
        let mut bits = self.0;
        if bits & Verb::Signal.bit() != 0 {
            bits |= Verb::Terminate.bit();
        }
        if bits & Verb::Create.bit() != 0 {
            bits |= Verb::Organize.bit();
        }
        Self(bits)
    }

    /// The set of `verbs`.
    #[must_use]
    pub const fn of(verbs: &[Verb]) -> Self {
        let mut bits = 0;
        let mut i = 0;
        while i < verbs.len() {
            bits |= verbs[i].bit();
            i += 1;
        }
        Self(bits)
    }

    /// The set as grant bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether `verb` is in the set.
    #[must_use]
    pub const fn contains(self, verb: Verb) -> bool {
        self.0 & verb.bit() != 0
    }

    /// Whether the set is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The union of two sets.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// The verbs in both sets.
    #[must_use]
    pub const fn intersect(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// The verbs that are not in `other`.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The verbs in the set, in bit order.
    pub fn iter(self) -> impl Iterator<Item = Verb> {
        Verb::ALL
            .into_iter()
            .filter(move |verb| self.contains(*verb))
    }
}
