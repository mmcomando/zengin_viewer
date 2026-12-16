//! Typed script-class registry and VM access dispatch.
//!
//! Symbols keep only metadata and value slots for primitives/prototypes.
//! Runtime class data lives in a separate object table: an instance symbol
//! holds a binding to the object it currently denotes, exactly like the
//! engine's `DaedalusSymbol::get_instance()`.
//!
//! Ids in this module are `u32` to mirror the guest symbol metadata and to
//! index vecs. The script-facing ids are the `i32` newtypes in [`super::ids`];
//! convert with `SymbolId`/`InstanceId` `raw_u32`/`from_raw_u32` at the
//! boundary.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use super::access::ScriptVmAccess;
use super::focus::Focus;
use super::generic::GenericVariable;
use super::gil_values::GilValues;
use super::ids::{FunctionId, InstanceId, StringId};
use super::info::Info;
use super::item::Item;
use super::item_react::ItemReact;
use super::menu::Menu;
use super::menu_item::MenuItem;
use super::mission::Mission;
use super::npc::Npc;
use super::spell::Spell;
use super::svm::Svm;
use super::symbol::{SymbolDecl, SymbolKind};

/// One modeled field slot used for load-time validation and value routing.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FieldSlot {
    /// Daedalus member name inside the class (without the `c_npc.` prefix).
    pub member: &'static str,
    /// First modeled element.
    pub element: u32,
    /// Byte offset of the member inside the instance record.
    pub offset: u32,
    /// Number of modeled elements.
    pub count: u32,
}

/// Script classes with a typed host model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassKind {
    /// `C_Npc`.
    Npc,
    /// `C_Item`.
    Item,
    /// `C_Menu` (MENU.DAT).
    Menu,
    /// `C_MenuItem` (MENU.DAT).
    MenuItem,
    /// `C_Info` dialog information.
    Info,
    /// `C_GILVALUES` guild movement and fight values.
    GilValues,
    /// `C_MISSION` dialog mission definitions.
    Mission,
    /// `C_FOCUS` target focus ranges.
    Focus,
    /// `C_ITEMREACT` item trade reactions.
    ItemReact,
    /// `C_SPELL` spell definitions.
    Spell,
    /// `C_SVM` speech-variant tables.
    Svm,
}

const CLASS_KINDS: [ClassKind; 11] = [
    ClassKind::Npc,
    ClassKind::Item,
    ClassKind::Menu,
    ClassKind::MenuItem,
    ClassKind::Info,
    ClassKind::GilValues,
    ClassKind::Mission,
    ClassKind::Focus,
    ClassKind::ItemReact,
    ClassKind::Spell,
    ClassKind::Svm,
];

const CLASS_COUNT: usize = CLASS_KINDS.len();

/// First id in the runtime object range; symbol ids are strictly below it.
const FIRST_OBJECT_ID: u32 = InstanceId::FIRST.unsigned_abs();

impl ClassKind {
    /// Typed class matching a daedalus class name, case-insensitive.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("c_npc") {
            return Some(Self::Npc);
        }
        if name.eq_ignore_ascii_case("c_item") {
            return Some(Self::Item);
        }
        if name.eq_ignore_ascii_case("c_menu") {
            return Some(Self::Menu);
        }
        if name.eq_ignore_ascii_case("c_menu_item") {
            return Some(Self::MenuItem);
        }
        if name.eq_ignore_ascii_case("c_info") {
            return Some(Self::Info);
        }
        if name.eq_ignore_ascii_case("c_gilvalues") {
            return Some(Self::GilValues);
        }
        if name.eq_ignore_ascii_case("c_mission") {
            return Some(Self::Mission);
        }
        if name.eq_ignore_ascii_case("c_focus") {
            return Some(Self::Focus);
        }
        if name.eq_ignore_ascii_case("c_itemreact") {
            return Some(Self::ItemReact);
        }
        if name.eq_ignore_ascii_case("c_spell") {
            return Some(Self::Spell);
        }
        if name.eq_ignore_ascii_case("c_svm") {
            return Some(Self::Svm);
        }
        None
    }

    /// Daedalus class name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Npc => "c_npc",
            Self::Item => "c_item",
            Self::Menu => "c_menu",
            Self::MenuItem => "c_menu_item",
            Self::Info => "c_info",
            Self::GilValues => "c_gilvalues",
            Self::Mission => "c_mission",
            Self::Focus => "c_focus",
            Self::ItemReact => "c_itemreact",
            Self::Spell => "c_spell",
            Self::Svm => "c_svm",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Npc => 0,
            Self::Item => 1,
            Self::Menu => 2,
            Self::MenuItem => 3,
            Self::Info => 4,
            Self::GilValues => 5,
            Self::Mission => 6,
            Self::Focus => 7,
            Self::ItemReact => 8,
            Self::Spell => 9,
            Self::Svm => 10,
        }
    }

    fn field_slots(self) -> &'static [FieldSlot] {
        match self {
            Self::Npc => super::npc::FIELD_SLOTS,
            Self::Item => super::item::FIELD_SLOTS,
            Self::Menu => super::menu::FIELD_SLOTS,
            Self::MenuItem => super::menu_item::FIELD_SLOTS,
            Self::Info => super::info::FIELD_SLOTS,
            Self::GilValues => super::gil_values::FIELD_SLOTS,
            Self::Mission => super::mission::FIELD_SLOTS,
            Self::Focus => super::focus::FIELD_SLOTS,
            Self::ItemReact => super::item_react::FIELD_SLOTS,
            Self::Spell => super::spell::FIELD_SLOTS,
            Self::Svm => super::svm::FIELD_SLOTS,
        }
    }

    /// Whether word 0 of an object record is the object reference instead of a
    /// modeled member. `C_Npc`/`C_Item` have a 288 byte object header before
    /// their members.
    fn uses_reference_word(self) -> bool {
        matches!(self, Self::Npc | Self::Item)
    }
}

/// Value storage of one runtime script object.
#[derive(Debug, Clone)]
pub enum TypedInstance {
    /// `C_Npc` instance.
    Npc(Arc<RwLock<Npc>>),
    /// `C_Item` instance.
    Item(Arc<RwLock<Item>>),
    /// `C_Menu` instance.
    Menu(Arc<RwLock<Menu>>),
    /// `C_MenuItem` instance.
    MenuItem(Arc<RwLock<MenuItem>>),
    /// `C_Info` instance.
    Info(Arc<RwLock<Info>>),
    /// `C_GILVALUES` instance.
    GilValues(Arc<RwLock<GilValues>>),
    /// `C_MISSION` instance.
    Mission(Arc<RwLock<Mission>>),
    /// `C_FOCUS` instance.
    Focus(Arc<RwLock<Focus>>),
    /// `C_ITEMREACT` instance.
    ItemReact(Arc<RwLock<ItemReact>>),
    /// `C_SPELL` instance.
    Spell(Arc<RwLock<Spell>>),
    /// `C_SVM` instance.
    Svm(Arc<RwLock<Svm>>),
    /// Symbol value without a typed class model.
    Generic(GenericVariable),
}

impl TypedInstance {
    /// Typed class of this value, `None` for generic storage.
    #[must_use]
    pub fn class(&self) -> Option<ClassKind> {
        match self {
            Self::Npc(_) => Some(ClassKind::Npc),
            Self::Item(_) => Some(ClassKind::Item),
            Self::Menu(_) => Some(ClassKind::Menu),
            Self::MenuItem(_) => Some(ClassKind::MenuItem),
            Self::Info(_) => Some(ClassKind::Info),
            Self::GilValues(_) => Some(ClassKind::GilValues),
            Self::Mission(_) => Some(ClassKind::Mission),
            Self::Focus(_) => Some(ClassKind::Focus),
            Self::ItemReact(_) => Some(ClassKind::ItemReact),
            Self::Spell(_) => Some(ClassKind::Spell),
            Self::Svm(_) => Some(ClassKind::Svm),
            Self::Generic(_) => None,
        }
    }

    /// Shared `C_Npc` handle, `None` for another class.
    #[must_use]
    pub fn npc(&self) -> Option<&Arc<RwLock<Npc>>> {
        match self {
            Self::Npc(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_Item` handle, `None` for another class.
    #[must_use]
    pub fn item(&self) -> Option<&Arc<RwLock<Item>>> {
        match self {
            Self::Item(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_Menu` handle, `None` for another class.
    #[must_use]
    pub fn menu(&self) -> Option<&Arc<RwLock<Menu>>> {
        match self {
            Self::Menu(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_MenuItem` handle, `None` for another class.
    #[must_use]
    pub fn menu_item(&self) -> Option<&Arc<RwLock<MenuItem>>> {
        match self {
            Self::MenuItem(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_Info` handle, `None` for another class.
    #[must_use]
    pub fn info(&self) -> Option<&Arc<RwLock<Info>>> {
        match self {
            Self::Info(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_GILVALUES` handle, `None` for another class.
    #[must_use]
    pub fn gil_values(&self) -> Option<&Arc<RwLock<GilValues>>> {
        match self {
            Self::GilValues(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_MISSION` handle, `None` for another class.
    #[must_use]
    pub fn mission(&self) -> Option<&Arc<RwLock<Mission>>> {
        match self {
            Self::Mission(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_FOCUS` handle, `None` for another class.
    #[must_use]
    pub fn focus(&self) -> Option<&Arc<RwLock<Focus>>> {
        match self {
            Self::Focus(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_ITEMREACT` handle, `None` for another class.
    #[must_use]
    pub fn item_react(&self) -> Option<&Arc<RwLock<ItemReact>>> {
        match self {
            Self::ItemReact(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_SPELL` handle, `None` for another class.
    #[must_use]
    pub fn spell(&self) -> Option<&Arc<RwLock<Spell>>> {
        match self {
            Self::Spell(handle) => Some(handle),
            _ => None,
        }
    }

    /// Shared `C_SVM` handle, `None` for another class.
    #[must_use]
    pub fn svm(&self) -> Option<&Arc<RwLock<Svm>>> {
        match self {
            Self::Svm(handle) => Some(handle),
            _ => None,
        }
    }

    /// Generic word storage, `None` for a typed class.
    #[must_use]
    pub fn generic(&self) -> Option<&GenericVariable> {
        match self {
            Self::Generic(variable) => Some(variable),
            _ => None,
        }
    }

    /// Mutable generic word storage, `None` for a typed class.
    pub fn generic_mut(&mut self) -> Option<&mut GenericVariable> {
        match self {
            Self::Generic(variable) => Some(variable),
            _ => None,
        }
    }

    fn read(&self, offset: u32, element: u32) -> Option<i32> {
        match self {
            Self::Npc(handle) => read_lock(handle).read(offset, element),
            Self::Item(handle) => read_lock(handle).read(offset, element),
            Self::Menu(handle) => read_lock(handle).read(offset, element),
            Self::MenuItem(handle) => read_lock(handle).read(offset, element),
            Self::Info(handle) => read_lock(handle).read(offset, element),
            Self::GilValues(handle) => read_lock(handle).read(offset, element),
            Self::Mission(handle) => read_lock(handle).read(offset, element),
            Self::Focus(handle) => read_lock(handle).read(offset, element),
            Self::ItemReact(handle) => read_lock(handle).read(offset, element),
            Self::Spell(handle) => read_lock(handle).read(offset, element),
            Self::Svm(handle) => read_lock(handle).read(offset, element),
            Self::Generic(variable) => variable.get(offset / 4 + element),
        }
    }

    fn write(&mut self, offset: u32, element: u32, value: i32) -> bool {
        match self {
            Self::Npc(handle) => write_lock(handle).write(offset, element, value),
            Self::Item(handle) => write_lock(handle).write(offset, element, value),
            Self::Menu(handle) => write_lock(handle).write(offset, element, value),
            Self::MenuItem(handle) => write_lock(handle).write(offset, element, value),
            Self::Info(handle) => write_lock(handle).write(offset, element, value),
            Self::GilValues(handle) => write_lock(handle).write(offset, element, value),
            Self::Mission(handle) => write_lock(handle).write(offset, element, value),
            Self::Focus(handle) => write_lock(handle).write(offset, element, value),
            Self::ItemReact(handle) => write_lock(handle).write(offset, element, value),
            Self::Spell(handle) => write_lock(handle).write(offset, element, value),
            Self::Svm(handle) => write_lock(handle).write(offset, element, value),
            Self::Generic(variable) => variable.set(offset / 4 + element, value),
        }
    }
}

/// One allocated runtime object.
#[derive(Debug, Clone)]
struct ScriptObject {
    /// Instance symbol the object was created from.
    source: u32,
    value: TypedInstance,
}

/// Runtime objects indexed by their offset from [`InstanceId::FIRST`]. Object
/// ids are allocated densely from that value, so a vector avoids hashing.
#[derive(Debug, Clone, Default)]
struct ObjectTable {
    entries: Vec<Option<ScriptObject>>,
    len: usize,
}

impl ObjectTable {
    fn index(id: u32) -> Option<usize> {
        usize::try_from(id.checked_sub(FIRST_OBJECT_ID)?).ok()
    }

    fn get(&self, id: u32) -> Option<&ScriptObject> {
        self.entries.get(Self::index(id)?)?.as_ref()
    }

    fn get_mut(&mut self, id: u32) -> Option<&mut ScriptObject> {
        self.entries.get_mut(Self::index(id)?)?.as_mut()
    }

    fn contains(&self, id: u32) -> bool {
        self.get(id).is_some()
    }

    fn insert(&mut self, id: u32, object: ScriptObject) -> bool {
        let Some(index) = Self::index(id) else {
            return false;
        };
        if index > self.entries.len() {
            return false;
        }
        if index == self.entries.len() {
            self.entries.push(Some(object));
            self.len += 1;
            return true;
        }
        if self.entries[index].replace(object).is_none() {
            self.len += 1;
        }
        true
    }

    fn len(&self) -> usize {
        self.len
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.len = 0;
    }

    fn values(&self) -> impl Iterator<Item = &ScriptObject> {
        self.entries.iter().flatten()
    }

    fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, object)| {
                object.as_ref()?;
                FIRST_OBJECT_ID.checked_add(u32::try_from(index).ok()?)
            })
    }
}

#[derive(Debug, Clone)]
struct SymbolEntry {
    name: String,
    kind: SymbolKind,
    is_const: bool,
    is_class_member: bool,
    address_or_offset: u32,
    element_count: u32,
    has_function: bool,
    parent: Option<u32>,
}

/// Host-side symbol storage: metadata, primitive value slots, instance symbol
/// bindings and the runtime object table.
#[derive(Debug, Clone)]
pub struct TypedRegistry {
    symbols: Vec<SymbolEntry>,
    /// Value storage of non-instance symbols. Instance symbols hold a binding
    /// instead; their data lives in [`Self::objects`].
    values: Vec<Option<TypedInstance>>,
    /// Instance symbol -> bound object id, `0` when unbound.
    bindings: Vec<i32>,
    /// Runtime objects keyed by object id.
    objects: ObjectTable,
    next_object_id: i32,
    /// Initial values of symbols with a value slot. `None` means all-zero
    /// defaults. For instance symbols this is the immutable template an object
    /// is seeded from.
    defaults: Vec<Option<Vec<i32>>>,
    classes: [Option<u32>; CLASS_COUNT],
    /// Class symbol of each symbol, `None` when it is outside a class hierarchy.
    /// Filled in add order because parents precede their children.
    symbol_class: Vec<Option<u32>>,
    /// Highest used word count per class symbol, from its class members.
    class_words: HashMap<u32, usize>,
    /// Word indices of string members per class symbol.
    class_string_words: HashMap<u32, Vec<u32>>,
    finished: bool,
}

impl Default for TypedRegistry {
    fn default() -> Self {
        Self {
            symbols: Vec::new(),
            values: Vec::new(),
            bindings: Vec::new(),
            objects: ObjectTable::default(),
            next_object_id: InstanceId::FIRST,
            defaults: Vec::new(),
            classes: [None; CLASS_COUNT],
            symbol_class: Vec::new(),
            class_words: HashMap::new(),
            class_string_words: HashMap::new(),
            finished: false,
        }
    }
}

impl TypedRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserves capacity for at least `additional` more symbols.
    pub fn reserve(&mut self, additional: usize) {
        self.symbols.reserve(additional);
        self.values.reserve(additional);
        self.bindings.reserve(additional);
        self.defaults.reserve(additional);
        self.symbol_class.reserve(additional);
    }

    /// Adds the next symbol. Symbols must arrive in ascending symbol-id order.
    ///
    /// A class without a typed model is reported and its objects keep generic
    /// storage.
    pub fn add_symbol(&mut self, decl: SymbolDecl<'_>) -> u32 {
        assert!(!self.finished, "add_symbol called after finish");
        let symbol = u32::try_from(self.symbols.len()).unwrap_or(u32::MAX);
        assert!(
            decl.parent.is_none_or(|parent| parent < symbol),
            "parent of symbol({symbol}) is not an earlier symbol"
        );
        if decl.kind == SymbolKind::Class && ClassKind::from_name(decl.name).is_none() {
            println!(
                "error: daedalus class '{}' has no typed model; instances use GenericVariable",
                decl.name
            );
        }

        let storage = if decl.is_class_member || decl.kind == SymbolKind::Instance {
            None
        } else {
            GenericVariable::new(decl.kind, decl.element_count).map(TypedInstance::Generic)
        };

        self.symbols.push(SymbolEntry {
            name: decl.name.to_owned(),
            kind: decl.kind,
            is_const: decl.is_const,
            is_class_member: decl.is_class_member,
            address_or_offset: decl.address_or_offset,
            element_count: decl.element_count,
            has_function: decl.has_function,
            parent: decl.parent,
        });
        self.values.push(storage);
        self.bindings.push(0);
        self.defaults.push(None);
        let class_symbol = if decl.kind == SymbolKind::Class {
            Some(symbol)
        } else {
            decl.parent.and_then(|parent| {
                self.symbol_class
                    .get(usize::try_from(parent).unwrap_or(usize::MAX))
                    .copied()
                    .flatten()
            })
        };
        self.symbol_class.push(class_symbol);
        if decl.is_class_member
            && let Some(parent) = decl.parent
        {
            let start = usize::try_from(decl.address_or_offset / 4).unwrap_or_default();
            let count = usize::try_from(decl.element_count).unwrap_or_default();
            let words = self.class_words.entry(parent).or_default();
            *words = (*words).max(start.saturating_add(count));
            if decl.kind == SymbolKind::String {
                let start = decl.address_or_offset / 4;
                let indices = self.class_string_words.entry(parent).or_default();
                indices.extend(
                    (0..decl.element_count).filter_map(|element| start.checked_add(element)),
                );
            }
        }
        symbol
    }

    /// Validates modeled classes and sizes generic prototype records. Panics
    /// when a modeled class member does not match the hardcoded layout.
    pub fn finish(&mut self) {
        assert!(!self.finished, "finish called twice");
        for class in CLASS_KINDS {
            self.validate_class(class);
        }

        for symbol in 0..self.symbols.len() {
            let symbol = u32::try_from(symbol).unwrap_or(u32::MAX);
            let kind = self.symbols[symbol as usize].kind;
            if kind == SymbolKind::Instance {
                continue;
            }
            let Some(class_symbol) = self.class_symbol_of(symbol) else {
                continue;
            };
            let element_count = self.symbols[symbol as usize].element_count;
            let words = self.record_words(class_symbol, element_count);
            if let Some(TypedInstance::Generic(variable)) = self.values[symbol as usize].as_mut() {
                variable.resize(words);
            }
        }

        self.finished = true;
    }

    fn validate_class(&mut self, class: ClassKind) {
        let Some(class_symbol) = self.class_symbol(class.name()) else {
            return;
        };
        let members: Vec<&SymbolEntry> = self
            .symbols
            .iter()
            .filter(|entry| entry.is_class_member && entry.parent == Some(class_symbol))
            .collect();
        for slot in class.field_slots() {
            let entry = members
                .iter()
                .copied()
                .find(|entry| member_name_str(&entry.name).eq_ignore_ascii_case(slot.member))
                .unwrap_or_else(|| {
                    panic!(
                        "G2 script layout mismatch: {}.{} is missing",
                        class.name(),
                        slot.member
                    )
                });
            assert_eq!(
                entry.address_or_offset,
                slot.offset,
                "G2 script layout mismatch: {}.{} offset is {} instead of {}",
                class.name(),
                slot.member,
                entry.address_or_offset,
                slot.offset
            );
            assert!(
                entry.element_count >= slot.element + slot.count,
                "G2 script layout mismatch: {}.{} has {} elements, {} needed",
                class.name(),
                slot.member,
                entry.element_count,
                slot.element + slot.count
            );
        }
        self.classes[class.index()] = Some(class_symbol);
    }

    fn record_words(&self, class_symbol: u32, element_count: u32) -> usize {
        let element_count = usize::try_from(element_count).unwrap_or_default();
        element_count.max(
            self.class_words
                .get(&class_symbol)
                .copied()
                .unwrap_or_default(),
        )
    }

    /// Number of objects with a typed class model.
    #[must_use]
    pub fn typed_count(&self) -> usize {
        self.objects
            .values()
            .filter(|object| object.value.class().is_some())
            .count()
    }

    /// Number of allocated runtime objects.
    #[must_use]
    pub fn object_count(&self) -> usize {
        self.objects.len()
    }

    /// Whether the symbol is a daedalus instance symbol (a binding, not data).
    #[must_use]
    pub fn is_instance_symbol(&self, symbol: u32) -> bool {
        self.symbols
            .get(usize::try_from(symbol).unwrap_or(usize::MAX))
            .is_some_and(|entry| entry.kind == SymbolKind::Instance)
    }

    /// Raw binding of an instance symbol, `0` when unbound.
    #[must_use]
    pub fn binding(&self, symbol: u32) -> i32 {
        self.bindings
            .get(usize::try_from(symbol).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(0)
    }

    /// Binds an instance symbol to an object. Object ids below the object range
    /// are stored as-is; callers normally pass an object id.
    pub fn bind(&mut self, symbol: u32, object: u32) {
        let Some(slot) = self
            .bindings
            .get_mut(usize::try_from(symbol).unwrap_or(usize::MAX))
        else {
            return;
        };
        *slot = i32::try_from(object).unwrap_or_default();
    }

    /// Resolves a raw script value (object id or instance symbol id) to a live
    /// object id. A binding may store a symbol id as a fallback; such a value is
    /// followed to the bound object.
    #[must_use]
    pub fn resolve_object(&self, raw: u32) -> Option<u32> {
        self.resolve_object_entry(raw).map(|(id, _)| id)
    }

    fn resolve_object_entry(&self, raw: u32) -> Option<(u32, &ScriptObject)> {
        let mut current = raw;
        for _ in 0..4 {
            if let Some(object) = self.object(current) {
                return Some((current, object));
            }
            let next = *self.bindings.get(usize::try_from(current).ok()?)?;
            if next <= 0 {
                return None;
            }
            current = u32::try_from(next).ok()?;
        }
        None
    }

    fn object(&self, id: u32) -> Option<&ScriptObject> {
        self.objects.get(id)
    }

    /// Source instance symbol of an object, `None` when `raw` is not a live
    /// object.
    #[must_use]
    pub fn source_of(&self, raw: u32) -> Option<u32> {
        self.resolve_object_entry(raw)
            .map(|(_, object)| object.source)
    }

    /// Allocated object ids.
    pub fn object_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.objects.ids()
    }

    /// Creates a fresh object from an instance symbol without binding it. The
    /// object is seeded with the symbol's template defaults.
    pub fn allocate_object(&mut self, source: u32) -> Option<u32> {
        if !self.is_instance_symbol(source) {
            println!("error: object allocation from non-instance symbol({source})");
            return None;
        }
        let value = self.new_object_value(source)?;
        let id = u32::try_from(self.next_object_id).ok()?;
        self.next_object_id = self.next_object_id.saturating_add(1);
        if !self.objects.insert(id, ScriptObject { source, value }) {
            return None;
        }
        if let Some(values) = self
            .defaults
            .get(usize::try_from(source).unwrap_or(usize::MAX))
            .and_then(Option::as_ref)
            .cloned()
        {
            self.write_object_values(id, &values);
        }
        Some(id)
    }

    /// Creates an object from an instance symbol and binds the symbol to it,
    /// like the engine's `init_instance`. The caller runs the symbol's init
    /// function.
    pub fn init_object(&mut self, source: u32) -> Option<u32> {
        let object = self.allocate_object(source)?;
        self.bind(source, object);
        Some(object)
    }

    /// Inserts an object with a specific id (save restore). Returns `false`
    /// when the id or source is invalid.
    pub fn insert_object(&mut self, id: u32, source: u32) -> bool {
        if id < FIRST_OBJECT_ID {
            println!("error: object id({id}) is below the object id range");
            return false;
        }
        if self.objects.contains(id) {
            return true;
        }
        let Some(value) = self.new_object_value(source) else {
            return false;
        };
        if !self.objects.insert(id, ScriptObject { source, value }) {
            println!("error: object id({id}) leaves a gap in the object table");
            return false;
        }
        if let Some(values) = self
            .defaults
            .get(usize::try_from(source).unwrap_or(usize::MAX))
            .and_then(Option::as_ref)
            .cloned()
        {
            self.write_object_values(id, &values);
        }
        let next = i32::try_from(id.saturating_add(1)).unwrap_or(i32::MAX);
        if next > self.next_object_id {
            self.next_object_id = next;
        }
        true
    }

    fn new_object_value(&self, source: u32) -> Option<TypedInstance> {
        let class_symbol = self.class_symbol_of(source)?;
        let class = ClassKind::from_name(&self.symbols[class_symbol as usize].name);
        let typed = class.is_some_and(|class| self.classes[class.index()] == Some(class_symbol));
        if typed {
            let class = class.expect("validated class is present");
            return Some(typed_instance(class));
        }
        let element_count = self.symbols[usize::try_from(source).ok()?].element_count;
        let words = self.record_words(class_symbol, element_count);
        let words = u32::try_from(words).unwrap_or(u32::MAX);
        Some(TypedInstance::Generic(GenericVariable::new(
            SymbolKind::Instance,
            words,
        )?))
    }

    /// Drops every object and binding, keeping symbol metadata and defaults.
    pub fn clear_objects(&mut self) {
        self.objects.clear();
        self.bindings.fill(0);
        self.next_object_id = InstanceId::FIRST;
    }

    /// Value storage of a symbol or object, `None` when it has no storage.
    #[must_use]
    pub fn instance(&self, instance: u32) -> Option<&TypedInstance> {
        if let Some(value) = self
            .values
            .get(usize::try_from(instance).ok()?)
            .and_then(Option::as_ref)
        {
            return Some(value);
        }
        let object = self.resolve_object(instance)?;
        self.objects.get(object).map(|object| &object.value)
    }

    /// Mutable value storage of a symbol or object.
    pub fn instance_mut(&mut self, instance: u32) -> Option<&mut TypedInstance> {
        if self
            .values
            .get(usize::try_from(instance).ok()?)
            .is_some_and(Option::is_some)
        {
            return self
                .values
                .get_mut(usize::try_from(instance).ok()?)
                .and_then(Option::as_mut);
        }
        let object = self.resolve_object(instance)?;
        self.objects.get_mut(object).map(|object| &mut object.value)
    }

    /// Typed class of an object or of the object an instance symbol is bound
    /// to, `None` without a typed model or binding.
    #[must_use]
    pub fn class_of(&self, instance: u32) -> Option<ClassKind> {
        self.instance(instance)?.class()
    }

    /// Typed class declared by a symbol or by an object's source symbol,
    /// independent of whether an object exists yet.
    #[must_use]
    pub fn symbol_class(&self, symbol: u32) -> Option<ClassKind> {
        let class_symbol = self.class_symbol_of(symbol)?;
        ClassKind::from_name(&self.symbols[usize::try_from(class_symbol).ok()?].name)
    }

    /// Name of the class a symbol is declared from, `None` without a class
    /// parent.
    #[must_use]
    pub fn class_name(&self, symbol: u32) -> Option<&str> {
        let class_symbol = self.class_symbol_of(symbol)?;
        self.name(class_symbol)
    }

    /// Whether the class was validated and has typed objects in this registry.
    #[must_use]
    pub fn is_typed_class(&self, class: ClassKind) -> bool {
        self.classes[class.index()].is_some()
    }

    /// Number of declared symbols.
    #[must_use]
    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    /// Name of a symbol, `None` when the id is out of range.
    #[must_use]
    pub fn name(&self, symbol: u32) -> Option<&str> {
        self.symbols
            .get(usize::try_from(symbol).ok()?)
            .map(|entry| entry.name.as_str())
    }

    /// Kind of a symbol, `None` when the id is out of range.
    #[must_use]
    pub fn kind(&self, symbol: u32) -> Option<SymbolKind> {
        self.symbols
            .get(usize::try_from(symbol).ok()?)
            .map(|entry| entry.kind)
    }

    /// Whether a symbol has wasm function code.
    #[must_use]
    pub fn has_function(&self, symbol: u32) -> bool {
        self.symbols
            .get(usize::try_from(symbol).unwrap_or(usize::MAX))
            .is_some_and(|entry| entry.has_function)
    }

    /// Whether a symbol is declared `const`; such symbols are readable but
    /// writes are ignored.
    #[must_use]
    pub fn is_const(&self, symbol: u32) -> bool {
        self.symbols
            .get(usize::try_from(symbol).unwrap_or(usize::MAX))
            .is_some_and(|entry| entry.is_const)
    }

    /// Whether a symbol is a class member living inside its parent instance
    /// record instead of having its own value slot.
    #[must_use]
    pub fn is_class_member(&self, symbol: u32) -> bool {
        self.symbols
            .get(usize::try_from(symbol).unwrap_or(usize::MAX))
            .is_some_and(|entry| entry.is_class_member)
    }

    /// Records the initial values of a symbol with a value slot. All-zero
    /// values are stored as "no non-zero default".
    pub fn set_default_values(&mut self, symbol: u32, values: &[i32]) {
        let Ok(index) = usize::try_from(symbol) else {
            return;
        };
        if self.defaults.len() <= index {
            self.defaults.resize(index + 1, None);
        }
        self.defaults[index] = if values.iter().all(|value| *value == 0) {
            None
        } else {
            Some(values.to_vec())
        };
    }

    /// Whether a value vector equals the symbol's default values. Extra words
    /// past the stored default must be zero (default storage is sparse).
    #[must_use]
    pub fn matches_default(&self, symbol: u32, values: &[i32]) -> bool {
        let Some(default) = self
            .defaults
            .get(usize::try_from(symbol).unwrap_or(usize::MAX))
            .and_then(Option::as_ref)
        else {
            return values.iter().all(|value| *value == 0);
        };
        values.len() >= default.len()
            && values
                .iter()
                .zip(default)
                .all(|(value, default)| value == default)
            && values[default.len()..].iter().all(|value| *value == 0)
    }

    /// Restores a symbol to its default state. Instance symbols are unbound;
    /// primitives return to their recorded default words.
    pub fn reset_to_default(&mut self, symbol: u32) {
        if !self.has_value_slot(symbol) || self.is_class_member(symbol) {
            return;
        }
        if self.is_instance_symbol(symbol) {
            if let Some(slot) = self
                .bindings
                .get_mut(usize::try_from(symbol).unwrap_or(usize::MAX))
            {
                *slot = 0;
            }
            return;
        }
        let Ok(index) = usize::try_from(symbol) else {
            return;
        };
        let default = self.defaults.get(index).and_then(Option::as_ref).cloned();
        let Some(storage) = self.values.get(index).and_then(Option::as_ref) else {
            return;
        };
        let words = if let TypedInstance::Generic(variable) = storage {
            variable.len().max(default.as_ref().map_or(0, Vec::len))
        } else {
            return;
        };

        let mut values = vec![0; words];
        if let Some(default) = default {
            for (value, default) in values.iter_mut().zip(default) {
                *value = default;
            }
        }
        self.restore_values(symbol, &values);
    }

    /// Word indices of an instance symbol's string members, for dynamic-string
    /// sanitizing. A string global returns its own slot words; an instance symbol
    /// returns the word offsets of the string members of its class. Other kinds
    /// return an empty list.
    #[must_use]
    pub fn string_word_indices(&self, symbol: u32) -> Vec<u32> {
        let Ok(symbol_index) = usize::try_from(symbol) else {
            return Vec::new();
        };
        let Some(entry) = self.symbols.get(symbol_index) else {
            return Vec::new();
        };
        if entry.kind == SymbolKind::String {
            return (0..entry.element_count).collect();
        }
        if entry.kind != SymbolKind::Instance {
            return Vec::new();
        }
        let Some(class_symbol) = self.class_symbol_of(symbol) else {
            return Vec::new();
        };
        self.class_string_words
            .get(&class_symbol)
            .cloned()
            .unwrap_or_default()
    }

    /// Whether a symbol has its own value slot or is an instance binding.
    #[must_use]
    pub fn has_value_slot(&self, symbol: u32) -> bool {
        self.is_instance_symbol(symbol)
            || self
                .values
                .get(usize::try_from(symbol).unwrap_or(usize::MAX))
                .is_some_and(Option::is_some)
    }

    /// Symbols of kind [`SymbolKind::Instance`], in symbol order.
    pub fn instance_symbols(&self) -> impl Iterator<Item = u32> + '_ {
        self.symbols
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                (entry.kind == SymbolKind::Instance)
                    .then(|| u32::try_from(index).ok())
                    .flatten()
            })
    }

    /// Generic storage of a symbol, `None` for typed classes and symbols
    /// without a value slot.
    #[must_use]
    pub fn variable(&self, symbol: u32) -> Option<&GenericVariable> {
        if let Some(storage) = self
            .values
            .get(usize::try_from(symbol).ok()?)
            .and_then(Option::as_ref)
        {
            return storage.generic();
        }
        self.instance(symbol)?.generic()
    }

    /// Mutable generic storage of a symbol.
    pub fn variable_mut(&mut self, symbol: u32) -> Option<&mut GenericVariable> {
        if self
            .values
            .get(usize::try_from(symbol).ok()?)
            .is_some_and(Option::is_some)
        {
            return self
                .values
                .get_mut(usize::try_from(symbol).ok()?)?
                .as_mut()?
                .generic_mut();
        }
        let object = self.resolve_object(symbol)?;
        self.objects.get_mut(object)?.value.generic_mut()
    }

    /// Reads element `element` of a global/variable or the binding of an
    /// instance symbol. Instance symbols are scalar references, only element 0
    /// is meaningful.
    #[must_use]
    pub fn read_symbol(&self, symbol: u32, element: u32) -> i32 {
        if self.is_instance_symbol(symbol) {
            if element != 0 {
                println!("error: read of instance symbol({symbol}), element({element}) ignored");
                return -1;
            }
            let binding = self.binding(symbol);
            // A declared instance definition with code denotes itself while it is
            // unbound; plain instance variables/context slots stay zero when
            // cleared. This keeps compile-time references such as `C_Info.npc`
            // readable before the target object is spawned.
            return if binding != 0 || !self.has_function(symbol) {
                binding
            } else {
                i32::try_from(symbol).unwrap_or_default()
            };
        }
        let Some(storage) = self
            .values
            .get(usize::try_from(symbol).unwrap_or(usize::MAX))
            .and_then(Option::as_ref)
        else {
            println!("error: read of symbol({symbol}) without a value slot");
            return -1;
        };
        let TypedInstance::Generic(variable) = storage else {
            println!("error: read of non-generic symbol({symbol})");
            return -1;
        };
        variable.get(element).unwrap_or_else(|| {
            println!(
                "error: read of symbol({symbol}), element({element}) outside {} words",
                variable.len()
            );
            -1
        })
    }

    /// Writes element `element` of a symbol. Instance symbols are scalar
    /// references, only element 0 is meaningful.
    pub fn write_symbol(&mut self, symbol: u32, element: u32, value: i32) {
        if self.is_const(symbol) {
            println!("error: write of const symbol({symbol}), element({element}) ignored");
            return;
        }
        self.write_symbol_unchecked(symbol, element, value);
    }

    fn write_symbol_unchecked(&mut self, symbol: u32, element: u32, value: i32) {
        if self.is_instance_symbol(symbol) {
            if element != 0 {
                println!("error: write of instance symbol({symbol}), element({element}) ignored");
                return;
            }
            let binding = if value == 0 {
                0
            } else {
                let raw = u32::try_from(value).unwrap_or_default();
                self.resolve_object(raw)
                    .and_then(|object| i32::try_from(object).ok())
                    .unwrap_or(value)
            };
            if let Some(slot) = self
                .bindings
                .get_mut(usize::try_from(symbol).unwrap_or(usize::MAX))
            {
                *slot = binding;
            }
            return;
        }
        let Some(storage) = self
            .values
            .get_mut(usize::try_from(symbol).unwrap_or(usize::MAX))
            .and_then(Option::as_mut)
        else {
            println!("error: write of symbol({symbol}) without a value slot");
            return;
        };
        let TypedInstance::Generic(variable) = storage else {
            println!("error: write of non-generic symbol({symbol})");
            return;
        };
        if !variable.set(element, value) {
            println!("error: write of symbol({symbol}), element({element}) failed");
        }
    }

    /// Snapshot of a primitive symbol's value slot. Instance symbols have no
    /// value slot of their own; their objects are snapshotted separately.
    #[must_use]
    pub fn snapshot_values(&self, symbol: u32) -> Option<Vec<i32>> {
        let storage = self
            .values
            .get(usize::try_from(symbol).ok()?)
            .and_then(Option::as_ref)?;
        storage.generic().map(|variable| variable.words().to_vec())
    }

    /// Writes a dense word vector produced by [`Self::snapshot_values`] back
    /// into a primitive symbol's value slot.
    pub fn restore_values(&mut self, symbol: u32, values: &[i32]) {
        let Some(storage) = self
            .values
            .get_mut(usize::try_from(symbol).unwrap_or(usize::MAX))
            .and_then(Option::as_mut)
        else {
            println!("error: restore of symbol({symbol}) without a value slot");
            return;
        };
        let TypedInstance::Generic(variable) = storage else {
            println!("error: restore of non-generic symbol({symbol})");
            return;
        };
        for (index, value) in values.iter().enumerate() {
            if let Ok(index) = u32::try_from(index) {
                variable.set(index, *value);
            }
        }
    }

    /// Snapshot of an object. Word 0 of a `C_Npc`/`C_Item` record is the source
    /// symbol id; the remaining modeled fields follow at their record offsets.
    #[must_use]
    pub fn snapshot_object(&self, object: u32) -> Option<Vec<i32>> {
        let object = self.resolve_object(object)?;
        let object = self.objects.get(object)?;
        if let TypedInstance::Generic(variable) = &object.value {
            return Some(variable.words().to_vec());
        }
        let class = object.value.class()?;
        let mut values = vec![0; typed_words_len(class)];
        if class.uses_reference_word()
            && let Some(first) = values.first_mut()
        {
            *first = i32::try_from(object.source).unwrap_or_default();
        }
        for (index, value) in values.iter_mut().enumerate() {
            let byte_offset = u32::try_from(index).ok()?.checked_mul(4)?;
            if byte_offset == 0 && class.uses_reference_word() {
                continue;
            }
            let Some((slot, element)) = flat_word_slot(class, byte_offset) else {
                continue;
            };
            if let Some(stored) = object.value.read(slot.offset, element) {
                *value = stored;
            }
        }
        Some(values)
    }

    /// Writes a dense word vector produced by [`Self::snapshot_object`] back
    /// into an object. Word 0 of a reference record is skipped.
    pub fn restore_object(&mut self, object: u32, values: &[i32]) {
        let Some(object) = self.resolve_object(object) else {
            println!("error: restore of missing object({object})");
            return;
        };
        let class = self
            .objects
            .get(object)
            .and_then(|object| object.value.class());
        for (index, value) in values.iter().enumerate() {
            if index == 0 && class.is_some_and(ClassKind::uses_reference_word) {
                continue;
            }
            let Ok(index) = u32::try_from(index) else {
                continue;
            };
            let Some(byte_offset) = index.checked_mul(4) else {
                continue;
            };
            if let Some(class) = class
                && flat_word_slot(class, byte_offset).is_none()
            {
                continue;
            }
            self.write_object_word(object, byte_offset, *value);
        }
    }

    /// Writes every word of a symbol's initial values. Instance symbols store
    /// their template defaults, used when an object is created.
    pub fn write_values(&mut self, symbol: u32, values: &[i32]) {
        if self.is_instance_symbol(symbol) {
            let index = usize::try_from(symbol).unwrap_or(usize::MAX);
            if self.defaults.len() <= index {
                self.defaults.resize(index + 1, None);
            }
            self.defaults[index] = Some(values.to_vec());
            return;
        }
        for (element, value) in values.iter().enumerate() {
            let element = u32::try_from(element).unwrap_or(u32::MAX);
            self.write_symbol_unchecked(symbol, element, *value);
        }
    }

    fn write_object_values(&mut self, object: u32, values: &[i32]) {
        let class = self
            .objects
            .get(object)
            .and_then(|object| object.value.class());
        for (index, value) in values.iter().enumerate() {
            let Some(byte_offset) = u32::try_from(index)
                .ok()
                .and_then(|index| index.checked_mul(4))
            else {
                continue;
            };
            if let Some(class) = class {
                if byte_offset == 0 && class.uses_reference_word() {
                    continue;
                }
                if flat_word_slot(class, byte_offset).is_none() {
                    continue;
                }
            }
            self.write_object_word(object, byte_offset, *value);
        }
    }

    fn write_object_word(&mut self, object: u32, byte_offset: u32, value: i32) {
        let Some(object) = self.objects.get_mut(object) else {
            return;
        };
        if let TypedInstance::Generic(variable) = &mut object.value {
            if !variable.set(byte_offset / 4, value) {
                println!("error: write of object({object:?}), offset({byte_offset}) failed");
            }
            return;
        }
        let Some(class) = object.value.class() else {
            return;
        };
        if byte_offset == 0 && class.uses_reference_word() {
            return;
        }
        let Some((slot, element)) = flat_word_slot(class, byte_offset) else {
            println!(
                "error: {}.<instance> offset({byte_offset}) is not modeled (write)",
                class.name()
            );
            return;
        };
        if !object.value.write(slot.offset, element, value) {
            println!(
                "error: {}.{}[{}] is not modeled (write)",
                class.name(),
                slot.member,
                element
            );
        }
    }

    /// Reads the object record word at `byte_offset`.
    #[must_use]
    pub fn read_instance_word(&self, instance: u32, byte_offset: u32) -> i32 {
        let Some(resolved) = self.resolve_object(instance) else {
            if instance != 0 {
                println!("error: read of instance({instance}) without a value slot");
            }
            return -1;
        };
        let instance = resolved;
        let Some(object) = self.objects.get(instance) else {
            return -1;
        };
        if let TypedInstance::Generic(variable) = &object.value {
            return variable.get(byte_offset / 4).unwrap_or_else(|| {
                println!(
                    "error: read of instance({instance}), offset({byte_offset}) outside {} words",
                    variable.len()
                );
                -1
            });
        }
        let Some(class) = object.value.class() else {
            return -1;
        };
        if byte_offset == 0 && class.uses_reference_word() {
            return i32::try_from(object.source).unwrap_or_default();
        }
        self.read_typed_word(instance, class, &object.value, byte_offset)
    }

    /// Writes the object record word at `byte_offset`.
    pub fn write_instance_word(&mut self, instance: u32, byte_offset: u32, value: i32) {
        let Some(resolved) = self.resolve_object(instance) else {
            if instance != 0 {
                println!("error: write of instance({instance}) without a value slot");
            }
            return;
        };
        let instance = resolved;
        let uses_reference = self
            .objects
            .get(instance)
            .and_then(|object| object.value.class())
            .is_some_and(ClassKind::uses_reference_word);
        if byte_offset == 0 && uses_reference {
            return;
        }
        self.write_object_word(instance, byte_offset, value);
    }

    /// Reads a class member of an object.
    #[must_use]
    pub fn read_member(&self, instance: u32, member: u32, element: u32) -> i32 {
        let Some(resolved) = self.resolve_object(instance) else {
            if instance != 0 {
                println!("error: read of instance({instance}) without a value slot");
            }
            return -1;
        };
        let instance = resolved;
        let Some(object) = self.objects.get(instance) else {
            return -1;
        };
        let Some(entry) = self.member(object.source, member) else {
            return -1;
        };
        if let TypedInstance::Generic(variable) = &object.value {
            let index = entry.address_or_offset / 4 + element;
            return variable.get(index).unwrap_or_else(|| {
                println!(
                    "error: read of {}.{member}[{element}] outside {} words",
                    entry.name,
                    variable.len()
                );
                -1
            });
        }
        let Some(class) = object.value.class() else {
            return -1;
        };
        object
            .value
            .read(entry.address_or_offset, element)
            .unwrap_or_else(|| {
                println!(
                    "error: {}.{}[{}] is not modeled (read)",
                    class.name(),
                    member_name(entry),
                    element
                );
                -1
            })
    }

    /// Writes a class member of an object.
    pub fn write_member(&mut self, instance: u32, member: u32, element: u32, value: i32) {
        let Some(resolved) = self.resolve_object(instance) else {
            if instance != 0 {
                println!("error: write of instance({instance}) without a value slot");
            }
            return;
        };
        let instance = resolved;
        let Some(source) = self.objects.get(instance).map(|object| object.source) else {
            return;
        };
        let Some(entry) = self.member(source, member) else {
            return;
        };
        let offset = entry.address_or_offset;
        let info_npc = self
            .objects
            .get(instance)
            .and_then(|object| object.value.class())
            == Some(ClassKind::Info)
            && element == 0
            && member_name(entry).eq_ignore_ascii_case("npc");
        let mut value = value;
        if info_npc
            && let Ok(raw) = u32::try_from(value)
            && let Some(source) = self.source_of(raw)
        {
            // `C_Info.npc` identifies a dialog owner by symbol; store the source
            // symbol so infos can be grouped before the npc is spawned.
            value = i32::try_from(source).unwrap_or(value);
        }
        self.write_object_word(instance, offset + element * 4, value);
    }

    /// Snapshot of an npc object.
    #[must_use]
    pub fn npc(&self, instance: u32) -> Option<Npc> {
        match self.instance(instance)? {
            TypedInstance::Npc(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Shared `C_Npc` handle of an object, `None` for another class.
    #[must_use]
    pub fn npc_handle(&self, instance: u32) -> Option<Arc<RwLock<Npc>>> {
        self.instance(instance)?.npc().cloned()
    }

    /// Sets `C_Npc.wp`, the waypoint the npc is currently assigned to. The
    /// engine writes it when a routine or AI state starts and scripts read it
    /// back through `self.wp` (for example `C_RefuseTalk`). `false` when the
    /// object is not an npc.
    pub fn set_npc_waypoint(&mut self, instance: u32, waypoint: Option<StringId>) -> bool {
        let Some(storage) = self.instance_mut(instance) else {
            return false;
        };
        let TypedInstance::Npc(handle) = storage else {
            return false;
        };
        write_lock(handle).waypoint = waypoint;
        true
    }

    /// Sets `C_Npc.daily_routine`, the routine function `Npc_ExchangeRoutine`
    /// replaces. `false` when the object is not an npc.
    pub fn set_npc_daily_routine(&mut self, instance: u32, routine: Option<FunctionId>) -> bool {
        let Some(storage) = self.instance_mut(instance) else {
            return false;
        };
        let TypedInstance::Npc(handle) = storage else {
            return false;
        };
        write_lock(handle).daily_routine = routine;
        true
    }

    /// Snapshot of an item object.
    #[must_use]
    pub fn item(&self, instance: u32) -> Option<Item> {
        match self.instance(instance)? {
            TypedInstance::Item(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Shared `C_Item` handle of an object, `None` for another class.
    #[must_use]
    pub fn item_handle(&self, instance: u32) -> Option<Arc<RwLock<Item>>> {
        self.instance(instance)?.item().cloned()
    }

    /// Snapshot of a menu object.
    #[must_use]
    pub fn menu(&self, instance: u32) -> Option<Menu> {
        match self.instance(instance)? {
            TypedInstance::Menu(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Snapshot of a menu item object.
    #[must_use]
    pub fn menu_item(&self, instance: u32) -> Option<MenuItem> {
        match self.instance(instance)? {
            TypedInstance::MenuItem(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Snapshot of a dialog info object.
    #[must_use]
    pub fn info(&self, instance: u32) -> Option<Info> {
        match self.instance(instance)? {
            TypedInstance::Info(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Snapshot of a guild values object.
    #[must_use]
    pub fn gil_values(&self, instance: u32) -> Option<GilValues> {
        match self.instance(instance)? {
            TypedInstance::GilValues(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Snapshot of a mission object.
    #[must_use]
    pub fn mission(&self, instance: u32) -> Option<Mission> {
        match self.instance(instance)? {
            TypedInstance::Mission(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Snapshot of a focus object.
    #[must_use]
    pub fn focus(&self, instance: u32) -> Option<Focus> {
        match self.instance(instance)? {
            TypedInstance::Focus(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Snapshot of an item reaction object.
    #[must_use]
    pub fn item_react(&self, instance: u32) -> Option<ItemReact> {
        match self.instance(instance)? {
            TypedInstance::ItemReact(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Snapshot of a spell object.
    #[must_use]
    pub fn spell(&self, instance: u32) -> Option<Spell> {
        match self.instance(instance)? {
            TypedInstance::Spell(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    /// Snapshot of an svm object.
    #[must_use]
    pub fn svm(&self, instance: u32) -> Option<Svm> {
        match self.instance(instance)? {
            TypedInstance::Svm(handle) => Some(read_lock(handle).clone()),
            _ => None,
        }
    }

    fn read_typed_word(
        &self,
        instance: u32,
        class: ClassKind,
        storage: &TypedInstance,
        byte_offset: u32,
    ) -> i32 {
        let Some((slot, element)) = flat_word_slot(class, byte_offset) else {
            println!(
                "error: {}.<instance> offset({byte_offset}) is not modeled (read)",
                class.name()
            );
            return -1;
        };
        storage.read(slot.offset, element).unwrap_or_else(|| {
            println!(
                "error: read of instance({instance}), {}.{}[{}] is not modeled",
                class.name(),
                slot.member,
                element
            );
            -1
        })
    }

    fn member(&self, source: u32, member: u32) -> Option<&SymbolEntry> {
        let entry = self.symbols.get(usize::try_from(member).ok()?)?;
        if !entry.is_class_member {
            println!("error: symbol({member}) is not a class member");
            return None;
        }
        if let Some(parent) = entry.parent
            && let Some(instance_class) = self.class_symbol_of(source)
            && instance_class != parent
        {
            println!("error: member({member}) does not belong to instance({source})");
            return None;
        }
        Some(entry)
    }

    fn class_symbol(&self, class_name: &str) -> Option<u32> {
        self.symbols.iter().enumerate().find_map(|(index, entry)| {
            (entry.kind == SymbolKind::Class && entry.name.eq_ignore_ascii_case(class_name))
                .then(|| u32::try_from(index).ok())
                .flatten()
        })
    }

    #[cfg(test)]
    fn find_member_id(&self, class_name: &str, member_name: &str) -> Option<u32> {
        let class = self.class_symbol(class_name)?;
        self.symbols.iter().enumerate().find_map(|(index, entry)| {
            if !entry.is_class_member || entry.parent != Some(class) {
                return None;
            }
            member_name_str(&entry.name)
                .eq_ignore_ascii_case(member_name)
                .then(|| u32::try_from(index).ok())
                .flatten()
        })
    }

    fn class_symbol_of(&self, symbol: u32) -> Option<u32> {
        let symbol = self.object(symbol).map_or(symbol, |object| object.source);
        self.symbol_class
            .get(usize::try_from(symbol).ok()?)
            .copied()
            .flatten()
    }
}

fn member_name(entry: &SymbolEntry) -> &str {
    member_name_str(&entry.name)
}

fn member_name_str(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(_, member)| member)
}

/// Number of words of a typed instance record, dense through the last modeled
/// field (or just the reference word when no field is modeled).
fn typed_words_len(class: ClassKind) -> usize {
    let mut words = usize::from(class.uses_reference_word());
    for slot in class.field_slots() {
        let end_word = usize::try_from(slot.offset / 4)
            .unwrap_or_default()
            .saturating_add(usize::try_from(slot.element).unwrap_or_default())
            .saturating_add(usize::try_from(slot.count).unwrap_or_default());
        words = words.max(end_word);
    }
    words
}

type FlatWordSlot = Option<(&'static FieldSlot, u32)>;

/// Word-indexed view of [`ClassKind::field_slots`], built once at first use.
static FLAT_WORD_SLOTS: LazyLock<[Vec<FlatWordSlot>; CLASS_COUNT]> = LazyLock::new(|| {
    CLASS_KINDS.map(|class| {
        let mut table = vec![None; typed_words_len(class)];
        for slot in class.field_slots() {
            let start = usize::try_from(slot.offset / 4).unwrap_or_default()
                + usize::try_from(slot.element).unwrap_or_default();
            for element in 0..slot.count {
                let word = start + usize::try_from(element).unwrap_or_default();
                table[word] = Some((slot, slot.element + element));
            }
        }
        table
    })
});

fn flat_word_slot(class: ClassKind, byte_offset: u32) -> Option<(&'static FieldSlot, u32)> {
    let word = usize::try_from(byte_offset / 4).ok()?;
    FLAT_WORD_SLOTS[class.index()].get(word).copied().flatten()
}

fn typed_instance(class: ClassKind) -> TypedInstance {
    match class {
        ClassKind::Npc => TypedInstance::Npc(Arc::new(RwLock::new(Npc::default()))),
        ClassKind::Item => TypedInstance::Item(Arc::new(RwLock::new(Item::default()))),
        ClassKind::Menu => TypedInstance::Menu(Arc::new(RwLock::new(Menu::default()))),
        ClassKind::MenuItem => TypedInstance::MenuItem(Arc::new(RwLock::new(MenuItem::default()))),
        ClassKind::Info => TypedInstance::Info(Arc::new(RwLock::new(Info::default()))),
        ClassKind::GilValues => {
            TypedInstance::GilValues(Arc::new(RwLock::new(GilValues::default())))
        }
        ClassKind::Mission => TypedInstance::Mission(Arc::new(RwLock::new(Mission))),
        ClassKind::Focus => TypedInstance::Focus(Arc::new(RwLock::new(Focus::default()))),
        ClassKind::ItemReact => TypedInstance::ItemReact(Arc::new(RwLock::new(ItemReact))),
        ClassKind::Spell => TypedInstance::Spell(Arc::new(RwLock::new(Spell::default()))),
        ClassKind::Svm => TypedInstance::Svm(Arc::new(RwLock::new(Svm::default()))),
    }
}

fn read_lock<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

fn write_lock<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::StringId;

    fn decl<'a>(
        name: &'a str,
        kind: SymbolKind,
        is_class_member: bool,
        offset: u32,
        elements: u32,
        parent: Option<u32>,
    ) -> SymbolDecl<'a> {
        SymbolDecl {
            name,
            kind,
            is_const: false,
            is_class_member,
            address_or_offset: offset,
            element_count: elements,
            has_function: false,
            parent,
        }
    }

    fn add_npc_symbols(registry: &mut TypedRegistry) -> (u32, u32) {
        let class = registry.add_symbol(decl("c_npc", SymbolKind::Class, false, 0, 0, None));
        for (name, offset, elements) in [
            ("id", 288, 1),
            ("name", 292, 5),
            ("slot", 392, 1),
            ("effect", 412, 1),
            ("npctype", 432, 1),
            ("flags", 436, 1),
            ("attribute", 440, 8),
            ("hitchance", 472, 5),
            ("protection", 492, 8),
            ("damage", 524, 8),
            ("damagetype", 556, 1),
            ("guild", 560, 1),
            ("level", 564, 1),
            ("mission", 568, 5),
            ("fight_tactic", 588, 1),
            ("weapon", 592, 1),
            ("voice", 596, 1),
            ("voicepitch", 600, 1),
            ("bodymass", 604, 1),
            ("daily_routine", 608, 1),
            ("start_aistate", 612, 1),
            ("spawnpoint", 616, 1),
            ("spawndelay", 636, 1),
            ("senses", 640, 1),
            ("senses_range", 644, 1),
            ("aivar", 648, 100),
            ("wp", 1048, 1),
            ("exp", 1068, 1),
            ("exp_next", 1072, 1),
            ("lp", 1076, 1),
            ("bodystateinterruptableoverride", 1080, 1),
            ("nofocus", 1084, 1),
        ] {
            registry.add_symbol(decl(
                name,
                SymbolKind::Int,
                true,
                offset,
                elements,
                Some(class),
            ));
        }
        let instance = registry.add_symbol(decl(
            "test_npc",
            SymbolKind::Instance,
            false,
            0,
            272,
            Some(class),
        ));
        (class, instance)
    }

    fn npc_defaults() -> Vec<i32> {
        let mut defaults = vec![0; 272];
        defaults[288 / 4] = 5;
        defaults[292 / 4] = 7;
        defaults[296 / 4] = 9;
        defaults[392 / 4] = 100;
        defaults[412 / 4] = 101;
        defaults[432 / 4] = 2;
        defaults[436 / 4] = 4;
        defaults[440 / 4] = 100;
        defaults[440 / 4 + 1] = 200;
        defaults[440 / 4 + 2] = 55;
        defaults[440 / 4 + 6] = 77;
        defaults[472 / 4] = 11;
        defaults[492 / 4 + 1] = 12;
        defaults[524 / 4 + 2] = 13;
        defaults[556 / 4] = 3;
        defaults[560 / 4] = 6;
        defaults[564 / 4] = 7;
        defaults[568 / 4] = 8;
        defaults[588 / 4] = 9;
        defaults[592 / 4] = 10;
        defaults[596 / 4] = 11;
        defaults[600 / 4] = 12;
        defaults[604 / 4] = 80;
        defaults[608 / 4] = 300;
        defaults[612 / 4] = 301;
        defaults[616 / 4] = 102;
        defaults[636 / 4] = 5;
        defaults[640 / 4] = 6;
        defaults[644 / 4] = 1000;
        defaults[648 / 4 + 4] = 3;
        defaults[1048 / 4] = 102;
        defaults[1068 / 4] = 1000;
        defaults[1080 / 4] = 1;
        defaults[1084 / 4] = 1;
        defaults
    }

    fn npc_registry() -> (TypedRegistry, u32, u32) {
        let mut registry = TypedRegistry::new();
        let (_, symbol) = add_npc_symbols(&mut registry);
        registry.finish();
        registry.write_values(symbol, &npc_defaults());
        let object = registry.init_object(symbol).expect("npc object");
        (registry, symbol, object)
    }

    #[test]
    fn instance_symbols_are_bindings_without_records() {
        let (registry, symbol, object) = npc_registry();
        assert_eq!(registry.binding(symbol), object as i32);
        assert_eq!(registry.read_symbol(symbol, 0), object as i32);
        assert_eq!(registry.source_of(object), Some(symbol));
        assert_eq!(registry.class_of(object), Some(ClassKind::Npc));

        // A fresh symbol without an object does not allocate a record.
        assert!(registry.values[0].is_none());
    }

    #[test]
    fn every_spawn_is_an_independent_object() {
        let (mut registry, symbol, first) = npc_registry();
        let attribute = registry
            .find_member_id("c_npc", "attribute")
            .expect("member");
        let original = registry.read_member(first, attribute, 0);

        let second = registry.init_object(symbol).expect("second object");
        assert_ne!(first, second);
        assert_eq!(registry.binding(symbol), second as i32);
        assert_eq!(registry.read_member(second, attribute, 0), 100);

        registry.write_member(second, attribute, 0, 9);
        assert_eq!(registry.read_member(second, attribute, 0), 9);
        assert_eq!(registry.read_member(first, attribute, 0), original);
        assert_eq!(registry.npc(second).expect("npc").guild, 6);
    }

    #[test]
    fn typed_npc_reads_and_writes_semantic_fields() {
        let (mut registry, _symbol, object) = npc_registry();
        let npc = registry.npc(object).expect("npc");
        assert_eq!(npc.id, 5);
        assert_eq!(npc.hitpoints, 100);
        assert_eq!(npc.hitpoints_max, 200);
        assert_eq!(npc.mana, 55);
        assert_eq!(npc.regenerate_hp, 77);
        assert_eq!(npc.guild, 6);
        assert_eq!(npc.daily_routine, FunctionId::new(300));
        assert_eq!(npc.start_aistate, FunctionId::new(301));
        assert_eq!(npc.waypoint, StringId::new(102));

        let guild = registry.find_member_id("c_npc", "guild").expect("member");
        registry.write_member(object, guild, 0, 12);
        assert_eq!(registry.npc(object).expect("npc").guild, 12);
    }

    #[test]
    fn set_npc_daily_routine_replaces_the_routine_function() {
        let (mut registry, _symbol, object) = npc_registry();
        let routine = FunctionId::new(77);
        assert!(registry.set_npc_daily_routine(object, routine));
        assert_eq!(registry.npc(object).expect("npc").daily_routine, routine);
    }

    #[test]
    fn object_snapshot_round_trips() {
        let (mut registry, _symbol, object) = npc_registry();
        let attribute = registry
            .find_member_id("c_npc", "attribute")
            .expect("member");
        registry.write_member(object, attribute, 0, 42);

        let values = registry.snapshot_object(object).expect("snapshot");
        assert_eq!(values[0], registry.source_of(object).unwrap() as i32);
        assert_eq!(values[288 / 4], 5);
        assert_eq!(values[440 / 4 + 1], 200);

        registry.write_member(object, attribute, 0, 0);
        registry.restore_object(object, &values);
        assert_eq!(registry.read_member(object, attribute, 0), 42);
    }

    #[test]
    fn instance_variables_share_one_binding_slot() {
        let mut registry = TypedRegistry::new();
        let (class, instance) = add_npc_symbols(&mut registry);
        let variable = registry.add_symbol(decl(
            "agon",
            SymbolKind::Instance,
            false,
            0,
            200,
            Some(class),
        ));
        registry.finish();
        assert_eq!(registry.class_of(variable), None);
        assert_eq!(registry.read_symbol(variable, 0), 0);

        let object = registry.init_object(instance).expect("npc object");
        registry.write_symbol(variable, 0, object as i32);
        assert_eq!(registry.read_symbol(variable, 0), object as i32);
        assert_eq!(registry.resolve_object(variable), Some(object));
    }

    #[test]
    fn primitive_symbols_stay_generic() {
        let mut registry = TypedRegistry::new();
        let int_symbol = registry.add_symbol(decl("test_int", SymbolKind::Int, false, 0, 2, None));
        registry.finish();
        registry.write_values(int_symbol, &[1, 2]);
        assert_eq!(registry.read_symbol(int_symbol, 0), 1);
        assert_eq!(registry.read_symbol(int_symbol, 1), 2);
        registry.write_symbol(int_symbol, 1, 7);
        assert_eq!(registry.read_symbol(int_symbol, 1), 7);
    }

    #[test]
    fn const_symbols_have_read_only_storage() {
        let mut registry = TypedRegistry::new();
        let const_array = registry.add_symbol(SymbolDecl {
            name: "txt_talents",
            kind: SymbolKind::String,
            is_const: true,
            is_class_member: false,
            address_or_offset: 0,
            element_count: 3,
            has_function: false,
            parent: None,
        });
        registry.finish();

        assert!(registry.is_const(const_array));
        assert!(registry.has_value_slot(const_array));
        registry.write_values(const_array, &[101, 102, 103]);
        assert_eq!(registry.read_symbol(const_array, 0), 101);
        assert_eq!(registry.read_symbol(const_array, 2), 103);

        registry.write_symbol(const_array, 0, 999);
        assert_eq!(registry.read_symbol(const_array, 0), 101);
    }

    #[test]
    fn class_members_are_reported() {
        let (registry, instance, object) = npc_registry();
        assert!(!registry.is_class_member(instance));
        let attribute = registry
            .find_member_id("c_npc", "attribute")
            .expect("member");
        assert!(registry.is_class_member(attribute));
        // The proxy symbol has no storage but resolves to its object.
        assert_eq!(registry.class_of(instance), Some(ClassKind::Npc));
        assert_eq!(registry.source_of(object), Some(instance));
    }

    #[test]
    fn string_word_indices_cover_globals_and_class_members() {
        let mut registry = TypedRegistry::new();
        let global = registry.add_symbol(decl("txt_global", SymbolKind::String, false, 0, 3, None));
        let class = registry.add_symbol(decl("c_test", SymbolKind::Class, false, 0, 0, None));
        registry.add_symbol(decl("text", SymbolKind::String, true, 296, 2, Some(class)));
        let instance = registry.add_symbol(decl(
            "test_inst",
            SymbolKind::Instance,
            false,
            0,
            4,
            Some(class),
        ));
        registry.finish();

        assert_eq!(registry.string_word_indices(global), vec![0, 1, 2]);
        assert_eq!(registry.string_word_indices(instance), vec![74, 75]);
    }

    #[test]
    fn snapshot_and_restore_generic_values() {
        let mut registry = TypedRegistry::new();
        let symbol = registry.add_symbol(decl("test_int", SymbolKind::Int, false, 0, 4, None));
        registry.finish();
        registry.write_values(symbol, &[1, 2, 3, 4]);

        let snapshot = registry.snapshot_values(symbol).expect("snapshot");
        assert_eq!(snapshot, vec![1, 2, 3, 4]);

        registry.write_values(symbol, &[9, 9, 9, 9]);
        registry.restore_values(symbol, &snapshot);
        assert_eq!(registry.snapshot_values(symbol), Some(vec![1, 2, 3, 4]));
    }

    #[test]
    fn default_values_are_tracked_and_reset() {
        let mut registry = TypedRegistry::new();
        let symbol = registry.add_symbol(decl("test_int", SymbolKind::Int, false, 0, 4, None));
        registry.finish();
        registry.write_values(symbol, &[0, 0, 0, 0]);
        registry.set_default_values(symbol, &[1, 2, 0, 0]);
        registry.write_symbol(symbol, 0, 9);
        registry.reset_to_default(symbol);
        assert_eq!(registry.read_symbol(symbol, 0), 1);
        assert_eq!(registry.read_symbol(symbol, 1), 2);
        assert_eq!(registry.read_symbol(symbol, 2), 0);
    }

    #[test]
    fn clearing_objects_unbinds_symbols() {
        let (mut registry, symbol, object) = npc_registry();
        assert!(registry.source_of(object).is_some());
        registry.clear_objects();
        assert_eq!(registry.binding(symbol), 0);
        assert!(registry.source_of(object).is_none());
        assert_eq!(registry.object_count(), 0);
        // Re-init still starts from the template defaults.
        let next = registry.init_object(symbol).expect("object");
        assert_eq!(registry.npc(next).expect("npc").guild, 6);
    }
}
