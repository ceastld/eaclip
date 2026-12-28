use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

include!(concat!(env!("OUT_DIR"), "/design-assets.rs"));

/// Design assets are compiled into the native binary. No Vite, web files or
/// working-directory assumptions are needed when the preview is launched.
pub struct DesignAssets;

impl AssetSource for DesignAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        #[cfg(feature = "fusion")]
        if path == "fusion.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../../../resources/fusion.svg"))));
        }
        if let Some(bytes) = embedded_asset(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        #[cfg(all(windows, feature = "fusion"))]
        return rustshot::embedded_view::IconAssets.load(path);
        #[cfg(not(all(windows, feature = "fusion")))]
        Ok(None)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let names = ASSET_NAMES
            .iter()
            .filter(|name| name.starts_with(path))
            .map(|name| SharedString::from(*name))
            .collect::<Vec<_>>();
        #[cfg(all(windows, feature = "fusion"))]
        let names = {
            let mut merged = names;
            if "fusion.svg".starts_with(path) {
                merged.push("fusion.svg".into());
            }
            merged.extend(rustshot::embedded_view::IconAssets.list(path)?);
            merged.sort_unstable();
            merged.dedup();
            merged
        };
        Ok(names)
    }
}
