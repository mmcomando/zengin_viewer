//! Semantic model of the G2 `C_SVM` speech-variant members the host reads.

use super::access::ScriptVmAccess;
use super::ids::StringId;
use super::registry::FieldSlot;

/// Byte size of one `C_SVM` string member; daedalus class string fields occupy
/// 20 bytes in the instance record.
const MEMBER_STRIDE: u32 = 20;

/// Number of `C_SVM` members in G2.
pub const SVM_MEMBERS: usize = 235;

/// `C_SVM` members modeled by the host. Every member is a speech file string id
/// indexed by its byte offset divided by [`MEMBER_STRIDE`].
#[derive(Debug, Clone)]
pub struct Svm {
    /// Speech file string ids, `None` when unset.
    pub speech: [Option<StringId>; SVM_MEMBERS],
}

impl Default for Svm {
    fn default() -> Self {
        Self {
            speech: [None; SVM_MEMBERS],
        }
    }
}

macro_rules! svm_field_slots {
    ($(($member:literal, $offset:expr)),+ $(,)?) => {
        &[
            $(FieldSlot {
                member: $member,
                element: 0,
                offset: $offset,
                count: 1,
            },)+
        ]
    };
}

pub(crate) const FIELD_SLOTS: &[FieldSlot] = svm_field_slots![
    ("milgreetings", 0),
    ("palgreetings", 20),
    ("weather", 40),
    ("igetyoustill", 60),
    ("dieenemy", 80),
    ("diemonster", 100),
    ("addon_diemonster", 120),
    ("addon_diemonster2", 140),
    ("dirtythief", 160),
    ("handsoff", 180),
    ("sheepkiller", 200),
    ("sheepkillermonster", 220),
    ("youmurderer", 240),
    ("diestupidbeast", 260),
    ("youdarehitme", 280),
    ("youaskedforit", 300),
    ("thenibeatyououtofhere", 320),
    ("whatdidyoudointhere", 340),
    ("willyoustopfighting", 360),
    ("killenemy", 380),
    ("enemykilled", 400),
    ("monsterkilled", 420),
    ("addon_monsterkilled", 440),
    ("addon_monsterkilled2", 460),
    ("thiefdown", 480),
    ("rumfummlerdown", 500),
    ("sheepattackerdown", 520),
    ("killmurderer", 540),
    ("stupidbeastkilled", 560),
    ("neverhitmeagain", 580),
    ("youbettershouldhavelistened", 600),
    ("getupandbegone", 620),
    ("neverenterroomagain", 640),
    ("thereisnofightinghere", 660),
    ("spareme", 680),
    ("runaway", 700),
    ("alarm", 720),
    ("guards", 740),
    ("help", 760),
    ("goodmonsterkill", 780),
    ("goodkill", 800),
    ("notnow", 820),
    ("runcoward", 840),
    ("getoutofhere", 860),
    ("whyareyouinhere", 880),
    ("yesgooutofhere", 900),
    ("whatsthissupposedtobe", 920),
    ("youdisturbedmyslumber", 940),
    ("itookyourgold", 960),
    ("shitnogold", 980),
    ("itakeyourweapon", 1000),
    ("whatareyoudoing", 1020),
    ("lookingfortroubleagain", 1040),
    ("stopmagic", 1060),
    ("isaidstopmagic", 1080),
    ("weapondown", 1100),
    ("isaidweapondown", 1120),
    ("wisemove", 1140),
    ("nexttimeyoureinforit", 1160),
    ("ohmyhead", 1180),
    ("theresafight", 1200),
    ("ohmygoditsafight", 1220),
    ("goodvictory", 1240),
    ("notbad", 1260),
    ("ohmygodhesdown", 1280),
    ("cheerfriend01", 1300),
    ("cheerfriend02", 1320),
    ("cheerfriend03", 1340),
    ("ooh01", 1360),
    ("ooh02", 1380),
    ("ooh03", 1400),
    ("whatwasthat", 1420),
    ("getoutofmybed", 1440),
    ("awake", 1460),
    ("abs_commander", 1480),
    ("abs_monastery", 1500),
    ("abs_farm", 1520),
    ("abs_good", 1540),
    ("sheepkiller_crime", 1560),
    ("attack_crime", 1580),
    ("theft_crime", 1600),
    ("pal_city_crime", 1640),
    ("mil_city_crime", 1660),
    ("city_crime", 1680),
    ("mona_crime", 1700),
    ("farm_crime", 1720),
    ("oc_crime", 1740),
    ("toughguy_attacklost", 1760),
    ("toughguy_attackwon", 1780),
    ("toughguy_playerattack", 1800),
    ("gold_1000", 1820),
    ("gold_950", 1840),
    ("gold_900", 1860),
    ("gold_850", 1880),
    ("gold_800", 1900),
    ("gold_750", 1920),
    ("gold_700", 1940),
    ("gold_650", 1960),
    ("gold_600", 1980),
    ("gold_550", 2000),
    ("gold_500", 2020),
    ("gold_450", 2040),
    ("gold_400", 2060),
    ("gold_350", 2080),
    ("gold_300", 2100),
    ("gold_250", 2120),
    ("gold_200", 2140),
    ("gold_150", 2160),
    ("gold_100", 2180),
    ("gold_90", 2200),
    ("gold_80", 2220),
    ("gold_70", 2240),
    ("gold_60", 2260),
    ("gold_50", 2280),
    ("gold_40", 2300),
    ("gold_30", 2320),
    ("gold_20", 2340),
    ("gold_10", 2360),
    ("smalltalk01", 2380),
    ("smalltalk02", 2400),
    ("smalltalk03", 2420),
    ("smalltalk04", 2440),
    ("smalltalk05", 2460),
    ("smalltalk06", 2480),
    ("smalltalk07", 2500),
    ("smalltalk08", 2520),
    ("smalltalk09", 2540),
    ("smalltalk10", 2560),
    ("smalltalk11", 2580),
    ("smalltalk12", 2600),
    ("smalltalk13", 2620),
    ("smalltalk14", 2640),
    ("smalltalk15", 2660),
    ("smalltalk16", 2680),
    ("smalltalk17", 2700),
    ("smalltalk18", 2720),
    ("smalltalk19", 2740),
    ("smalltalk20", 2760),
    ("smalltalk21", 2780),
    ("smalltalk22", 2800),
    ("smalltalk23", 2820),
    ("smalltalk24", 2840),
    ("smalltalk25", 2860),
    ("smalltalk26", 2880),
    ("smalltalk27", 2900),
    ("smalltalk28", 2920),
    ("smalltalk29", 2940),
    ("smalltalk30", 2960),
    ("nolearnnopoints", 2980),
    ("nolearnoverpersonalmax", 3000),
    ("nolearnyourebetter", 3020),
    ("youlearnedsomething", 3040),
    ("unterstadt", 3060),
    ("oberstadt", 3080),
    ("tempel", 3100),
    ("markt", 3120),
    ("galgen", 3140),
    ("kaserne", 3160),
    ("hafen", 3180),
    ("whereto", 3200),
    ("oberstadt_2_unterstadt", 3220),
    ("unterstadt_2_oberstadt", 3240),
    ("unterstadt_2_tempel", 3260),
    ("unterstadt_2_hafen", 3280),
    ("tempel_2_unterstadt", 3300),
    ("tempel_2_markt", 3320),
    ("tempel_2_galgen", 3340),
    ("markt_2_tempel", 3360),
    ("markt_2_kaserne", 3380),
    ("markt_2_galgen", 3400),
    ("galgen_2_tempel", 3420),
    ("galgen_2_markt", 3440),
    ("galgen_2_kaserne", 3460),
    ("kaserne_2_markt", 3480),
    ("kaserne_2_galgen", 3500),
    ("hafen_2_unterstadt", 3520),
    ("dead", 3540),
    ("aargh_1", 3560),
    ("aargh_2", 3580),
    ("aargh_3", 3600),
    ("addon_wrongarmor", 3620),
    ("addon_wrongarmor_sld", 3640),
    ("addon_wrongarmor_mil", 3660),
    ("addon_wrongarmor_kdf", 3680),
    ("addon_noarmor_bdt", 3700),
    ("addon_diebandit", 3720),
    ("addon_dirtypirate", 3740),
    ("sc_heyturnaround", 3760),
    ("sc_heyturnaround02", 3780),
    ("sc_heyturnaround03", 3800),
    ("sc_heyturnaround04", 3820),
    ("sc_heywaitasecond", 3840),
    ("doesntwork", 3860),
    ("pickbroke", 3880),
    ("needkey", 3900),
    ("nomorepicks", 3920),
    ("nopicklocktalent", 3940),
    ("nosweeping", 3960),
    ("picklockorkeymissing", 3980),
    ("keymissing", 4000),
    ("picklockmissing", 4020),
    ("neveropen", 4040),
    ("missingitem", 4060),
    ("dontknow", 4080),
    ("nothingtoget", 4100),
    ("nothingtoget02", 4120),
    ("nothingtoget03", 4140),
    ("healshrine", 4160),
    ("heallastshrine", 4180),
    ("irdoraththereyouare", 4200),
    ("scopensirdorathbook", 4220),
    ("scopenslastdoor", 4240),
    ("trade_1", 4260),
    ("trade_2", 4280),
    ("trade_3", 4300),
    ("verstehe", 4320),
    ("foundtreasure", 4340),
    ("cantunderstandthis", 4360),
    ("cantreadthis", 4380),
    ("stoneplate_1", 4400),
    ("stoneplate_2", 4420),
    ("stoneplate_3", 4440),
    ("cough", 4460),
    ("hui", 4480),
    ("addon_thislittlebastard", 4500),
    ("addon_openadanostemple", 4520),
    ("attentat_addon_description", 4540),
    ("attentat_addon_description2", 4560),
    ("attentat_addon_pro", 4580),
    ("attentat_addon_contra", 4600),
    ("mine_addon_description", 4620),
    ("addon_summonancientghost", 4640),
    ("addon_ancientghost_notnear", 4660),
    ("addon_gold_description", 4680),
];

fn member_index(offset: u32) -> Option<usize> {
    if !offset.is_multiple_of(MEMBER_STRIDE) {
        return None;
    }
    if !FIELD_SLOTS.iter().any(|slot| slot.offset == offset) {
        return None;
    }
    usize::try_from(offset / MEMBER_STRIDE).ok()
}

impl ScriptVmAccess for Svm {
    fn read(&self, offset: u32, element: u32) -> Option<i32> {
        if element != 0 {
            return None;
        }
        let index = member_index(offset)?;
        self.speech
            .get(index)
            .map(|id| id.map_or(0, StringId::value))
    }

    fn write(&mut self, offset: u32, element: u32, value: i32) -> bool {
        if element != 0 {
            return false;
        }
        let Some(index) = member_index(offset) else {
            return false;
        };
        let Some(slot) = self.speech.get_mut(index) else {
            return false;
        };
        *slot = StringId::new(value);
        true
    }
}
