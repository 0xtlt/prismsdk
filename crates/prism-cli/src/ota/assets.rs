//! Ship images and fonts with the code that references them. Only local
//! files below the app's declared assets directory enter a signed package.
use prism_ota::app::{ASSET_SECTION, MAX_PAYLOAD, asset_directory, supports_asset};
use std::fs;
use std::io::Read;
use std::path::Path;
use wasm_encoder::{CustomSection, Section};

const TOO_LARGE: &str = "the signed app including its assets exceeds 16 MiB. Use --code-only to keep the installed assets";

pub(super) fn append(root: &Path, wasm: &mut Vec<u8>) -> Result<(), String> {
    let dir = asset_directory(wasm).map_err(|e| format!("cannot read Application::assets: {e}"))?;
    if let Some(dir) = dir.filter(|d| !d.is_empty()) {
        pack(root, Path::new(&dir), wasm)?;
    }
    Ok(())
}

fn pack(root: &Path, configured: &Path, wasm: &mut Vec<u8>) -> Result<(), String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let dir = root.join(configured);
    let dir = match dir.canonicalize() {
        Ok(path) => path,
        // A project may declare an optional folder that has never been used.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    if dir == root || !dir.starts_with(&root) {
        return Err("the assets directory must be inside the app folder. Use --code-only to keep the installed assets".into());
    }
    let mut folders = vec![dir.clone()];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        let entries = fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let ty = entry.file_type().map_err(|e| e.to_string())?;
            if ty.is_dir() {
                folders.push(entry.path());
            } else if ty.is_file() {
                let path = entry.path();
                let Some(name) = path.strip_prefix(&dir).ok().and_then(Path::to_str) else {
                    continue;
                };
                let name = name.replace(std::path::MAIN_SEPARATOR, "/");
                if supports_asset(&name) {
                    if files.len() == 4096 {
                        return Err(
                            "too many assets. Use --code-only to keep the installed assets".into(),
                        );
                    }
                    files.push((name, path));
                }
            }
        }
    }
    files.sort_unstable();
    for (name, path) in files {
        let left = MAX_PAYLOAD.checked_sub(wasm.len()).ok_or(TOO_LARGE)?;
        let mut bytes = vec![];
        fs::File::open(&path)
            .and_then(|f| f.take(left as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.len() > left {
            return Err(TOO_LARGE.into());
        }
        CustomSection {
            name: format!("{ASSET_SECTION}{name}").into(),
            data: bytes.into(),
        }
        .append_to(wasm);
        if wasm.len() > MAX_PAYLOAD {
            return Err(TOO_LARGE.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_regular_project_media_are_bundled_in_a_stable_order() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        let assets = root.join("media");
        fs::create_dir_all(assets.join("icons")).unwrap();
        fs::create_dir_all(assets.join(".backup")).unwrap();
        fs::write(assets.join("icons/logo.png"), "image-bytes").unwrap();
        fs::write(assets.join("body.otf"), "font-bytes").unwrap();
        for path in [".backup/image.png", "private.der", "app.js", "notes.txt"] {
            fs::write(assets.join(path), "exclude").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(assets.join("private.der"), assets.join("link.png")).unwrap();
        let mut bytes = vec![];
        pack(&root, Path::new("media"), &mut bytes).unwrap();
        let packet = String::from_utf8_lossy(&bytes);
        assert!(packet.find("body.otf").unwrap() < packet.find("icons/logo.png").unwrap());
        assert!(!packet.contains("exclude"));
        assert!(pack(&root, Path::new(".."), &mut bytes).is_err());
        assert!(pack(&root, Path::new("."), &mut bytes).is_err());
        let mut full = vec![0; MAX_PAYLOAD];
        assert!(
            pack(&root, &assets, &mut full)
                .unwrap_err()
                .contains("--code-only")
        );
    }
}
