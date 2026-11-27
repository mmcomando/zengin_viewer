use std::{collections::HashSet, env::home_dir, path::PathBuf};

use zen_kit_rs::vfs::VfsNode;

pub fn gothic2_dir() -> String {
    if let Ok(dir) = std::env::var("GOTHIC2_DIR") {
        let path = PathBuf::from(dir);
        return path.to_str().unwrap().to_string();
    }

    // Try to detect gothic2 location

    if let Some(home) = home_dir() {
        let linux_steam = home.join(".local/share/Steam/steamapps/common/Gothic II");
        if linux_steam.is_dir() {
            return linux_steam.to_str().unwrap().to_string();
        }
    }

    panic!(
        "Gothic2 location not found automatically. Set GOTHIC2_DIR environment variable to explicitly state game directory."
    );
}

/// Path of the compiled game script (`GOTHIC.DAT`).
pub fn gothic_dat_path() -> PathBuf {
    PathBuf::from(gothic2_dir()).join("_work/Data/Scripts/_compiled/GOTHIC.DAT")
}

pub fn to_asset_path(zengin_asset_path: &str) -> String {
    format!("zengin:/{}", zengin_asset_path)
}

pub fn get_full_texture_path(short_tex: &str) -> String {
    let texture = short_tex.to_uppercase();
    // Texture references with and without the .TGA extension exist, compiled
    // textures always end in -C.TEX
    let texture = if texture.ends_with(".TGA") {
        texture.replace(".TGA", "-C.TEX")
    } else {
        format!("{texture}-C.TEX")
    };
    format!("zengin://_WORK/DATA/TEXTURES/_COMPILED/{texture}")
}

/// Skeletal animations are stored per visual scheme, the file prefix is the
/// scheme (visual `.mds`) name: `HUMANS-S_RUN.MAN`, `WOLF-S_FISTRUN.MAN`.
pub fn get_animation_path(scheme: &str, animation: &str) -> String {
    format!(
        "zengin://_WORK/DATA/ANIMS/_COMPILED/{}-{}.MAN",
        scheme.to_uppercase(),
        animation.to_uppercase()
    )
}

/// Animation file name used to probe the anim archive, `<SCHEME>-<ANIM>.MAN`.
pub fn animation_file_name(scheme: &str, animation: &str) -> String {
    format!("{}-{}.MAN", scheme.to_uppercase(), animation.to_uppercase())
}

/// Picks the animation scheme to use: the overlay when the archive has that
/// animation for the overlay scheme, the base scheme otherwise.
pub fn choose_animation_scheme<'a>(
    base: &'a str,
    overlay: Option<&'a str>,
    animation: &str,
    files: &HashSet<String>,
) -> &'a str {
    if let Some(overlay) = overlay
        && files.contains(&animation_file_name(overlay, animation))
    {
        return overlay;
    }
    base
}

/// Speech wav files are named after the Ou.bin block of the dialog line
pub fn get_dialog_sound_path(block_name: &str) -> String {
    let file = block_name.to_uppercase();
    let file = format!("{file}.WAV");
    format!("zengin://_WORK/DATA/SOUND/SPEECH/{file}")
}

pub fn print_nodes(node: &VfsNode, level: u8) {
    let name = node.name();
    for _i in 0..level {
        print!(" ");
    }
    println!("{name}");

    let children = node.enumerate_children();
    for child in children {
        print_nodes(&child, level + 1);
    }
}
