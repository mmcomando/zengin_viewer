use super::*;

impl ImportCallState {
    /// Canonical (lowercased) content of a string symbol id argument.
    pub fn canon_string_arg(&self, raw: i32) -> Option<StringCanon> {
        let id = self.symbol_table.string(raw)?;
        self.get_canon_string(id)
    }

    /// Fetches the string content of a raw string table entry, `None` only
    /// when the id is out of range (empty strings are valid values, see
    /// `SymbolTable::string_content`). Static entries are resolved by a table
    /// loaded at startup, dynamic ids resolve from the `DYN_STRINGS` mirror:
    /// import handlers must not call back into the guest while a script
    /// function is running.
    pub fn get_string_non_0(&self, raw: i32) -> Option<String> {
        self.symbol_table.string_content(raw)
    }

    /// Raw bytes of a string id of either kind (static table entry or dynamic
    /// ring slot), empty when the id is invalid
    pub fn get_string_bytes(&self, raw: i32) -> Vec<u8> {
        self.symbol_table.string_bytes(raw).unwrap_or_default()
    }

    /// Records the content a string-returning external returned into the
    /// `DYN_STRINGS` mirror ring, see `SymbolTable::record_dynamic_string`
    pub fn record_dynamic_string(&mut self, content: Vec<u8>) {
        self.symbol_table.record_dynamic_string(content);
    }

    /// Fetches a static string literal with its original case
    pub fn get_show_string(&self, id: StringId) -> Option<ShowString> {
        let string = self.get_string_non_0(id.value())?;
        Some(ShowString::new(string))
    }

    /// Fetches a static string literal as a canonical (lowercased) lookup key,
    /// for names matched case-insensitively (waypoints, spots)
    pub fn get_canon_string(&self, id: StringId) -> Option<StringCanon> {
        let string = self.get_string_non_0(id.value())?;
        Some(StringCanon::new(string))
    }
}
