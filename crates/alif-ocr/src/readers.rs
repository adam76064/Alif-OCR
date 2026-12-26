use crate::combine::combine;
use crate::lens::Lens;
use crate::page::WaraqaEngine;
use crate::Runtime;
use alif_core::project::Reader;
use alif_core::Page;
use anyhow::Result;
use image::GrayImage;
use std::path::Path;

/// Every way of reading a page. Nothing is sent anywhere unless a page asks for [`Reader::Lens`].
pub struct Readers {
    offline: WaraqaEngine,
    lens: Option<Lens>,
}

impl Readers {
    pub fn load(runtime: &Runtime, models: &Path) -> Result<Self> {
        Ok(Self { offline: WaraqaEngine::load(runtime, models)?, lens: None })
    }

    /// Reads a page and returns it with the name of the engine that read it.
    pub fn read(&mut self, reader: Reader, image: &GrayImage) -> Result<(&'static str, Page)> {
        match reader {
            Reader::Offline => {
                let (found, grids) = self.offline.find_lines(image)?;
                Ok(("waraqa-v1", self.offline.build_page(image, found, grids)?))
            }
            Reader::Lens => {
                // Google goes first: when it cannot be reached, no time is lost.
                let online = self.lens.get_or_insert_default().read(image)?;
                let (offline, grids) = self.offline.find_lines(image)?;
                Ok(("google-lens", self.offline.build_page(image, combine(online, offline, &grids), grids)?))
            }
        }
    }
}
