//! Images embedded in the executable.

use std::{borrow::Cow, time::Duration};

use anyhow::Result;
use gpui::{AssetSource, SharedString};

pub const LOGO: &str = "logo.svg";
pub const LOADING: &str = "loading.webp";

pub const LOGO_INTRO: &[u8] = include_bytes!("../../assets/app/logo-intro.webp");
/// GPUI always loops animations. The intro lasts 2.28 s and ends with a 0.21 s
/// pause: that is when the still logo takes over.
pub const LOGO_INTRO_DURATION: Duration = Duration::from_millis(2150);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes: &[u8] = match path {
            LOGO => include_bytes!("../../assets/app/logo.svg"),
            LOADING => include_bytes!("../../assets/app/loading.webp"),
            _ => return Ok(None),
        };
        Ok(Some(bytes.into()))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(vec![LOGO.into(), LOADING.into()])
    }
}
