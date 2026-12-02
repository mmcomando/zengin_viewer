use super::*;

impl mmcomando::zengine_scripts::hlp_scripts::Host for ImportCallState {
    /// Returns whether the two string symbols hold equal text.
    ///
    /// The comparison is case insensitive: the viewer keeps canonical
    /// lowercase waypoint keys while script literals keep their original case,
    /// so `Hlp_StrCmp(Npc_GetNearestWP(self), self.wp)` would otherwise never
    /// match (the retail `Gothic::hlp_strcmp` is an exact comparison).
    fn hlp_strcmp(&mut self, aa: i32, bb: i32) -> i32 {
        let Some(aa) = self.symbol_table.string(aa) else {
            return 0;
        };
        let Some(bb) = self.symbol_table.string(bb) else {
            return 0;
        };
        let aa = self.get_show_string(aa);
        let bb = self.get_show_string(bb);
        match (aa, bb) {
            // Both empty compares equal, like the previous `Option<String>`
            // equality did
            (None, None) => 1,
            (Some(aa), Some(bb)) => i32::from(aa.string().eq_ignore_ascii_case(bb.string())),
            _ => 0,
        }
    }
    /// `1` when both arguments denote the same item type
    /// (`Hlp_IsItem(item, itemInstance)` compares source symbols).
    fn hlp_isitem(&mut self, item: i32, instance_symbol: i32) -> i32 {
        let item = u32::try_from(item)
            .ok()
            .and_then(|raw| self.typed.source_of(raw));
        let instance = u32::try_from(instance_symbol).ok().and_then(|raw| {
            self.typed
                .source_of(raw)
                .or_else(|| self.typed.is_instance_symbol(raw).then_some(raw))
        });
        i32::from(item.is_some() && item == instance)
    }
    /// Source symbol id of an object, or the raw value when it already is an
    /// instance symbol. `-1` for anything else.
    fn hlp_getinstanceid(&mut self, instance: i32) -> i32 {
        let Ok(raw) = u32::try_from(instance) else {
            return -1;
        };
        if let Some(source) = self.typed.source_of(raw) {
            return i32::try_from(source).unwrap_or(-1);
        }
        if self.typed.is_instance_symbol(raw) {
            return instance;
        }
        -1
    }
    /// Random integer in `[0, bound)`, deterministic.
    fn hlp_random(&mut self, bound: i32) -> i32 {
        let bound = bound.max(1) as u32;
        (self.rng.next() % bound) as i32
    }
    /// First object whose source symbol matches the argument, like the engine's
    /// `findNpcById`. `0` when no such object exists.
    fn hlp_getnpc(&mut self, instance_symbol: i32) -> i32 {
        let Ok(raw) = u32::try_from(instance_symbol) else {
            return 0;
        };
        let Some(source) = self
            .typed
            .source_of(raw)
            .or_else(|| self.typed.is_instance_symbol(raw).then_some(raw))
        else {
            return 0;
        };
        let Some(object) = self
            .typed
            .object_ids()
            .filter(|object| self.typed.source_of(*object) == Some(source))
            .min()
        else {
            return 0;
        };
        if self.typed.is_instance_symbol(raw) {
            self.typed.bind(raw, object);
        }
        i32::try_from(object).unwrap_or(0)
    }
    /// An npc argument is valid when it resolves to a live object.
    fn hlp_isvalidnpc(&mut self, npc: i32) -> i32 {
        let Ok(raw) = u32::try_from(npc) else {
            return 0;
        };
        i32::from(self.typed.source_of(raw).is_some())
    }
    /// An item argument is valid when its source symbol is a `C_Item` class
    /// instance, even before the type object itself was materialized.
    fn hlp_isvaliditem(&mut self, item: i32) -> i32 {
        let Ok(raw) = u32::try_from(item) else {
            return 0;
        };
        let source = self
            .typed
            .source_of(raw)
            .or_else(|| self.typed.is_instance_symbol(raw).then_some(raw));
        i32::from(
            source.and_then(|source| self.typed.symbol_class(source))
                == Some(daedalus_typed::ClassKind::Item),
        )
    }
    fake_impl!(hlp_cutsceneplayed(_0) -> i32);
}
