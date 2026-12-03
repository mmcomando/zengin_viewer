//! Real dialog line texts loaded from `Ou.bin`.

use std::collections::HashMap;

use bevy::log::error;
use bevy::prelude::Resource;
use zen_kit_rs::cutscene_library::CutsceneLibrary;
use zen_kit_rs::misc::TextEncoding;
use zen_kit_rs::stream::Read;
use zengin_protocol::StringCanon;

use crate::common::gothic2_dir;

/// Real texts of dialog lines loaded from Ou.bin, keyed by Ou.bin block name.
/// Script `AI_Output` references the blocks by the string literal passed to it.
#[derive(Resource, Default)]
pub struct DialogTexts {
    texts: HashMap<StringCanon, String>,
}

impl DialogTexts {
    /// Text of one `AI_Output` block, `None` when the library lacks it.
    pub fn get(&self, block_name: &StringCanon) -> Option<&String> {
        self.texts.get(block_name)
    }
}

/// Loads the cutscene library, falling back to empty texts on failure.
pub fn load_dialog_texts() -> DialogTexts {
    let path = gothic2_dir() + "/_work/Data/Scripts/CONTENT/CUTSCENE/Ou.bin";
    let Some(bytes) = std::fs::read(&path).ok() else {
        error!("Failed to read cutscene library from {path}, dialog lines will miss real texts");
        return DialogTexts::default();
    };
    let read = Read::from_slice(&bytes).expect("failed to create reader for Ou.bin");
    let Some(library) = CutsceneLibrary::load_with_encoding(&read, TextEncoding::Windows1250)
    else {
        println!("Failed to load cutscene library from {path}, dialog lines will miss real texts");
        return DialogTexts::default();
    };

    let blocks = library.blocks();
    let mut texts = HashMap::with_capacity(blocks.len());
    for block in blocks {
        let Some(message) = block.message() else {
            continue;
        };
        texts.insert(StringCanon::new(block.name()), message.text());
    }

    DialogTexts { texts }
}
