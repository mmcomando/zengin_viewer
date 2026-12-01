//! Script-domain ids.
//!
//! Symbol ids address daedalus metadata and value slots. Object ids address
//! runtime script objects (the engine's `DaedalusInstance`); they live in a
//! separate range above [`SymbolId::MAX`], so a raw script value can be
//! classified as a symbol id or an object id without ambiguity.

/// Id of a daedalus script symbol.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct SymbolId(i32);

impl SymbolId {
    /// Exclusive upper bound of valid symbol ids.
    pub const MAX: i32 = i32::MAX / 2;

    /// Creates a symbol id, `None` when the value is not a valid symbol id.
    #[must_use]
    pub fn new(value: i32) -> Option<Self> {
        if value > 0 && value < Self::MAX {
            return Some(Self(value));
        }
        None
    }

    /// Raw id value, guaranteed to be in `(0, i32::MAX / 2)`.
    #[must_use]
    pub fn value(self) -> i32 {
        self.0
    }

    /// Script id from the guest's unsigned symbol metadata.
    #[must_use]
    pub fn from_raw_u32(value: u32) -> Option<Self> {
        Self::new(i32::try_from(value).ok()?)
    }

    /// Raw id as the unsigned value used by the guest metadata and registry.
    #[must_use]
    pub fn raw_u32(self) -> u32 {
        u32::try_from(self.0).unwrap_or_default()
    }
}

impl std::fmt::Display for SymbolId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

macro_rules! typed_symbol_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(
            Debug,
            Clone,
            Copy,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            serde::Serialize,
            serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(SymbolId);

        impl $name {
            /// Creates a typed symbol id, `None` when the value is not a valid
            /// symbol id.
            #[must_use]
            pub fn new(value: i32) -> Option<Self> {
                SymbolId::new(value).map(Self)
            }

            /// Wraps a symbol id whose kind was already verified to match this
            /// type, see the symbol table.
            #[must_use]
            pub fn from_symbol(symbol: SymbolId) -> Self {
                Self(symbol)
            }

            /// Underlying symbol id.
            #[must_use]
            pub fn symbol(self) -> SymbolId {
                self.0
            }

            /// Raw id value.
            #[must_use]
            pub fn value(self) -> i32 {
                self.0.value()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

typed_symbol_id!(
    /// Id of a daedalus script function symbol.
    FunctionId
);

/// Id of a runtime script object.
///
/// Every allocated object gets a fresh id from [`InstanceId::FIRST`] upwards.
/// The id is independent of symbol and string ids; [`SymbolId::MAX`] is the
/// boundary between the two ranges.
///
/// Inventory and equipment keep item *type* ids, which are item symbol ids;
/// such values stay below the boundary and are resolved to their bound object
/// through the registry.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct InstanceId(i32);

impl InstanceId {
    /// First object id. Symbol ids are strictly below this value.
    pub const FIRST: i32 = SymbolId::MAX;

    /// Creates an instance id from its raw value.
    ///
    /// The value may be an object id or an item type symbol id; both are
    /// opaque script handles. Id `0` means "unset".
    #[must_use]
    pub fn new(value: i32) -> Option<Self> {
        if value > 0 && value < i32::MAX {
            return Some(Self(value));
        }
        None
    }

    /// First object id.
    #[must_use]
    pub fn first() -> Self {
        Self(Self::FIRST)
    }

    /// Raw id value.
    #[must_use]
    pub fn value(self) -> i32 {
        self.0
    }

    /// Object id from the registry's unsigned object table.
    #[must_use]
    pub fn from_raw_u32(value: u32) -> Option<Self> {
        Self::new(i32::try_from(value).ok()?)
    }

    /// Raw id as the unsigned value used by the registry object table.
    #[must_use]
    pub fn raw_u32(self) -> u32 {
        u32::try_from(self.0).unwrap_or_default()
    }

    /// Whether a raw value is in the object id range.
    #[must_use]
    pub fn is_object(value: i32) -> bool {
        value >= Self::FIRST
    }

    /// Next object id, `None` on overflow.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).and_then(Self::new)
    }
}

impl std::fmt::Display for InstanceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

macro_rules! definition_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        ///
        /// A definition id is always in the symbol range; it never names a
        /// runtime object.
        #[derive(
            Debug,
            Clone,
            Copy,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            serde::Serialize,
            serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(SymbolId);

        impl $name {
            /// Creates the id, `None` when the value is not a valid symbol id.
            #[must_use]
            pub fn new(value: i32) -> Option<Self> {
                SymbolId::new(value).map(Self)
            }

            /// Wraps a symbol id already verified to be an instance definition.
            #[must_use]
            pub fn from_symbol(symbol: SymbolId) -> Self {
                Self(symbol)
            }

            /// Underlying symbol id.
            #[must_use]
            pub fn symbol(self) -> SymbolId {
                self.0
            }

            /// Raw id value.
            #[must_use]
            pub fn value(self) -> i32 {
                self.0.value()
            }

            /// Raw id as the unsigned value used by the guest metadata.
            #[must_use]
            pub fn raw_u32(self) -> u32 {
                self.0.raw_u32()
            }

            /// The definition id as a raw instance handle (symbol range).
            #[must_use]
            pub fn instance(self) -> InstanceId {
                InstanceId::new(self.0.value()).expect("definition ids are valid instance ids")
            }
        }

        impl From<$name> for InstanceId {
            fn from(id: $name) -> Self {
                id.instance()
            }
        }

        impl From<$name> for SymbolId {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

macro_rules! object_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        ///
        /// An object id is always in the object range; it never names a
        /// definition symbol.
        #[derive(
            Debug,
            Clone,
            Copy,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            serde::Serialize,
            serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(InstanceId);

        impl $name {
            /// Creates the id from an object id, `None` for symbol ids and
            /// unset values.
            #[must_use]
            pub fn new(value: i32) -> Option<Self> {
                let instance = InstanceId::new(value)?;
                InstanceId::is_object(value).then_some(Self(instance))
            }

            /// Wraps an instance id already verified to be in the object range.
            #[must_use]
            pub fn from_instance(instance: InstanceId) -> Option<Self> {
                InstanceId::is_object(instance.value()).then_some(Self(instance))
            }

            /// Underlying instance id.
            #[must_use]
            pub fn instance(self) -> InstanceId {
                self.0
            }

            /// Raw id value.
            #[must_use]
            pub fn value(self) -> i32 {
                self.0.value()
            }

            /// Raw id as the unsigned value used by the object table.
            #[must_use]
            pub fn raw_u32(self) -> u32 {
                self.0.raw_u32()
            }
        }

        impl From<$name> for InstanceId {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

definition_id!(
    /// Definition symbol of an npc.
    NpcSymbolId
);
definition_id!(
    /// Definition symbol of an item.
    ItemSymbolId
);
object_id!(
    /// Runtime object of an npc.
    NpcObjectId
);
object_id!(
    /// Runtime object of an item.
    ItemObjectId
);

/// Id of a daedalus script string literal. String literals are not symbols,
/// their ids are indices into the static strings table, so this type is
/// deliberately independent of [`SymbolId`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct StringId(i32);

impl StringId {
    /// Exclusive upper bound of valid string ids, kept consistent with
    /// [`SymbolId::MAX`].
    pub const MAX: i32 = i32::MAX / 2;

    /// Creates a string id, `None` when the value is not a valid id. Id `0`
    /// means "unset".
    #[must_use]
    pub fn new(value: i32) -> Option<Self> {
        if value > 0 && value < Self::MAX {
            return Some(Self(value));
        }
        None
    }

    /// Raw id value.
    #[must_use]
    pub fn value(self) -> i32 {
        self.0
    }
}

impl std::fmt::Display for StringId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
