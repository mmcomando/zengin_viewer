use super::*;
use zengin_protocol::{DocumentBounds, DocumentMargins, DocumentModel, DocumentPage};

impl mmcomando::zengine_scripts::doc_scripts::Host for ImportCallState {
    fn doc_create(&mut self) -> i32 {
        self.create_document()
    }
    fn doc_createmap(&mut self) -> i32 {
        self.create_document()
    }
    fn doc_setpages(&mut self, document: i32, count: i32) {
        let count = usize::try_from(count).ok();
        let Some(document) = self.document_mut(document) else {
            return;
        };
        let Some(count) = count.filter(|count| *count < 1024) else {
            return;
        };
        document.pages.resize(count, DocumentPage::default());
    }
    fn doc_setpage(&mut self, document: i32, page: i32, texture: i32, _scale: i32) {
        let Some(image) = self.symbol_table.string_content(texture) else {
            return;
        };
        let Some(document) = self.document_mut(document) else {
            return;
        };
        let page = usize::try_from(page).ok();
        match page.and_then(|page| document.pages.get_mut(page)) {
            Some(slot) => slot.image = image,
            None => document.default_image = image,
        }
    }
    fn doc_setlevel(&mut self, document: i32, level: i32) {
        let Some(level) = self.symbol_table.string_content(level) else {
            return;
        };
        let level = level
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(level.as_str())
            .to_lowercase();
        let Some(document) = self.document_mut(document) else {
            return;
        };
        document.level = Some(level);
    }
    fn doc_setlevelcoords(&mut self, document: i32, left: i32, top: i32, right: i32, bottom: i32) {
        let Some(document) = self.document_mut(document) else {
            return;
        };
        document.bounds = Some(DocumentBounds {
            left,
            top,
            right,
            bottom,
        });
    }
    fn doc_show(&mut self, document: i32) {
        let index = usize::try_from(document).ok();
        let Some(slot) = index.and_then(|index| self.documents.get_mut(index)) else {
            return;
        };
        let Some(document) = slot.take() else {
            return;
        };
        self.output.send(ScriptOutput::ShowDocument(document));
        while self.documents.last().is_some_and(Option::is_none) {
            self.documents.pop();
        }
    }
    fake_impl!(doc_setfont(_0, _1, _2));
    fn doc_setmargins(
        &mut self,
        document: i32,
        page: i32,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        mul: i32,
    ) {
        let margins = DocumentMargins {
            left: left.wrapping_mul(mul),
            top: top.wrapping_mul(mul),
            right: right.wrapping_mul(mul),
            bottom: bottom.wrapping_mul(mul),
        };
        let Some(document) = self.document_mut(document) else {
            return;
        };
        match usize::try_from(page)
            .ok()
            .and_then(|page| document.pages.get_mut(page))
        {
            Some(slot) => slot.margins = Some(margins),
            None => document.margins = margins,
        }
    }
    fn doc_printline(&mut self, document: i32, page: i32, text: i32) {
        let Some(text) = self.symbol_table.string_content(text) else {
            return;
        };
        self.append_document_line(document, page, text);
    }
    fn doc_printlines(&mut self, document: i32, page: i32, text: i32) {
        let Some(text) = self.symbol_table.string_content(text) else {
            return;
        };
        self.append_document_line(document, page, text);
    }
    fake_impl!(doc_open(_0));
    fake_impl!(doc_font(_0));
    fake_impl!(doc_print(_0));
    fake_impl!(doc_mapcoordinates(_0, _1, _2, _3, _4, _5, _6, _7, _8));
}

impl ImportCallState {
    fn create_document(&mut self) -> i32 {
        if let Some(index) = self.documents.iter().position(Option::is_none) {
            self.documents[index] = Some(DocumentModel::default());
            return i32::try_from(index).unwrap_or_default();
        }
        self.documents.push(Some(DocumentModel::default()));
        i32::try_from(self.documents.len() - 1).unwrap_or_default()
    }

    fn document_mut(&mut self, handle: i32) -> Option<&mut DocumentModel> {
        let index = usize::try_from(handle).ok()?;
        self.documents.get_mut(index)?.as_mut()
    }

    fn append_document_line(&mut self, handle: i32, page: i32, line: String) {
        let Some(document) = self.document_mut(handle) else {
            return;
        };
        let Some(page) = usize::try_from(page)
            .ok()
            .and_then(|page| document.pages.get_mut(page))
        else {
            return;
        };
        page.lines.push(line);
    }
}
