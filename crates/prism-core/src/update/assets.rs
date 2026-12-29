//! Resolve only the asset names used as pictures and runtime font sources.
//! Embed resource bytes in normal platform patches; never unpack to a path.
use super::{EmbeddedAssets, FontSource, Frame, NodeId, NodeKind, Patch, PlatformRequest};
use std::collections::BTreeSet;

enum Kind {
    Image(&'static str),
    Font,
}

fn kind(name: &str) -> Option<Kind> {
    let (_, ext) = name.rsplit_once('.')?;
    Some(match ext.to_ascii_lowercase().as_str() {
        "png" => Kind::Image("image/png"),
        "jpg" | "jpeg" => Kind::Image("image/jpeg"),
        "gif" => Kind::Image("image/gif"),
        "webp" => Kind::Image("image/webp"),
        "avif" => Kind::Image("image/avif"),
        "heic" => Kind::Image("image/heic"),
        "bmp" => Kind::Image("image/bmp"),
        "ttf" | "otf" | "woff" | "woff2" => Kind::Font,
        _ => return None,
    })
}

pub fn supports_asset(name: &str) -> bool {
    name.len() <= 1024
        && !name.contains(['\\', ':'])
        && !name.chars().any(char::is_control)
        && name
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
        && kind(name).is_some()
}

pub struct Resources {
    files: EmbeddedAssets,
    pictures: BTreeSet<NodeId>,
}

impl Resources {
    pub fn new(files: EmbeddedAssets) -> Self {
        Self {
            files,
            pictures: BTreeSet::new(),
        }
    }

    pub fn resolve(&mut self, frame: &mut Frame) -> Option<()> {
        if self.files.is_empty() {
            return Some(());
        }
        // Repeated references to one image must not expand a small message
        // into arbitrarily many copies on the native side.
        let mut budget = 16 * 1024 * 1024_usize;
        for patch in &mut frame.patches {
            match patch {
                Patch::Create {
                    id,
                    kind: NodeKind::Picture,
                } => {
                    self.pictures.insert(*id);
                }
                Patch::Destroy { id } => {
                    self.pictures.remove(id);
                }
                Patch::SetText { id, text } if self.pictures.contains(id) => {
                    if let Some(bytes) = self.files.get(text)
                        && let Some(Kind::Image(mime)) = kind(text)
                    {
                        budget = budget.checked_sub(bytes.len().div_ceil(3) * 4 + 32)?;
                        *text = format!("data:{mime};base64,{}", crate::element::base64(bytes));
                    }
                }
                _ => {}
            }
        }
        for request in &mut frame.requests {
            if let PlatformRequest::LoadFont(font) = request
                && let FontSource::Url(name) = &font.source
                && let Some(bytes) = self.files.get(name)
                && matches!(kind(name), Some(Kind::Font))
            {
                budget = budget.checked_sub(bytes.len())?;
                font.source = FontSource::Bytes(bytes.into());
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FontFace;
    #[test]
    fn only_a_picture_or_font_consumes_an_asset() {
        let files = EmbeddedAssets::new()
            .file("images/icon.png", vec![1, 2, 3])
            .file("fonts/body.ttf", vec![4, 5]);
        let mut resources = Resources::new(files);
        let mut frame = Frame {
            patches: vec![
                Patch::Create {
                    id: 1,
                    kind: NodeKind::Picture,
                },
                Patch::Create {
                    id: 2,
                    kind: NodeKind::Text,
                },
                Patch::SetText {
                    id: 2,
                    text: "images/icon.png".into(),
                },
            ],
            requests: vec![PlatformRequest::LoadFont(FontFace::url(
                "Body",
                "fonts/body.ttf",
            ))],
            ..Default::default()
        };
        resources.resolve(&mut frame).unwrap();
        assert!(
            matches!(&frame.patches[2], Patch::SetText { text, .. } if text == "images/icon.png")
        );
        assert!(
            matches!(&frame.requests[0], PlatformRequest::LoadFont(f) if matches!(&f.source, FontSource::Bytes(b) if **b == [4, 5]))
        );
        frame.patches = vec![Patch::SetText {
            id: 1,
            text: "images/icon.png".into(),
        }];
        resources.resolve(&mut frame).unwrap();
        assert!(
            matches!(&frame.patches[0], Patch::SetText { text, .. } if text == "data:image/png;base64,AQID")
        );
        for name in [
            "../image.png",
            ".git/notes.jpg",
            "https://cdn/logo.webp",
            "release.der",
            "/tmp/b.ttf",
            "app.js",
        ] {
            assert!(!supports_asset(name));
        }
    }
}
