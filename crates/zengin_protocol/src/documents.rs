//! Document and map data produced by the `Doc_*` host functions.

/// World rectangle a map page covers, in engine units.
#[derive(Debug, Clone, Copy, Default)]
pub struct DocumentBounds {
    /// Left world coordinate.
    pub left: i32,
    /// Top world coordinate.
    pub top: i32,
    /// Right world coordinate.
    pub right: i32,
    /// Bottom world coordinate.
    pub bottom: i32,
}

/// Text margins of a document page, in page texture pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DocumentMargins {
    /// Left margin.
    pub left: i32,
    /// Top margin.
    pub top: i32,
    /// Right margin.
    pub right: i32,
    /// Bottom margin.
    pub bottom: i32,
}

/// One page of a document.
#[derive(Debug, Clone, Default)]
pub struct DocumentPage {
    /// Short texture name of the page background.
    pub image: String,
    /// Text lines drawn over the page, in print order.
    pub lines: Vec<String>,
    /// Page-specific text margins, `None` when the document default applies.
    pub margins: Option<DocumentMargins>,
}

/// Document requested by `Doc_Show`.
#[derive(Debug, Clone, Default)]
pub struct DocumentModel {
    /// Texture used when a page has no background of its own.
    pub default_image: String,
    /// Text margins used by pages without their own.
    pub margins: DocumentMargins,
    /// Pages in document order.
    pub pages: Vec<DocumentPage>,
    /// Lowercased basename of the level the map belongs to, `None` when unset.
    pub level: Option<String>,
    /// World rectangle of the map, `None` when unset.
    pub bounds: Option<DocumentBounds>,
}
