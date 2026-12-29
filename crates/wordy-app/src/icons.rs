//! The app's icons: the component library's default set, plus one per World type.

use std::borrow::Cow;

use gpui_kit::assets::{icon_assets, Assets, IconName};
use gpui_kit::{AssetSource, Result, SharedString};
use wordy_doc::templates;

icon_assets!(TypeIcons, [Cog, Landmark, MapPin, Package, Shapes, User]);

pub struct WordyAssets;

impl AssetSource for WordyAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match TypeIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = Assets.list(path)?;
        all.extend(TypeIcons.list(path)?);
        Ok(all)
    }
}

pub fn for_type(template: &str) -> IconName {
    if template == templates::CHARACTER.id {
        IconName::User
    } else if template == templates::LOCATION.id {
        IconName::MapPin
    } else if template == templates::CULTURE.id {
        IconName::Landmark
    } else if template == templates::SYSTEM.id {
        IconName::Cog
    } else if template == templates::OBJECT.id {
        IconName::Package
    } else {
        IconName::Shapes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_has_its_own_icon_and_the_defaults_still_load() {
        let mut paths: Vec<SharedString> = templates::ALL.iter().map(|t| for_type(t.id).path()).collect();
        for path in &paths {
            assert!(WordyAssets.load(path).unwrap().is_some(), "{path}");
        }
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), templates::ALL.len());
        assert!(WordyAssets.load(&IconName::Plus.path()).unwrap().is_some());
    }
}
