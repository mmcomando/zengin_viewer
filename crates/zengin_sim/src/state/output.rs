use super::*;

impl ImportCallState {
    /// Queues a game log line for the ECS bridge, empty messages are dropped
    /// (the engine ignores them too).
    pub fn push_print(&mut self, msg: i32) {
        let Some(msg_id) = self.symbol_table.string(msg) else {
            warn_unimplemented!("print with non-string text({msg})");
            return;
        };
        let Some(text) = self.get_string_non_0(msg_id.value()) else {
            return;
        };
        self.output.send(ScriptOutput::PrintLine(text));
    }

    /// Queues an on-screen message for the ECS bridge, empty messages are
    /// dropped (the engine ignores them too)
    pub fn push_screen_message(&mut self, msg: i32, x: i32, y: i32, time: i32) {
        let Some(msg_id) = self.symbol_table.string(msg) else {
            warn_unimplemented!("printscreen with non-string text({msg})");
            return;
        };
        let Some(text) = self.get_string_non_0(msg_id.value()) else {
            return;
        };
        self.output.send(ScriptOutput::ScreenMessage {
            text,
            x,
            y,
            time_sec: time,
        });
    }

    /// Queues a sound for the ECS bridge. `sound` is a string literal with a
    /// `C_SFX` instance name, uppercased here because the script passes it in
    /// arbitrary case while the definitions are stored uppercase.
    pub fn push_sound(&mut self, sound: i32, position: Option<Vec3>) {
        let Some(id) = self.symbol_table.string(sound) else {
            warn!("Sound: name({sound}) is not a string");
            return;
        };
        let Some(name) = self.get_string_non_0(id.value()) else {
            warn!("Sound: name({sound}) has no content");
            return;
        };
        self.output.send(ScriptOutput::Sound {
            name: name.to_uppercase(),
            position,
        });
    }

    /// Queues a sound played at the npc's world position (`Snd_Play3D`,
    /// `AI_Snd_Play`). Falls back to global playback when the npc has no world
    /// entity yet.
    pub fn push_sound_at_npc(&mut self, npc: i32, sound: i32) {
        let Some(npc) = self.symbol_table.instance(npc) else {
            warn!("Sound: npc({npc}) is not an instance");
            return;
        };
        let position = self.npc_state(npc).and_then(|state| state.live.position);
        if position.is_none() {
            warn!(
                "Sound: npc({}) has no world position, playing globally",
                npc.value()
            );
        }
        self.push_sound(sound, position);
    }

    /// Queues an `AI_OutputSVM` line. The name is a `$`-prefixed text key that
    /// the `C_SVM` instance of the speaking voice maps to a speech file.
    pub fn push_svm_line(&mut self, npc: i32, svm_name: i32, overlay: bool) {
        let Some(npc) = self.symbol_table.instance(npc) else {
            warn!("AI_OutputSVM with invalid npc instance({npc})");
            return;
        };
        let Some(svm_id) = self.symbol_table.string(svm_name) else {
            warn!("AI_OutputSVM with invalid name({svm_name})");
            return;
        };
        let Some(svm) = self.get_string_non_0(svm_id.value()) else {
            return;
        };
        let Some(sound) = self.svm_sound(npc, &svm) else {
            tracing::debug!(
                "AI_OutputSVM npc({}) has no C_SVM entry for({svm})",
                npc.value()
            );
            return;
        };
        let position = self.npc_state(npc).and_then(|state| state.live.position);
        self.output.send(ScriptOutput::SvmLine {
            speaker: npc,
            sound,
            position,
            overlay,
        });
    }

    /// Resolves a `$`-prefixed SVM key through the `C_SVM` instance of the
    /// npc voice: `$IGETYOUSTILL` + voice 1 -> `SVM_1_IGetYouStill`.
    fn svm_sound(&self, npc: InstanceId, svm: &str) -> Option<String> {
        let key = svm.strip_prefix('$')?;
        let voice = self.typed.npc(npc.value() as u32)?.voice;
        if voice < 0 {
            return None;
        }
        let instance = self
            .symbol_table
            .symbol_id_by_name(&format!("svm_{voice}"))?;
        let member = self
            .symbol_table
            .symbol_id_by_name(&format!("c_svm.{}", key.to_ascii_lowercase()))?;
        let raw = self.typed.read_member(instance as u32, member as u32, 0);
        let string_id = self.symbol_table.string(raw)?;
        self.get_string_non_0(string_id.value())
    }

    /// Queues a chapter splash for the ECS bridge. A newer request replaces an
    /// undrained one, matching the engine which keeps a single pending chapter.
    pub fn push_chapter_intro(
        &mut self,
        title: i32,
        subtitle: i32,
        texture: i32,
        sound: i32,
        time_ms: i32,
    ) {
        let Some(title) = self.chapter_string(title, "title") else {
            return;
        };
        let Some(subtitle) = self.chapter_string(subtitle, "subtitle") else {
            return;
        };
        let Some(texture) = self.chapter_string(texture, "texture") else {
            return;
        };
        let Some(sound) = self.chapter_string(sound, "sound") else {
            return;
        };
        if self.pending.chapter_intro.is_some() {
            warn!("IntroduceChapter: replacing a chapter screen which was not shown yet");
        }
        self.pending.chapter_intro = Some(PendingChapterIntro {
            title,
            subtitle,
            texture,
            sound,
            time_ms,
        });
        self.output.signals().mark_chapter_intro();
    }

    /// Content of a string argument of `IntroduceChapter`, `None` when the id
    /// does not refer to a string symbol (logged, the screen is dropped).
    fn chapter_string(&self, raw: i32, what: &str) -> Option<String> {
        let Some(id) = self.symbol_table.string(raw) else {
            warn!("IntroduceChapter: {what}({raw}) is not a string, chapter screen dropped");
            return None;
        };
        let Some(value) = self.get_string_non_0(id.value()) else {
            warn!("IntroduceChapter: {what}({raw}) has no content, chapter screen dropped");
            return None;
        };
        Some(value)
    }
}
