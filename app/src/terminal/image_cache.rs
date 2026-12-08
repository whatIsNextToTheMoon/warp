use uuid::Uuid;
use warpui::assets::asset_cache::AssetSource;

/// Kitty image IDs are terminal-local, while the UI asset cache is shared by all terminals.
#[derive(Clone, Copy, Debug)]
pub struct TerminalImageNamespace(Uuid);

impl Default for TerminalImageNamespace {
    fn default() -> Self {
        Self(Uuid::new_v4())
    }
}

impl TerminalImageNamespace {
    pub fn asset_id(self, image_id: u32) -> String {
        format!("terminal-image:{}:{image_id}", self.0)
    }

    pub fn asset_source(self, image_id: u32) -> AssetSource {
        AssetSource::Raw {
            id: self.asset_id(image_id),
        }
    }

    pub fn image_id(self, asset_id: &str) -> Option<u32> {
        let (namespace, image_id) = asset_id.strip_prefix("terminal-image:")?.split_once(':')?;
        if Uuid::parse_str(namespace).ok()? != self.0 {
            return None;
        }
        image_id.parse().ok()
    }
}
